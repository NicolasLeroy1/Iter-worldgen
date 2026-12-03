//! Concurrent Markovian world influences, derived field masks, and physical landscape couplings.
mod tools;
use crate::{
    ecology,
    grid::Grid,
    process::PassState,
    project::{
        apply_ash_event, apply_rain_event, check_cancellation, decode_mask,
        excavation::{Excavation, Spoil, Tool},
        MAX_CYCLES,
    },
    recipe::{smooth, Form, Kind, Pass, Recipe, TwigFocus, Weather, WORLD_LIMIT},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use tools::{PropSelector, ToolParams};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DerivedField {
    Elevation,
    Slope,
    WaterDepth,
    Moisture,
    Habitat,
    CanopyShade,
    SoilThickness,
    LavaThickness,
    Regolith,
    Insolation,
    SnowDepth,
    Wetness,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InfluenceMask {
    pub field: DerivedField,
    #[serde(default)]
    pub min: Option<f32>,
    #[serde(default)]
    pub max: Option<f32>,
    #[serde(default)]
    pub feather: Option<f32>,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub frozen: bool,
}

impl InfluenceMask {
    pub fn validate(&self) -> Result<(), String> {
        for v in [self.min, self.max, self.feather].into_iter().flatten() {
            if !v.is_finite() {
                return Err("Influence field_mask bounds and feather must be finite".into());
            }
        }
        if self.feather.is_some_and(|f| f < 0.) {
            return Err("Influence field_mask feather must be non-negative".into());
        }
        if let (Some(lo), Some(hi)) = (self.min, self.max) {
            if lo > hi {
                return Err("Influence field_mask min must be <= max".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfluenceKind {
    Pass(Kind),
    Rain,
    Ash,
    Excavate,
    OrographicRain,
    CoastalDrift,
    RockCollapse,
    Spring,
    Drain,
    Dam,
    Weather,
    Snow,
    Glacier,
    Wildfire,
    StormSurge,
    SeismicFatigue,
    Quarry,
    Wall,
    Scatter,
}

impl InfluenceKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "rain" => Ok(Self::Rain),
            "ash" => Ok(Self::Ash),
            "excavate" => Ok(Self::Excavate),
            "orographic_rain" => Ok(Self::OrographicRain),
            "coastal_drift" => Ok(Self::CoastalDrift),
            "rock_collapse" => Ok(Self::RockCollapse),
            "spring" => Ok(Self::Spring),
            "drain" => Ok(Self::Drain),
            "dam" => Ok(Self::Dam),
            "weather" => Ok(Self::Weather),
            "snow" => Ok(Self::Snow),
            "glacier" => Ok(Self::Glacier),
            "wildfire" => Ok(Self::Wildfire),
            "storm_surge" => Ok(Self::StormSurge),
            "seismic_fatigue" => Ok(Self::SeismicFatigue),
            "quarry" => Ok(Self::Quarry),
            "wall" => Ok(Self::Wall),
            "scatter" => Ok(Self::Scatter),
            other => serde_json::from_value::<Kind>(Value::String(other.to_string()))
                .map(Self::Pass)
                .map_err(|_| format!("Unsupported influence kind '{other}'")),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Rain => "rain",
            Self::Ash => "ash",
            Self::Excavate => "excavate",
            Self::OrographicRain => "orographic_rain",
            Self::CoastalDrift => "coastal_drift",
            Self::RockCollapse => "rock_collapse",
            Self::Spring => "spring",
            Self::Drain => "drain",
            Self::Dam => "dam",
            Self::Weather => "weather",
            Self::Snow => "snow",
            Self::Glacier => "glacier",
            Self::Wildfire => "wildfire",
            Self::StormSurge => "storm_surge",
            Self::SeismicFatigue => "seismic_fatigue",
            Self::Quarry => "quarry",
            Self::Wall => "wall",
            Self::Scatter => "scatter",
            Self::Pass(kind) => match kind {
                Kind::Fault => "fault",
                Kind::Convergence => "convergence",
                Kind::Rift => "rift",
                Kind::Transform => "transform",
                Kind::Roots => "roots",
                Kind::Mycelium => "mycelium",
                Kind::GiantTree => "giant_tree",
                Kind::GiantMushroom => "giant_mushroom",
                Kind::Forest => "forest",
                Kind::Herbs => "herbs",
                Kind::Beach => "beach",
                Kind::Talus => "talus",
                Kind::Runoff => "runoff",
                Kind::Dune => "dune",
                Kind::Crystal => "crystal",
                Kind::Succession => "succession",
                Kind::Vent => "vent",
                Kind::Wind => "wind",
                Kind::Resonance => "resonance",
                Kind::Ward => "ward",
                Kind::Flood => "flood",
                Kind::Karst => "karst",
                Kind::Building => "building",
                Kind::Town => "town",
                Kind::Port => "port",
                Kind::Farm => "farm",
                Kind::Road => "road",
                Kind::Ruin => "ruin",
            },
        }
    }

    pub fn default_phase_order(&self) -> i32 {
        match self {
            Self::Pass(Kind::Fault | Kind::Convergence | Kind::Rift | Kind::Transform) => -30,
            Self::SeismicFatigue => -28,
            Self::Excavate
            | Self::RockCollapse
            | Self::Quarry
            | Self::Pass(Kind::Vent | Kind::Karst | Kind::Talus) => -25,
            Self::Dam | Self::Weather => -20,
            Self::Glacier => -18,
            Self::Rain | Self::Ash | Self::OrographicRain => -15,
            Self::Snow => -12,
            Self::Spring => -10,
            Self::Drain => -5,
            Self::Pass(Kind::Runoff | Kind::Flood | Kind::Wind | Kind::Resonance | Kind::Ward) => {
                0
            }
            Self::StormSurge => 5,
            Self::CoastalDrift | Self::Pass(Kind::Beach | Kind::Dune) => 10,
            Self::Pass(
                Kind::Roots
                | Kind::Mycelium
                | Kind::Forest
                | Kind::Herbs
                | Kind::GiantTree
                | Kind::GiantMushroom
                | Kind::Succession
                | Kind::Crystal,
            ) => 20,
            Self::Scatter => 25,
            Self::Wall => 28,
            Self::Pass(Kind::Building | Kind::Town | Kind::Port | Kind::Farm | Kind::Road) => 30,
            Self::Wildfire => 35,
            Self::Pass(Kind::Ruin) => 40,
        }
    }
}

fn default_cadence() -> usize {
    1
}
fn default_priority() -> f32 {
    1.0
}
fn default_radius() -> f64 {
    120.0
}
fn default_strength() -> f64 {
    1.0
}
fn default_max_span() -> f32 {
    12.0
}
fn default_evaporation() -> f32 {
    0.05
}
fn default_snowline_m() -> f32 {
    80.0
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Influence {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub start_tick: usize,
    #[serde(default)]
    pub end_tick: Option<usize>,
    #[serde(default = "default_cadence")]
    pub cadence: usize,
    #[serde(default)]
    pub phase_order: Option<i32>,
    #[serde(default = "default_priority")]
    pub priority: f32,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub mask: Option<String>,
    #[serde(default)]
    pub field_mask: Option<InfluenceMask>,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub z: f64,
    #[serde(default = "default_radius")]
    pub radius: f64,
    #[serde(default = "default_strength")]
    pub strength: f64,
    #[serde(default)]
    pub bearing: f32,
    #[serde(default)]
    pub cycles: Option<usize>,
    #[serde(default)]
    pub duration: Option<usize>,
    #[serde(default)]
    pub form: Form,
    #[serde(default = "default_priority")]
    pub spread: f32,
    #[serde(default)]
    pub flowering: bool,
    #[serde(default)]
    pub height_m: Option<f32>,
    #[serde(default)]
    pub resolution_m: Option<f32>,
    #[serde(default)]
    pub max_road_grade_pct: Option<f32>,
    #[serde(default)]
    pub root_axes: Option<u8>,
    #[serde(default)]
    pub twig_length_m: Option<f32>,
    #[serde(default)]
    pub twig_focus: Option<TwigFocus>,
    #[serde(default)]
    pub specimen_seed: Option<u32>,
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub chapter: String,
    #[serde(default)]
    pub length: f32,
    #[serde(default)]
    pub path: Option<Vec<[f64; 2]>>,
    #[serde(default)]
    pub depth: Option<f32>,
    #[serde(default)]
    pub bias: f32,
    #[serde(default)]
    pub shelter: Option<[f32; 2]>,
    #[serde(default = "default_max_span")]
    pub max_span: f32,
    #[serde(default = "default_evaporation")]
    pub evaporation: f32,
    #[serde(default = "default_snowline_m")]
    pub snowline_m: f32,
    #[serde(default)]
    pub prop_kind: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) struct OrographicParams {
    pub x: f64,
    pub z: f64,
    pub radius: f32,
    pub strength: f32,
    pub bearing: f32,
    pub bias: f32,
    pub shelter: Option<[f32; 2]>,
}

#[derive(Clone, Copy)]
pub(crate) struct CoastalParams {
    pub x: f64,
    pub z: f64,
    pub radius: f32,
    pub strength: f32,
    pub bearing: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct CollapseParams {
    pub x: f64,
    pub z: f64,
    pub radius: f32,
    pub strength: f32,
    pub max_span: f32,
}

pub(crate) enum InfluenceOp {
    Pass(Pass),
    Rain(Weather),
    Ash(Weather),
    Excavate(Excavation),
    OrographicRain(OrographicParams),
    CoastalDrift(CoastalParams),
    RockCollapse(CollapseParams),
    Spring(ToolParams),
    Drain(ToolParams),
    Dam(ToolParams),
    Weather(ToolParams),
    Snow(ToolParams),
    Glacier(ToolParams),
    Wildfire(ToolParams),
    StormSurge(ToolParams),
    SeismicFatigue(ToolParams),
    Quarry(ToolParams),
    Wall(ToolParams),
    Scatter(ToolParams),
}

pub(crate) struct PlannedInfluence {
    pub id: String,
    pub kind: InfluenceKind,
    pub start_tick: usize,
    pub end_tick: usize,
    pub cadence: usize,
    pub phase_order: i32,
    pub priority: f32,
    pub muted: bool,
    pub paint_mask: Option<Vec<u8>>,
    pub field_mask: Option<InfluenceMask>,
    pub op: InfluenceOp,
}

impl PlannedInfluence {
    pub fn is_active_at(&self, tick: usize) -> bool {
        tick >= self.start_tick
            && tick < self.end_tick
            && (tick - self.start_tick).is_multiple_of(self.cadence)
    }

    pub fn scheduled_phase(&self, tick: usize) -> usize {
        (tick - self.start_tick) / self.cadence
    }
}

#[derive(Clone, Default)]
pub(crate) struct InfluenceRuntime {
    pub executed_ticks: usize,
    pub effective_ticks: usize,
    pub stalled_streak: usize,
    pub max_stalled_streak: usize,
    pub last_reason: Option<&'static str>,
    pub frozen_field_mask: Option<Vec<u8>>,
    pub pass: Option<PassState>,
    pub pass_report: Option<Value>,
    pub damaged_structures: BTreeSet<String>,
    pub spoil: Spoil,
    pub cuts: Vec<f32>,
    pub accum_a: f64,
    pub accum_b: f64,
    pub accum_c: f64,
}

pub(crate) fn compile(
    specs: Vec<Influence>,
    grid: &Grid,
    global_influence: Option<&[u8]>,
    ids: &mut HashSet<String>,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<PlannedInfluence>, String> {
    if specs.len() > 128 {
        return Err("A project supports at most 128 concurrent influences".into());
    }
    let cells = grid.bed.len();
    let mut planned = Vec::with_capacity(specs.len());
    for spec in specs {
        check_cancellation(cancelled)?;
        if spec.id.trim().is_empty()
            || spec.id.chars().count() > 80
            || !ids.insert(spec.id.clone())
        {
            return Err("Influences require unique, nonempty IDs of at most 80 characters".into());
        }
        let kind = InfluenceKind::parse(&spec.kind)?;
        if spec.start_tick > MAX_CYCLES {
            return Err(format!("Influence start_tick exceeds cycle {MAX_CYCLES}"));
        }
        if !(1..=MAX_CYCLES).contains(&spec.cadence) {
            return Err(format!("Influence cadence must be within 1..={MAX_CYCLES}"));
        }
        if !spec.priority.is_finite() || !(0. ..=1.).contains(&spec.priority) {
            return Err("Influence priority must be finite and within 0..=1".into());
        }
        if !spec.x.is_finite()
            || !spec.z.is_finite()
            || spec.x.abs() > f64::from(WORLD_LIMIT)
            || spec.z.abs() > f64::from(WORLD_LIMIT)
            || !spec.radius.is_finite()
            || !spec.strength.is_finite()
            || !spec.bearing.is_finite()
        {
            return Err("Influence spatial coordinates, radius, strength, and bearing must be finite".into());
        }
        let end_tick = match (spec.end_tick, spec.cycles, spec.duration) {
            (Some(end), _, _) => end,
            (None, Some(c), _) => spec.start_tick.saturating_add(c),
            (None, None, Some(d)) => spec.start_tick.saturating_add(d),
            (None, None, None) => spec.start_tick.saturating_add(1),
        };
        if end_tick < spec.start_tick || end_tick > MAX_CYCLES {
            return Err(format!(
                "Influence end_tick must be within start_tick..={MAX_CYCLES}"
            ));
        }
        let scheduled_ticks = if end_tick == spec.start_tick {
            0
        } else {
            (end_tick - spec.start_tick).div_ceil(spec.cadence)
        };
        if let Some(fm) = &spec.field_mask {
            fm.validate()?;
        }
        let paint_mask = decode_mask(spec.mask, cells, "influence")?;
        let phase_order = spec
            .phase_order
            .unwrap_or_else(|| kind.default_phase_order());
        let bearing = spec.bearing.rem_euclid(360.);

        let op = match kind {
            InfluenceKind::Pass(pass_kind) => {
                let cycles = spec.cycles.unwrap_or_else(|| scheduled_ticks.max(1));
                let mut pass = Pass::new(
                    pass_kind,
                    cycles,
                    spec.strength as f32,
                    spec.x.round() as i32,
                    spec.z.round() as i32,
                    spec.radius.round().clamp(0., f64::from(u32::MAX)) as u32,
                    bearing.round() as u32 % 360,
                );
                pass.muted = spec.muted;
                pass.form = spec.form;
                pass.spread = spec.spread;
                pass.flowering = spec.flowering;
                pass.height_m = spec.height_m;
                pass.resolution_m = spec.resolution_m;
                pass.max_road_grade_pct = spec.max_road_grade_pct;
                pass.root_axes = spec.root_axes;
                pass.twig_length_m = spec.twig_length_m;
                pass.twig_focus = spec.twig_focus;
                pass.specimen_seed = spec.specimen_seed;
                pass.caption = spec.caption;
                pass.chapter = spec.chapter;
                if !pass.valid() {
                    return Err(format!("Invalid pass parameters for influence '{}'", spec.id));
                }
                InfluenceOp::Pass(pass)
            }
            InfluenceKind::Rain | InfluenceKind::Ash => {
                let weather = Weather {
                    muted: spec.muted,
                    kind: kind.name().to_string(),
                    x: spec.x.round() as i32,
                    z: spec.z.round() as i32,
                    radius: spec.radius.round().clamp(0., f64::from(u32::MAX)) as u32,
                    strength: spec.strength.round().clamp(1., 24.) as u32,
                    bearing: bearing.round() as u32 % 360,
                };
                if !weather.valid() {
                    return Err(format!("Invalid {} parameters for influence '{}'", kind.name(), spec.id));
                }
                if kind == InfluenceKind::Rain {
                    InfluenceOp::Rain(weather)
                } else {
                    InfluenceOp::Ash(weather)
                }
            }
            InfluenceKind::Excavate => {
                let tool = Tool {
                    muted: spec.muted,
                    duration: spec.duration.unwrap_or_else(|| scheduled_ticks.max(1)),
                    x: spec.x,
                    z: spec.z,
                    bearing,
                    length: spec.length,
                    path: spec.path,
                    radius: spec.radius as f32,
                    resolution_m: spec.resolution_m,
                    depth: spec.depth.unwrap_or(8.0),
                };
                let exc = tool.prepare(grid, global_influence, cancelled)?;
                InfluenceOp::Excavate(exc)
            }
            InfluenceKind::OrographicRain => {
                if !spec.bias.is_finite()
                    || !(-1. ..=2.).contains(&spec.bias)
                    || !(4. ..=1600.).contains(&spec.radius)
                    || !(0.05..=8.).contains(&spec.strength)
                    || spec.shelter.is_some_and(|[sx, sz]| {
                        !sx.is_finite()
                            || !sz.is_finite()
                            || sx.abs() > WORLD_LIMIT as f32
                            || sz.abs() > WORLD_LIMIT as f32
                    })
                {
                    return Err("Invalid orographic_rain influence parameters".into());
                }
                InfluenceOp::OrographicRain(OrographicParams {
                    x: spec.x,
                    z: spec.z,
                    radius: spec.radius as f32,
                    strength: spec.strength as f32,
                    bearing,
                    bias: spec.bias,
                    shelter: spec.shelter,
                })
            }
            InfluenceKind::CoastalDrift => {
                if !(4. ..=1600.).contains(&spec.radius) || !(0.05..=8.).contains(&spec.strength) {
                    return Err("Invalid coastal_drift influence parameters".into());
                }
                InfluenceOp::CoastalDrift(CoastalParams {
                    x: spec.x,
                    z: spec.z,
                    radius: spec.radius as f32,
                    strength: spec.strength as f32,
                    bearing,
                })
            }
            InfluenceKind::RockCollapse => {
                if !(4. ..=1600.).contains(&spec.radius)
                    || !(0.05..=8.).contains(&spec.strength)
                    || !spec.max_span.is_finite()
                    || !(1. ..=512.).contains(&spec.max_span)
                {
                    return Err("Invalid rock_collapse influence parameters".into());
                }
                InfluenceOp::RockCollapse(CollapseParams {
                    x: spec.x,
                    z: spec.z,
                    radius: spec.radius as f32,
                    strength: spec.strength as f32,
                    max_span: spec.max_span,
                })
            }
            InfluenceKind::Spring
            | InfluenceKind::Drain
            | InfluenceKind::Dam
            | InfluenceKind::Weather
            | InfluenceKind::Snow
            | InfluenceKind::Glacier
            | InfluenceKind::Wildfire
            | InfluenceKind::StormSurge
            | InfluenceKind::SeismicFatigue
            | InfluenceKind::Quarry
            | InfluenceKind::Wall
            | InfluenceKind::Scatter => {
                if !spec.evaporation.is_finite()
                    || !(0. ..=1.).contains(&spec.evaporation)
                    || !spec.snowline_m.is_finite()
                    || !(-32768. ..=32768.).contains(&spec.snowline_m)
                    || !(0. ..=1600.).contains(&spec.radius)
                    || !(0.05..=8.).contains(&spec.strength)
                    || spec.height_m.is_some_and(|h| !h.is_finite() || !(0.5..=500.).contains(&h))
                    || spec.depth.is_some_and(|d| !d.is_finite() || !(0.2..=200.).contains(&d))
                {
                    return Err(format!("Invalid {} influence parameters", kind.name()));
                }
                if matches!(kind, InfluenceKind::Dam | InfluenceKind::Wall) && spec.radius < 4. {
                    return Err(format!("{} influence requires radius >= 4 m", kind.name()));
                }
                let params = ToolParams {
                    x: spec.x,
                    z: spec.z,
                    radius: spec.radius as f32,
                    strength: spec.strength as f32,
                    bearing,
                    height_m: spec.height_m.unwrap_or(if kind == InfluenceKind::Dam { 8. } else { 3.5 }),
                    depth: spec.depth.unwrap_or(6.),
                    evaporation: spec.evaporation,
                    snowline_m: spec.snowline_m,
                    prop_kind: PropSelector::parse(spec.prop_kind.as_deref())?,
                    seed: spec.specimen_seed.unwrap_or(1337),
                };
                match kind {
                    InfluenceKind::Spring => InfluenceOp::Spring(params),
                    InfluenceKind::Drain => InfluenceOp::Drain(params),
                    InfluenceKind::Dam => InfluenceOp::Dam(params),
                    InfluenceKind::Weather => InfluenceOp::Weather(params),
                    InfluenceKind::Snow => InfluenceOp::Snow(params),
                    InfluenceKind::Glacier => InfluenceOp::Glacier(params),
                    InfluenceKind::Wildfire => InfluenceOp::Wildfire(params),
                    InfluenceKind::StormSurge => InfluenceOp::StormSurge(params),
                    InfluenceKind::SeismicFatigue => InfluenceOp::SeismicFatigue(params),
                    InfluenceKind::Quarry => InfluenceOp::Quarry(params),
                    InfluenceKind::Wall => InfluenceOp::Wall(params),
                    InfluenceKind::Scatter => InfluenceOp::Scatter(params),
                    _ => unreachable!(),
                }
            }
        };

        planned.push(PlannedInfluence {
            id: spec.id,
            kind,
            start_tick: spec.start_tick,
            end_tick,
            cadence: spec.cadence,
            phase_order,
            priority: spec.priority,
            muted: spec.muted,
            paint_mask,
            field_mask: spec.field_mask,
            op,
        });
    }
    Ok(planned)
}

/// Evaluate a physical derived scalar field across all grid cells.
pub fn compute_derived_field(g: &Grid, field: DerivedField) -> Vec<f32> {
    let n = g.bed.len();
    match field {
        DerivedField::Elevation => (0..n).map(|i| g.top(i)).collect(),
        DerivedField::Slope => {
            let mut out = vec![0_f32; n];
            let (w, h) = (g.width, g.height);
            for z in 0..h {
                for x in 0..w {
                    let i = z * w + x;
                    let c = g.top(i);
                    let (hl, sl) = if x > 0 { (g.top(i - 1), 1.) } else { (c, 0.) };
                    let (hr, sr) = if x + 1 < w {
                        (g.top(i + 1), 1.)
                    } else {
                        (c, 0.)
                    };
                    let (hu, su) = if z > 0 { (g.top(i - w), 1.) } else { (c, 0.) };
                    let (hd, sd) = if z + 1 < h {
                        (g.top(i + w), 1.)
                    } else {
                        (c, 0.)
                    };
                    let dx = if sl + sr > 0. {
                        (hr - hl) / ((sl + sr) * g.pitch)
                    } else {
                        0.
                    };
                    let dz = if su + sd > 0. {
                        (hd - hu) / ((su + sd) * g.pitch)
                    } else {
                        0.
                    };
                    out[i] = dx.hypot(dz).atan().to_degrees();
                }
            }
            out
        }
        DerivedField::WaterDepth => {
            let half = f64::from(g.pitch) * 0.5;
            (0..n)
                .map(|i| {
                    let ground = f64::from(g.top(i));
                    let head = crate::water::surface_head(g, i, half, half, ground);
                    (head - ground).max(0.) as f32
                })
                .collect()
        }
        DerivedField::Moisture => (0..n)
            .map(|i| (g.rain[i] + 0.35 * g.water[i].min(2.)).max(0.))
            .collect(),
        DerivedField::Habitat => (0..n).map(|i| ecology::habitat(g, i)).collect(),
        DerivedField::CanopyShade => {
            let cx = g.origin[0] + (g.width as f32 - 1.) * 0.5 * g.pitch;
            let cz = g.origin[1] + (g.height as f32 - 1.) * 0.5 * g.pitch;
            let radius = (g.width as f32 * g.pitch).hypot(g.height as f32 * g.pitch);
            let shade = ecology::canopy_shade(g, cx, cz, radius);
            if shade.is_empty() {
                vec![0.; n]
            } else {
                shade
            }
        }
        DerivedField::SoilThickness => g.sediment.clone(),
        DerivedField::LavaThickness => g.lava.clone(),
        DerivedField::Regolith => g.weathering.clone(),
        DerivedField::Insolation => (0..n).map(|i| tools::cell_insolation(g, i)).collect(),
        DerivedField::SnowDepth => g.snow.clone(),
        DerivedField::Wetness => (0..n)
            .map(|i| (g.water_table[i] + 0.45 * g.water[i].min(2.) + 0.35 * g.rain[i]).clamp(0., 1.))
            .collect(),
    }
}

/// Convert a derived scalar field into an 8-bit influence mask matching `[min, max]` with optional feathering.
pub fn evaluate_field_mask(values: &[f32], mask: &InfluenceMask) -> Vec<u8> {
    let feather = mask.feather.unwrap_or(0.).max(0.);
    values
        .iter()
        .map(|&v| {
            let lo = match mask.min {
                Some(m) if feather > 0. => smooth(m - feather, m + feather, v),
                Some(m) => f32::from(v >= m),
                None => 1.,
            };
            let hi = match mask.max {
                Some(m) if feather > 0. => 1. - smooth(m - feather, m + feather, v),
                Some(m) => f32::from(v <= m),
                None => 1.,
            };
            let mut w = (lo * hi).clamp(0., 1.);
            if mask.invert {
                w = 1. - w;
            }
            (w * 255.).round() as u8
        })
        .collect()
}

fn resolve_mask(
    plan: &PlannedInfluence,
    global: Option<&[u8]>,
    g: &Grid,
    runtime: &mut InfluenceRuntime,
) -> Option<Vec<u8>> {
    let field_bytes = plan.field_mask.as_ref().map(|fm| {
        if fm.frozen {
            runtime
                .frozen_field_mask
                .get_or_insert_with(|| evaluate_field_mask(&compute_derived_field(g, fm.field), fm))
                .clone()
        } else {
            evaluate_field_mask(&compute_derived_field(g, fm.field), fm)
        }
    });
    if global.is_none()
        && plan.paint_mask.is_none()
        && field_bytes.is_none()
        && (plan.priority - 1.0).abs() <= f32::EPSILON
    {
        return None;
    }
    let n = g.bed.len();
    let mut out = vec![0_u8; n];
    for (i, slot) in out.iter_mut().enumerate() {
        let mut w = plan.priority;
        if let Some(gm) = global {
            w *= f32::from(gm[i]) / 255.;
        }
        if let Some(pm) = &plan.paint_mask {
            w *= f32::from(pm[i]) / 255.;
        }
        if let Some(fm) = &field_bytes {
            w *= f32::from(fm[i]) / 255.;
        }
        *slot = (w.clamp(0., 1.) * 255.).round() as u8;
    }
    Some(out)
}

pub(super) fn spatial_weight(g: &Grid, i: usize, cx: f32, cz: f32, radius: f32, mask: Option<&[u8]>) -> f32 {
    if !g.active[i] {
        return 0.;
    }
    let (x, z) = g.pos(i);
    let r = (x - cx).hypot(z - cz);
    if radius > 0. && r > radius + g.pitch {
        return 0.;
    }
    let radial = if radius > 0. {
        1. - smooth(0.35 * radius, radius, r)
    } else {
        1.
    };
    radial * mask.map_or(1., |m| f32::from(m[i]) / 255.)
}

/// Advect marine vapour across the grid along wind bearing and apply rain-shadow diversion.
fn apply_orographic_rain(
    g: &mut Grid,
    p: &OrographicParams,
    mask: Option<&[u8]>,
) -> f64 {
    let n = g.bed.len();
    let (w, h) = (g.width, g.height);
    let [cx, cz] = g.local_point(p.x, p.z);
    let rad = p.bearing.to_radians();
    // Wind blows toward (wx, wz) in grid coordinates (0 = North/-Z, 90 = East/+X).
    let (wx, wz) = (rad.sin(), -rad.cos());
    let stride = (g.pitch / 8.).clamp(0.1, 16.);
    let marine_decay = 0.76_f32.powf(stride);
    let land_decay = 0.66_f32.powf(stride);
    let sea_vapour = (0.79 + 0.7 * p.bias).max(0.05);

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        let (ax, az) = g.pos(a);
        let (bx, bz) = g.pos(b);
        (ax * wx + az * wz).total_cmp(&(bx * wx + bz * wz))
    });

    let mut vapour = vec![sea_vapour; n];
    let mut shower = vec![0_f32; n];
    let mut local_rain = vec![0_f32; n];

    let sample_upwind = |arr: &[f32], x: usize, z: usize| -> f32 {
        let ux = x as f32 - wx;
        let uz = z as f32 - wz;
        if ux < 0. || uz < 0. || ux > (w - 1) as f32 || uz > (h - 1) as f32 {
            return f32::NAN;
        }
        let x0 = ux.floor() as usize;
        let z0 = uz.floor() as usize;
        let x1 = (x0 + 1).min(w - 1);
        let z1 = (z0 + 1).min(h - 1);
        let fx = ux - x0 as f32;
        let fz = uz - z0 as f32;
        let v00 = arr[z0 * w + x0];
        let v10 = arr[z0 * w + x1];
        let v01 = arr[z1 * w + x0];
        let v11 = arr[z1 * w + x1];
        (v00 * (1. - fx) + v10 * fx) * (1. - fz) + (v01 * (1. - fx) + v11 * fx) * fz
    };

    let is_dry = |idx: usize| g.sea_dry(f64::from(g.top(idx)));
    for i in order {
        let (ix, iz) = (i % w, i / w);
        let up_v = sample_upwind(&vapour, ix, iz);
        let up_s = sample_upwind(&shower, ix, iz);
        let mut v = if up_v.is_finite() { up_v } else { sea_vapour };
        let mut s = if up_s.is_finite() { up_s } else { 0. };
        if !is_dry(i) {
            v += (sea_vapour - v).clamp(-0.026 * stride, 0.026 * stride);
            s *= marine_decay;
        } else {
            let elev = (g.top(i) - g.sea_level.unwrap_or(0.)).max(0.);
            let cap = sea_vapour * (-elev / 95.).exp();
            let dep = (v - cap).max(0.);
            v -= dep;
            s = s * land_decay + dep;
            local_rain[i] = 0.045 * v + dep + 0.28 * s;
        }
        vapour[i] = v;
        shower[i] = s;
    }

    if let Some([sx, sz]) = p.shelter {
        let [lsx, lsz] = g.local_point(f64::from(sx), f64::from(sz));
        let step_x = (wx * (56. / g.pitch)).round() as isize;
        let step_z = (wz * (56. / g.pitch)).round() as isize;
        let snapshot = local_rain.clone();
        for (i, &src) in snapshot.iter().enumerate() {
            if !is_dry(i) {
                continue;
            }
            let Some(dest) = g.offset(i, step_x, step_z) else {
                continue;
            };
            if !is_dry(dest) {
                continue;
            }
            let (x, z) = g.pos(i);
            let d = ((x - lsx) / 23.).hypot((z - lsz) / 51.);
            if d < 1. {
                let sh = 0.92 * (1. - smooth(0., 1., d));
                let moved = src * sh;
                local_rain[i] -= moved;
                local_rain[dest] += moved;
            }
        }
    }

    let mut added = 0_f64;
    for (i, &r) in local_rain.iter().enumerate() {
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i <= 0. || r <= 0. {
            continue;
        }
        let delta = r * p.strength * 0.25 * w_i;
        let next = (g.rain[i] + delta).clamp(0., 5.);
        added += f64::from(next - g.rain[i]);
        g.rain[i] = next;
    }
    added
}

/// Alongshore sediment transport from wave-exposed headlands to sheltered bays and shallow seabed.
fn apply_coastal_drift(
    g: &mut Grid,
    p: &CoastalParams,
    mask: Option<&[u8]>,
) -> f64 {
    let n = g.bed.len();
    let [cx, cz] = g.local_point(p.x, p.z);
    let rad = p.bearing.to_radians();
    let (wx, wz) = (rad.sin(), -rad.cos());
    let mut moved_total = 0_f64;
    let mut additions = vec![0_f32; n];
    g.change.fill(0.);

    for i in 0..n {
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i <= 0. || g.is_below_sea(f64::from(g.top(i))) {
            continue;
        }
        let sea = g.sea_level.unwrap_or(0.);
        if g.top(i) - sea > 10. {
            continue;
        }
        // Check exposure to open water or wet coast neighbors.
        let mut nx = 0_f32;
        let mut nz = 0_f32;
        let mut sea_neighbors = Vec::new();
        let mut shore_neighbors = Vec::new();
        for (dx, dz) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
            if let Some(nb) = g.offset(i, dx, dz) {
                if g.is_below_sea(f64::from(g.top(nb))) || g.water[nb] > 0.25 {
                    nx += dx as f32;
                    nz += dz as f32;
                    sea_neighbors.push(nb);
                } else if (g.top(nb) - sea) <= 10. {
                    shore_neighbors.push((nb, dx as f32, dz as f32));
                }
            }
        }
        let n_len = nx.hypot(nz);
        if n_len <= 0. {
            continue;
        }
        let (ox, oz) = (nx / n_len, nz / n_len);
        let fetch = (-(ox * wx + oz * wz)).max(0.);
        if fetch <= 0.05 && g.sediment[i] <= 0.01 {
            continue;
        }
        let armor = crate::settlement::cell_armor(g, i);
        let resistance = (g.cohesion[i] + 0.6 * armor).clamp(0., 0.98);
        let available = g.sediment[i] + 0.15 * g.weathering[i];
        let max_erode = (0.12 * p.strength * (0.15 + 0.85 * fetch) * (1.05 - resistance) * w_i)
            .min(available);
        if max_erode <= 1e-5 {
            continue;
        }
        let (sed_taken, _, _, _) = g.strip_top(i, max_erode, true);
        let rock_taken = if sed_taken < max_erode {
            g.detach_bed(i, (max_erode - sed_taken) * 0.25)
        } else {
            0.
        };
        let eroded = sed_taken + rock_taken;
        if eroded <= 0. {
            continue;
        }
        g.change[i] -= eroded;
        moved_total += f64::from(eroded);

        // Split transported sand: most drifts alongshore toward downstream shore neighbors, rest offshore.
        let mut best_shore = None;
        let mut best_dot = 0_f32;
        for (nb, dx, dz) in shore_neighbors {
            let dot = dx * wx + dz * wz;
            if dot > best_dot && g.active[nb] {
                best_dot = dot;
                best_shore = Some(nb);
            }
        }
        if let Some(target) = best_shore {
            let offshore = eroded * 0.15;
            additions[target] += eroded - offshore;
            if let Some(&sea_nb) = sea_neighbors.first() {
                if g.active[sea_nb] {
                    additions[sea_nb] += offshore;
                } else {
                    additions[target] += offshore;
                }
            }
        } else if let Some(&sea_nb) = sea_neighbors.first() {
            if g.active[sea_nb] {
                additions[sea_nb] += eroded;
            }
        }
    }

    for (i, amount) in additions.into_iter().enumerate() {
        if amount <= 0. {
            continue;
        }
        g.deposit_layer(i, 9, amount);
        g.change[i] += amount;
    }
    moved_total * f64::from(g.pitch).powi(2)
}

/// Trigger unsupported cave/arch roof collapse using lateral support spans, depositing fractured gravel talus.
fn apply_rock_collapse(
    g: &mut Grid,
    p: &CollapseParams,
    mask: Option<&[u8]>,
) -> f64 {
    let n = g.bed.len();
    let [cx, cz] = g.local_point(p.x, p.z);
    let max_span = (p.max_span / p.strength.max(0.25)).max(g.pitch);
    let mut distance = vec![usize::MAX; n];
    let mut queue = Vec::new();
    let mut roof_span: Vec<Option<[f32; 2]>> = vec![None; n];

    for (i, slot) in roof_span.iter_mut().enumerate() {
        if let Some(&[bot, top]) = g.caves[i].last() {
            if g.bed[i] > top && top > bot {
                *slot = Some([top, g.bed[i]]);
                continue;
            }
        }
        distance[i] = 0;
        queue.push(i);
    }

    let mut at = 0;
    while at < queue.len() {
        let i = queue[at];
        at += 1;
        if (distance[i] + 1) as f32 * g.pitch > max_span {
            continue;
        }
        let a = roof_span[i];
        for (dx, dz) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
            let Some(k) = g.offset(i, dx, dz) else {
                continue;
            };
            if distance[k] != usize::MAX {
                continue;
            }
            let Some([kb, kt]) = roof_span[k] else {
                continue;
            };
            let connected = match a {
                None => kb <= g.bed[i],
                Some([ab, atp]) => ab.max(kb) <= atp.min(kt),
            };
            if connected {
                distance[k] = distance[i] + 1;
                queue.push(k);
            }
        }
    }

    g.change.fill(0.);
    let mut collapsed = 0_f64;
    for i in 0..n {
        if distance[i] != usize::MAX || roof_span[i].is_none() {
            continue;
        }
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i <= 0. {
            continue;
        }
        let Some([void_bot, void_top]) = g.caves[i].pop() else {
            continue;
        };
        let drop = (void_top - void_bot).max(0.);
        let roof = (g.bed[i] - void_top).max(0.);
        let shatter = (0.25 * roof).min(g.bed[i] - g.floor).max(0.);
        g.bed[i] -= drop + shatter;
        g.deposit_layer(i, 6, shatter);
        g.weathering[i] = 1.0;
        g.detail.remove(&i);
        g.refinement.remove(&i);
        g.change[i] = -drop;
        g.ecology.uproot(i, |_| true);
        g.ecology.clear_cover(i);
        collapsed += f64::from(drop) * f64::from(g.pitch).powi(2);
    }
    if collapsed > 0. {
        crate::water::compartments::remap(g);
    }
    collapsed
}

pub(crate) fn step_influence(
    plan: &PlannedInfluence,
    tick: usize,
    grid: &mut Grid,
    recipe: &Recipe,
    global_influence: Option<&[u8]>,
    runtime: &mut InfluenceRuntime,
    exclude: &mut dyn FnMut(usize, f32),
) -> Result<bool, String> {
    if !plan.is_active_at(tick) {
        return Ok(false);
    }
    runtime.executed_ticks += 1;
    if plan.muted {
        runtime.last_reason = Some("muted");
        if matches!(plan.op, InfluenceOp::Pass(_)) {
            let InfluenceOp::Pass(pass_op) = &plan.op else {
                unreachable!()
            };
            runtime.pass_report = Some(crate::process::muted_budget(pass_op, 1));
        }
        return Ok(true);
    }

    let mask = resolve_mask(plan, global_influence, grid, runtime);
    if let Some(m) = &mask {
        if !m.iter().any(|&v| v > 0) {
            runtime.stalled_streak += 1;
            runtime.max_stalled_streak = runtime.max_stalled_streak.max(runtime.stalled_streak);
            runtime.last_reason = Some("empty_mask");
            return Ok(true);
        }
    }

    let phase = plan.scheduled_phase(tick);
    let area = f64::from(grid.pitch).powi(2);
    let mut needs_post_assess = false;
    let delta_activity: f64;

    match &plan.op {
        InfluenceOp::Pass(op) => {
            let pass = runtime.pass.get_or_insert_with(|| {
                let mut ps = PassState::new(grid, op, mask.as_deref(), true);
                ps.transform_key = Some(plan.id.clone());
                ps
            });
            if plan.field_mask.as_ref().is_some_and(|fm| !fm.frozen) {
                pass.update_influence(grid, op, mask.as_deref());
            }
            let water_before = crate::water::volume(grid);
            let plants_before = grid.ecology.plants.len();
            let centres_before = grid.settlements.centres.len();
            let structs_before = grid.settlements.structures.len();
            let mineral_before = grid.minerals.seams.len();
            pass.advance(grid, op, recipe.variation, 1, "cpu")?;
            let mut record = pass.record(grid, op);
            if !pass.settlement_progress.damaged.is_empty() || !runtime.damaged_structures.is_empty()
            {
                runtime
                    .damaged_structures
                    .extend(pass.settlement_progress.damaged.iter().cloned());
                record["structures_damaged"] = json!(runtime.damaged_structures.len());
            }
            runtime.pass_report = Some(record);
            let terrain_delta: f64 = grid.change.iter().map(|v| f64::from(v.abs())).sum();
            let water_delta = (crate::water::volume(grid) - water_before).abs();
            let bio_delta = (grid.ecology.plants.len() as isize - plants_before as isize).abs()
                + (grid.settlements.centres.len() as isize - centres_before as isize).abs()
                + (grid.settlements.structures.len() as isize - structs_before as isize).abs()
                + (grid.minerals.seams.len() as isize - mineral_before as isize).abs();
            delta_activity = terrain_delta + water_delta + bio_delta as f64 + pass.shifted_columns as f64;
        }
        InfluenceOp::Rain(event) => {
            grid.change.fill(0.);
            let added = apply_rain_event(grid, event, mask.as_deref());
            runtime.accum_a += added;
            delta_activity = added.abs();
            needs_post_assess = true;
        }
        InfluenceOp::Ash(event) => {
            let (emitted, retained, exported, solid) =
                apply_ash_event(grid, event, mask.as_deref(), exclude);
            runtime.accum_a += emitted;
            runtime.accum_b += retained;
            runtime.accum_c += exported;
            delta_activity = retained + solid.abs();
            needs_post_assess = true;
        }
        InfluenceOp::Excavate(exc) => {
            let change = exc.step(grid, phase, &mut runtime.cuts, exclude)?;
            runtime.spoil.add(change);
            let moved = change.rock + change.lava + change.sediment + change.ash;
            delta_activity = moved * area + change.solid_delta.abs() * area;
            needs_post_assess = true;
        }
        InfluenceOp::OrographicRain(params) => {
            let added = apply_orographic_rain(grid, params, mask.as_deref());
            runtime.accum_a += added;
            delta_activity = added;
            needs_post_assess = true;
        }
        InfluenceOp::CoastalDrift(params) => {
            let moved = apply_coastal_drift(grid, params, mask.as_deref());
            runtime.accum_a += moved;
            delta_activity = moved;
            needs_post_assess = true;
        }
        InfluenceOp::RockCollapse(params) => {
            let collapsed = apply_rock_collapse(grid, params, mask.as_deref());
            runtime.accum_a += collapsed;
            delta_activity = collapsed;
            needs_post_assess = true;
        }
        InfluenceOp::Spring(params) => {
            let vol = tools::apply_spring(grid, params, mask.as_deref());
            runtime.accum_a += vol;
            delta_activity = vol;
            needs_post_assess = true;
        }
        InfluenceOp::Drain(params) => {
            let vol = tools::apply_drain(grid, params, mask.as_deref());
            runtime.accum_a += vol;
            delta_activity = vol;
            needs_post_assess = true;
        }
        InfluenceOp::Dam(params) => {
            let vol = tools::apply_dam(grid, &plan.id, params, mask.as_deref());
            runtime.accum_a += vol;
            delta_activity = vol;
            needs_post_assess = true;
        }
        InfluenceOp::Weather(params) => {
            let vol = tools::apply_weather(grid, params, mask.as_deref());
            runtime.accum_a += vol;
            delta_activity = vol;
            needs_post_assess = true;
        }
        InfluenceOp::Snow(params) => {
            let vol = tools::apply_snow(grid, params, mask.as_deref());
            runtime.accum_a += vol;
            delta_activity = vol;
            needs_post_assess = true;
        }
        InfluenceOp::Glacier(params) => {
            let vol = tools::apply_glacier(grid, params, mask.as_deref());
            runtime.accum_a += vol;
            delta_activity = vol;
            needs_post_assess = true;
        }
        InfluenceOp::Wildfire(params) => {
            let area_burned = tools::apply_wildfire(grid, params, mask.as_deref());
            runtime.accum_a += area_burned;
            delta_activity = area_burned;
            needs_post_assess = true;
        }
        InfluenceOp::StormSurge(params) => {
            let moved = tools::apply_storm_surge(grid, params, mask.as_deref());
            runtime.accum_a += moved;
            delta_activity = moved;
            needs_post_assess = true;
        }
        InfluenceOp::SeismicFatigue(params) => {
            let shaken = tools::apply_seismic_fatigue(grid, params, mask.as_deref());
            runtime.accum_a += shaken;
            delta_activity = shaken;
            needs_post_assess = true;
        }
        InfluenceOp::Quarry(params) => {
            let cut = tools::apply_quarry(grid, params, mask.as_deref());
            runtime.accum_a += cut;
            delta_activity = cut;
            needs_post_assess = true;
        }
        InfluenceOp::Wall(params) => {
            let count = tools::apply_wall(grid, &plan.id, params, mask.as_deref());
            runtime.accum_a += count;
            delta_activity = count;
            needs_post_assess = true;
        }
        InfluenceOp::Scatter(params) => {
            let added = tools::apply_scatter(grid, params, mask.as_deref());
            runtime.accum_a += added;
            delta_activity = added;
        }
    }

    if delta_activity > 1e-6 {
        runtime.effective_ticks += 1;
        runtime.stalled_streak = 0;
        runtime.last_reason = None;
    } else {
        runtime.stalled_streak += 1;
        runtime.max_stalled_streak = runtime.max_stalled_streak.max(runtime.stalled_streak);
        runtime.last_reason = Some("no_op_equilibrium");
    }

    Ok(needs_post_assess)
}

pub(crate) fn format_report(
    plan: &PlannedInfluence,
    runtime: &InfluenceRuntime,
    current_cycle: usize,
    area: f64,
) -> Value {
    let status = if plan.muted {
        "muted"
    } else if runtime.executed_ticks == 0 {
        "pending"
    } else if runtime.stalled_streak >= 3
        || (current_cycle >= plan.end_tick && runtime.effective_ticks == 0)
    {
        "stalled"
    } else if current_cycle >= plan.end_tick {
        "completed"
    } else {
        "active"
    };

    let budget = match plan.kind {
        InfluenceKind::Pass(_) => runtime.pass_report.clone().unwrap_or_else(|| json!({})),
        InfluenceKind::Rain => json!({ "rain_supply_added": runtime.accum_a }),
        InfluenceKind::Ash => json!({
            "emitted_m3": runtime.accum_a,
            "retained_m3": runtime.accum_b,
            "exported_m3": runtime.accum_c,
            "balance_m3": runtime.accum_b + runtime.accum_c - runtime.accum_a,
        }),
        InfluenceKind::Excavate => {
            let s = runtime.spoil;
            let removed = s.rock + s.lava + s.sediment;
            json!({
                "removed_m3": removed * area,
                "rock_m3": s.rock * area,
                "lava_m3": s.lava * area,
                "sediment_m3": s.sediment * area,
                "ash_m3": s.ash * area,
                "balance_m3": (s.solid_delta + removed) * area,
            })
        }
        InfluenceKind::OrographicRain => json!({ "moisture_added": runtime.accum_a }),
        InfluenceKind::CoastalDrift => json!({ "drift_moved_m3": runtime.accum_a }),
        InfluenceKind::RockCollapse => json!({ "collapsed_void_m3": runtime.accum_a }),
        InfluenceKind::Spring => json!({ "spring_discharge_m3": runtime.accum_a }),
        InfluenceKind::Drain => json!({ "drained_m3": runtime.accum_a }),
        InfluenceKind::Dam => json!({ "dam_built_m3": runtime.accum_a }),
        InfluenceKind::Weather => json!({ "weathered_m3": runtime.accum_a }),
        InfluenceKind::Snow => json!({ "snow_volume_m3": runtime.accum_a }),
        InfluenceKind::Glacier => json!({ "glacial_moved_m3": runtime.accum_a }),
        InfluenceKind::Wildfire => json!({ "burned_m2": runtime.accum_a }),
        InfluenceKind::StormSurge => json!({ "surge_moved_m3": runtime.accum_a }),
        InfluenceKind::SeismicFatigue => json!({ "seismic_moved_m3": runtime.accum_a }),
        InfluenceKind::Quarry => json!({ "quarried_m3": runtime.accum_a }),
        InfluenceKind::Wall => json!({ "wall_segments": runtime.accum_a }),
        InfluenceKind::Scatter => json!({ "props_scattered": runtime.accum_a }),
    };

    json!({
        "id": plan.id,
        "kind": plan.kind.name(),
        "start_tick": plan.start_tick,
        "end_tick": plan.end_tick,
        "cadence": plan.cadence,
        "phase_order": plan.phase_order,
        "priority": plan.priority,
        "muted": plan.muted,
        "executed_ticks": runtime.executed_ticks,
        "effective_ticks": runtime.effective_ticks,
        "stalled_streak": runtime.stalled_streak,
        "max_stalled_streak": runtime.max_stalled_streak,
        "status": status,
        "reason": runtime.last_reason,
        "report": budget,
    })
}
