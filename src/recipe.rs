use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Imported corner limit plus the maximum 513-cell extent at 64 m pitch.
pub const WORLD_LIMIT: u32 = 10_000_000 + 513 * 64;

pub const MATERIALS: [&str; 11] = [
    "loam",
    "sand",
    "clay",
    "peat",
    "gravel",
    "chalk",
    "basalt",
    "mudstone",
    "sandstone",
    "sea_ice",
    "ash_loam",
];
pub const HARDNESS: [f32; 11] = [
    0.20, 0.10, 0.34, 0.14, 0.42, 0.55, 0.92, 0.43, 0.78, 0.38, 0.24,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Fault,
    Convergence,
    Rift,
    Transform,
    Roots,
    Mycelium,
    #[serde(rename = "giant_tree")]
    GiantTree,
    #[serde(rename = "giant_mushroom")]
    GiantMushroom,
    Forest,
    Herbs,
    Beach,
    Talus,
    Runoff,
    Dune,
    Crystal,
    Succession,
    Vent,
    Wind,
    Resonance,
    Ward,
    Flood,
    Karst,
    Building,
    Town,
    Port,
    Farm,
    Road,
    Ruin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    #[default]
    Natural,
    Windswept,
    Weeping,
    Bell,
    Shelves,
    Glade,
    Avenue,
    Ribbon,
    Ring,
    Crescent,
    Bars,
    Cottage,
    Tower,
    Mill,
    Market,
    Storehouse,
    Workshop,
    Farmstead,
    Vineyard,
    Fishery,
    Refuge,
}

impl Form {
    pub fn natural(&self) -> bool {
        *self == Self::Natural
    }
    fn supports(self, kind: Kind) -> bool {
        match self {
            Self::Natural => true,
            Self::Windswept | Self::Weeping => kind == Kind::GiantTree,
            Self::Bell | Self::Shelves => kind == Kind::GiantMushroom,
            Self::Glade | Self::Avenue => kind == Kind::Forest,
            Self::Ribbon | Self::Ring => kind == Kind::Herbs,
            Self::Crescent | Self::Bars => kind == Kind::Beach,
            Self::Vineyard => kind == Kind::Farm,
            Self::Cottage | Self::Tower | Self::Mill | Self::Market | Self::Storehouse
                | Self::Workshop | Self::Farmstead | Self::Fishery | Self::Refuge => kind == Kind::Building,
        }
    }

    /// Brush coordinates are fractions of radius, measured forward and right of the bearing.
    pub(crate) fn footprint(self, along: f32, across: f32, spread: f32) -> f32 {
        let band =
            |distance: f32, width: f32| 1. - smooth(0.55, 1., distance.abs() / (width * spread));
        match self {
            Self::Glade => smooth(0.40 * spread, 0.40 * spread + 0.15, along.hypot(across)),
            Self::Avenue => band(across.abs() - 0.42, 0.15),
            Self::Ribbon => band(across - 0.30 * (3.4 * along).sin(), 0.16),
            Self::Ring => band(along.hypot(across) - 0.62, 0.15),
            Self::Crescent => band(along - 0.24 + 0.85 * across * across, 0.23),
            Self::Bars => {
                let phase = (along + 0.20 * across * across) / 0.38;
                band(phase - phase.round(), 0.22)
            }
            _ => 1.,
        }
    }
}

