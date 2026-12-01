use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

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
    Talus,
    Runoff,
    Vent,
    Wind,
    Resonance,
    Ward,
    Flood,
    Karst,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pass {
    pub kind: Kind,
    pub cycles: usize,
    pub strength: f32,
    pub x: i32,
    pub z: i32,
    pub radius: u32,
    pub bearing: u32,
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
            kind,
            cycles,
            strength,
            x,
            z,
            radius,
            bearing,
            caption: String::new(),
            chapter: String::new(),
        }
    }
    pub fn axis(&self) -> (f32, f32) {
        let a = (self.bearing as f32).to_radians();
        (a.sin(), -a.cos())
    }
    pub fn valid(&self) -> bool {
        (1..=48).contains(&self.cycles)
            && (0.1..=8.0).contains(&self.strength)
            && self.bearing < 360
            && self.x.unsigned_abs() <= 32768
            && self.z.unsigned_abs() <= 32768
            && ((40..=1600).contains(&self.radius)
                || self.radius == 0 && matches!(self.kind, Kind::Talus | Kind::Runoff | Kind::Wind))
            && self.caption.chars().count() <= 80
            && self.chapter.chars().count() <= 80
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Weather {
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
            && self.x.unsigned_abs() <= 32768
            && self.z.unsigned_abs() <= 32768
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
        if self.revision != 1
            || !matches!(self.model.as_str(), "workbench" | "massif")
            || self.variation > i32::MAX as u32
            || self.substrate > 2
        {
            return Err("Unknown model, variation, substrate or recipe revision".into());
        }
        if !(17..=513).contains(&w) || !(17..=513).contains(&h) || !(1.0..=64.0).contains(&p) {
            return Err("Use 17–513 samples per side and a pitch of 1–64 metres".into());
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
        if passes.len() > 20
            || passes.iter().any(|s| !s.valid())
            || passes.iter().map(|s| s.cycles).sum::<usize>() > 128
        {
            return Err("Invalid operation or sequence budget (20 passes, 128 cycles)".into());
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