fn one() -> f32 {
    1.
}
fn is_one(value: &f32) -> bool {
    *value == 1.
}
fn is_false(value: &bool) -> bool {
    !value
}
fn default_sea_level() -> Option<f32> {
    Some(0.)
}
fn is_default_sea_level(value: &Option<f32>) -> bool {
    *value == Some(0.)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwigFocus {
    pub center_m: [f32; 3],
    pub radius_m: f32,
}

fn de_round_i32<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    let v = f64::deserialize(d)?;
    if !v.is_finite() || v < i32::MIN as f64 || v > i32::MAX as f64 {
        return Err(serde::de::Error::custom("Coordinate out of range"));
    }
    Ok(v.round() as i32)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pass {
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    pub kind: Kind,
    pub cycles: usize,
    pub strength: f32,
    #[serde(deserialize_with = "de_round_i32")]
    pub x: i32,
    #[serde(deserialize_with = "de_round_i32")]
    pub z: i32,
    pub radius: u32,
    pub bearing: u32,
    #[serde(default, skip_serializing_if = "Form::natural")]
    pub form: Form,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub spread: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub flowering: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_road_grade_pct: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_axes: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twig_length_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twig_focus: Option<TwigFocus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specimen_seed: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub chapter: String,
}
impl Pass {
    pub fn new(
        kind: Kind,
        cycles: usize,
        strength: f32,
        x: i32,
        z: i32,
        radius: u32,
        bearing: u32,
    ) -> Self {
        Self {
            muted: false,
            kind,
            cycles,
            strength,
            x,
            z,
            radius,
            bearing,
            form: Form::Natural,
            spread: 1.,
            flowering: false,
            height_m: None,
            resolution_m: None,
            max_road_grade_pct: None,
            root_axes: None,
            twig_length_m: None,
            twig_focus: None,
            specimen_seed: None,
            caption: String::new(),
            chapter: String::new(),
        }
    }
    pub fn axis(&self) -> (f32, f32) {
        let a = (self.bearing as f32).to_radians();
        (a.sin(), -a.cos())
    }
    pub(crate) fn footprint(&self, offset: [f32; 2], size: [f32; 2]) -> f32 {
        if self.radius == 0 {
            return 1.;
        }
        let spacing = self.radius as f32
            * if self.form.natural() {
                0.12
            } else {
                0.045 * self.spread
            };
        rectangle_average(size, spacing, |x, z| {
            self.weight_at(offset[0] + x, offset[1] + z)
        })
    }

    pub(crate) fn weight_at(&self, dx: f32, dz: f32) -> f32 {
        if self.radius == 0 {
            return 1.;
        }
        let r = self.radius as f32;
        let radial = 1. - smooth(0.72, 1., dx.hypot(dz) / r);
        if radial == 0. || self.form.natural() {
            return radial;
        }
        let (ax, az) = self.axis();
        radial
            * self.form.footprint(
                (dx * ax + dz * az) / r,
                (dz * ax - dx * az) / r,
                self.spread,
            )
    }

    pub fn valid(&self) -> bool {
        (1..=256).contains(&self.cycles)
            && self.resolution_m.is_none_or(|v| v.is_finite() && v > 0.)
            && self.max_road_grade_pct.is_none_or(|pct| {
                matches!(
                    self.kind,
                    Kind::Road | Kind::Town | Kind::Farm | Kind::Port | Kind::Building
                ) && (1.0..=40.0).contains(&pct)
            })
            && self.form.supports(self.kind)
            && (0.5..=1.8).contains(&self.spread)
            && (self.spread == 1.
                || matches!(
                    self.kind,
                    Kind::GiantTree
                        | Kind::GiantMushroom
                        | Kind::Forest
                        | Kind::Herbs
                        | Kind::Beach
                ))
            && (!self.flowering || self.kind == Kind::Herbs)
            && self
                .root_axes
                .is_none_or(|n| self.kind == Kind::GiantTree && (1..=12).contains(&n))
            && self
                .twig_length_m
                .is_none_or(|v| self.kind == Kind::GiantTree && (0.01..=2400.).contains(&v))
            && self.twig_focus.is_none_or(|f| {
                self.twig_length_m.is_some()
                    && (0.01..=32768.).contains(&f.radius_m)
                    && f.center_m.iter().all(|v| v.abs() <= 32768.)
            })
            && self.specimen_seed.is_none_or(|s| {
                matches!(self.kind, Kind::GiantTree | Kind::GiantMushroom) && s <= i32::MAX as u32
            })
            && self.height_m.is_none_or(|h| {
                matches!(self.kind, Kind::GiantTree | Kind::GiantMushroom)
                    && (4. ..=2400.).contains(&h)
            })
            && (0.1..=8.0).contains(&self.strength)
            && self.bearing < 360
            && self.x.unsigned_abs() <= WORLD_LIMIT
            && self.z.unsigned_abs() <= WORLD_LIMIT
            && ((4..=1600).contains(&self.radius)
                || self.radius == 0 && matches!(self.kind, Kind::Talus | Kind::Runoff | Kind::Wind))
            && self.caption.chars().count() <= 80
            && self.chapter.chars().count() <= 80
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Weather {
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    pub kind: String,
    pub x: i32,
    pub z: i32,
    pub radius: u32,
    pub strength: u32,
    pub bearing: u32,
}
impl Weather {
    pub(crate) fn valid(&self) -> bool {
        matches!(self.kind.as_str(), "rain" | "ash")
            && self.x.unsigned_abs() <= WORLD_LIMIT
            && self.z.unsigned_abs() <= WORLD_LIMIT
            && (80..=640).contains(&self.radius)
            && (1..=5).contains(&self.strength)
            && self.bearing < 360
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub cohesion: f32,
    pub weathering: f32,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Recipe {
    pub model: String,
    pub revision: u32,
    pub variation: u32,
    #[serde(default)]
    pub substrate: u8,
    #[serde(default)]
    pub passes: Option<Vec<Pass>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<Weather>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, Material>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uplift: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<u32>,
    #[serde(default = "default_sea_level", skip_serializing_if = "is_default_sea_level")]
    pub sea_level: Option<f32>,
    #[serde(flatten)]
    pub metadata: BTreeMap<String, Value>,
}
impl Recipe {
    pub fn domain(&self) -> (usize, usize, f32) {
        let massif = self.model == "massif";
        (
            self.width.unwrap_or(193),
            self.height.unwrap_or(if massif { 193 } else { 129 }),
            self.pitch.unwrap_or(if massif { 32.0 } else { 12.0 }),
        )
    }
    pub fn normalize(&mut self) -> Result<(), String> {
        let (w, h, p) = self.domain();
        if !(1..=2).contains(&self.revision)
            || !matches!(self.model.as_str(), "workbench" | "massif")
            || self.variation > i32::MAX as u32
            || self.substrate > 4
        {
            return Err("Unknown model, variation, substrate or recipe revision".into());
        }
        if !(17..=513).contains(&w) || !(17..=513).contains(&h) || !(1.0..=64.0).contains(&p) {
            return Err("Use 17–513 samples per side and a pitch of 1–64 metres".into());
        }
        if self
            .sea_level
            .is_some_and(|sl| !sl.is_finite() || !(-32768. ..=32768.).contains(&sl))
        {
            return Err("Sea level must be finite and within ±32768 metres".into());
        }
        if self.steps.unwrap_or(14) > 32 || !(50..=180).contains(&self.uplift.unwrap_or(100)) {
            return Err("Massif steps must be 0–32 and uplift 50–180 percent".into());
        }
        if self.events.len() > 16 || self.events.iter().any(|e| !e.valid()) {
            return Err("Invalid rain or ash event".into());
        }
        for (name, mat) in &self.materials {
            if !MATERIALS.contains(&name.as_str())
                || !(0.0..=1.0).contains(&mat.cohesion)
                || !(0.0..=4.0).contains(&mat.weathering)
            {
                return Err(format!("Invalid material properties for {name}"));
            }
        }
        let passes = self.passes.get_or_insert_with(|| {
            if self.model == "massif" {
                return vec![];
            }
            let radius = (w.min(h) as f32 * p * 0.21).clamp(40.0, 1600.0) as u32;
            let mut list = Vec::new();
            for (i, (x, z)) in [(-0.23, -0.13), (-0.04, 0.08), (0.21, -0.08)]
                .into_iter()
                .enumerate()
            {
                let id = hash(i as i32, 0, self.variation);
                list.push(Pass::new(
                    Kind::Vent,
                    16 + (id % 8) as usize,
                    4.0 + (id % 19) as f32 / 10.0,
                    (x * w as f32 * p) as i32,
                    (z * h as f32 * p) as i32,
                    radius,
                    id % 360,
                ));
            }
            list.push(Pass::new(
                Kind::Resonance,
                9,
                2.4,
                list[1].x,
                list[1].z,
                (radius / 2).max(40),
                0,
            ));
            list.push(Pass::new(Kind::Runoff, 5, 0.9, 0, 0, 0, 0));
            list.push(Pass::new(Kind::Talus, 6, 1.0, 0, 0, 0, 0));
            list
        });
        if passes.len() > 64
            || passes.iter().any(|s| !s.valid())
            || passes.iter().map(|s| s.cycles).sum::<usize>() > 512
        {
            return Err("Invalid operation or sequence budget (64 passes, 512 cycles)".into());
        }
        self.width = Some(w);
        self.height = Some(h);
        self.pitch = Some(p);
        if self.model == "massif" {
            self.steps.get_or_insert(14);
            self.uplift.get_or_insert(100);
        }
        Ok(())
    }
}
pub(crate) fn hash(x: i32, z: i32, seed: u32) -> u32 {
    let mut v = (x as u32).wrapping_mul(0x9e3779b9) ^ (z as u32).wrapping_mul(0x85ebca6b) ^ seed;
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb352d);
    v ^= v >> 15;
    v.wrapping_mul(0x846ca68b) ^ (v >> 16)
}
pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
pub(crate) fn noise(x: f32, z: f32, seed: u32) -> f32 {
    let (ix, iz) = (x.floor() as i32, z.floor() as i32);
    let at = |a, b| hash(a, b, seed) as f32 / u32::MAX as f32 * 2.0 - 1.0;
    let (u, v) = (
        smooth(0.0, 1.0, x - x.floor()),
        smooth(0.0, 1.0, z - z.floor()),
    );
    let mix = |a, b, t| a + (b - a) * t;
    mix(
        mix(at(ix, iz), at(ix + 1, iz), u),
        mix(at(ix, iz + 1), at(ix + 1, iz + 1), u),
        v,
    )
}

/// Midpoint area quadrature. Broad features take one sample per cell. Narrow
/// profiles get multiple samples across their physical width.
pub(crate) fn area_average(
    pitch: f32,
    spacing: f32,
    mut sample: impl FnMut(f32, f32) -> f32,
) -> f32 {
    rectangle_average([pitch; 2], spacing, &mut sample)
}
pub(crate) fn rectangle_average(
    size: [f32; 2],
    spacing: f32,
    mut sample: impl FnMut(f32, f32) -> f32,
) -> f32 {
    let [nx, nz] = size.map(|w| (w / spacing).ceil().max(1.) as usize);
    let offset = |k: usize, n: usize, w: f32| ((k as f32 + 0.5) / n as f32 - 0.5) * w;
    let mut sum = 0.;
    for z in 0..nz {
        for x in 0..nx {
            sum += sample(offset(x, nx, size[0]), offset(z, nz, size[1]));
        }
    }
    sum / (nx * nz) as f32
}
