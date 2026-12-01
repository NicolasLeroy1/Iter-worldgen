use crate::{
    grid::Grid,
    process::{mountain, replay},
    recipe::{Pass, Recipe, MATERIALS},
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn floats(a: &[f32]) -> String {
    B64.encode(a.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>())
}
pub fn unpack(s: &str, n: usize) -> Result<Vec<f32>, String> {
    let b = B64.decode(s).map_err(|e| e.to_string())?;
    if b.len() != n * 4 {
        return Err("Unexpected field length".into());
    }
    b.chunks_exact(4)
        .map(|v| {
            let f = f32::from_le_bytes(v.try_into().unwrap());
            if f.is_finite() {
                Ok(f)
            } else {
                Err("Non-finite terrain sample".into())
            }
        })
        .collect()
}
fn default_limit() -> i32 {
    -1
}
fn cpu() -> String {
    "cpu".into()
}
#[derive(Deserialize)]
pub struct Settings {
    #[serde(default = "default_limit")]
    cycles: i32,
    #[serde(default = "cpu")]
    backend: String,
}
impl Settings {
    fn limit(&self) -> Result<usize, String> {
        if !(-1..=128).contains(&self.cycles) || !matches!(self.backend.as_str(), "cpu" | "gpu") {
            return Err("Invalid cycle count or compute backend".into());
        }
        if self.backend == "gpu" && !cfg!(feature = "gpu") {
            return Err("This binary has CPU support only. Build with --features gpu.".into());
        }
        Ok(if self.cycles < 0 {
            usize::MAX
        } else {
            self.cycles as usize
        })
    }
}
#[derive(Deserialize)]
struct Bank {
    width: usize,
    height: usize,
    pitch: f32,
    origin: [f32; 2],
    floor: f32,
    bed: String,
    mask: String,
    ash: String,
    passes: Vec<Pass>,
    variation: i64,
    #[serde(flatten)]
    settings: Settings,
}
pub fn bank(v: Value) -> Result<Value, String> {
    let b: Bank = serde_json::from_value(v).map_err(|e| e.to_string())?;
    if !(3..=1025).contains(&b.width)
        || !(3..=1025).contains(&b.height)
        || !(0.01..=1024.).contains(&b.pitch)
        || b.passes.len() > 20
        || b.passes.iter().any(|p| !p.valid())
        || b.passes.iter().map(|p| p.cycles).sum::<usize>() > 128
    {
        return Err("Invalid substrate dimensions or operations".into());
    }
    let n = b.width * b.height;
    let bed = unpack(&b.bed, n * 3)?;
    let ash = unpack(&b.ash, n)?;
    let mask = B64.decode(b.mask).map_err(|e| e.to_string())?;
    if mask.len() != n || ash.iter().any(|a| *a < 0.) {
        return Err("Invalid substrate mask or ash".into());
    }
    let mut g = Grid::empty(b.width, b.height, b.pitch);
    g.origin = b.origin;
    g.floor = b.floor;
    for (i, col) in bed.chunks_exact(3).enumerate() {
        g.active[i] = mask[i] != 0;
        g.bed[i] = col[0];
        g.cohesion[i] = col[1].clamp(0., 1.);
        g.rain[i] = col[2].max(0.);
    }
    g.ash = ash;
    g.sediment.clone_from(&g.ash);
    g.original = g.heights();
    g.seal_rim();
    let budgets = replay(
        &mut g,
        &b.passes,
        b.variation as u32,
        b.settings.limit()?,
        &b.settings.backend,
    )?;
    let cut: Vec<_> = (0..n)
        .map(|i| bed[3 * i] + g.displacement[i] - g.bed[i])
        .collect();
    let mut result = json!({"surface":floats(&g.heights()),"erosion":floats(&cut),"sediment":floats(&g.sediment),"lava":floats(&g.lava),"ash":floats(&g.ash),"displacement":floats(&g.displacement),"water":floats(&g.water),"sections":floats(&sections(&g)),"last_change":floats(&g.change),"budgets":budgets});
    add_growth_fields(&mut result, &g);
    Ok(result)
}
fn add_growth_fields(survey: &mut Value, g: &Grid) {
    for (name, field) in [("roots", &g.roots), ("mycelium", &g.mycelium)] {
        if field.iter().any(|&v| v > 0.) {
            survey[name] = json!(floats(field));
        }
    }
}
#[derive(Deserialize)]
struct Request {
    recipe: Recipe,
    #[serde(default = "default_limit")]
    focus: i32,
    #[serde(flatten)]
    settings: Settings,
}
pub fn simulate(v: Value) -> Result<(Recipe, Grid, Vec<Value>, f64), String> {
    let mut req: Request = serde_json::from_value(v).map_err(|e| e.to_string())?;
    if req.focus != -1 {
        return Err("Invalid map recipe or focus".into());
    }
    let limit = req.settings.limit()?;
    req.recipe.normalize()?;
    let mut g = Grid::new(&req.recipe);
    let removed = if req.recipe.model == "massif" {
        mountain(&mut g, req.recipe.steps.unwrap())
    } else {
        0.
    };
    g.seal_rim();
    let budgets = replay(
        &mut g,
        req.recipe.passes.as_ref().unwrap(),
        req.recipe.variation,
        limit,
        &req.settings.backend,
    )?;
    Ok((req.recipe, g, budgets, removed))
}
fn sections(g: &Grid) -> Vec<f32> {
    let mut sections = Vec::new();
    for i in 0..g.bed.len() {
        let top = g.top(i);
        if g.lava[i] >= 0.01 {
            sections.extend([i as f32, top, g.bed[i], g.bed[i] + g.lava[i], 6.]);
        }
        for &[a, b] in &g.caves[i] {
            sections.extend([i as f32, top, a, b, -1.]);
        }
    }
    sections
}
pub fn sample(v: Value) -> Result<Value, String> {
    let (r, g, budgets, removed) = simulate(v)?;
    Ok(survey(&r, &g, &budgets, removed))
}

pub(crate) fn survey(r: &Recipe, g: &Grid, budgets: &[Value], removed: f64) -> Value {
    let elevation = g.heights();
    let cover: Vec<_> = elevation
        .iter()
        .enumerate()
        .flat_map(|(i, &top)| [u8::from(top > 0.), g.surface_material(i), 0, 0])
        .collect();
    let mut out = json!({"model":r.model,"recipe":r,"width":g.width,"height":g.height,"pitch":g.pitch,
        "origin":[g.origin[0]-g.pitch/2.,g.origin[1]-g.pitch/2.],"regions":[],"places":[],"cover":B64.encode(cover),
        "sections":floats(&sections(g)),"elevation":floats(&elevation),"sculpt":floats(&g.change),"rain":floats(&g.rain),"ash":floats(&g.initial_ash),"mobile_ash":floats(&g.ash),"water":floats(&g.water),
        "ash_emitted":g.ash_emitted,"ash_exported":g.ash_exported,"budgets":budgets});
    add_growth_fields(&mut out, g);
    if r.model == "massif" {
        out["erosion"] = json!(floats(
            &(0..elevation.len())
                .map(|i| g.original[i] - elevation[i])
                .collect::<Vec<_>>()
        ));
        out["uplifted"] = json!(floats(&g.original));
        out["eroded_volume"] = json!(removed);
    }
    out
}
pub fn volume(v: Value) -> Result<Vec<u8>, String> {
    let get = |key: &str| v.get(key).and_then(Value::as_f64).map(|v| v as f32);
    let bottom = get("bottom").unwrap_or(-128.);
    let top = get("top").unwrap_or(256.);
    let step = get("vertical_pitch").unwrap_or(4.);
    if !(0.125..=256.).contains(&step)
        || bottom >= top
        || !(-32768. ..=32768.).contains(&bottom)
        || !(-32768. ..=32768.).contains(&top)
    {
        return Err("Invalid voxel bounds or vertical pitch".into());
    }
    let (_, g, _, _) = simulate(v)?;
    let ny = ((top - bottom) / step).ceil() as usize;
    if ny > (64 * 1024 * 1024) / (g.width * g.height) {
        return Err("Voxel export exceeds 64 Mi cells".into());
    }
    let palette = MATERIALS.join(" ");
    let mut bytes=format!("NRRD0005\ntype: uint8\ndimension: 3\nspace dimension: 3\nsizes: {} {ny} {}\nspace directions: ({},0,0) (0,{step},0) (0,0,{})\nspace origin: ({},{},{})\nencoding: raw\nmaterials:=air {palette}\n\n",g.width,g.height,g.pitch,g.pitch,g.origin[0],bottom+0.5*step,g.origin[1]).into_bytes();
    for z in 0..g.height {
        for y in 0..ny {
            for x in 0..g.width {
                bytes.push(g.voxel(z * g.width + x, bottom + (y as f32 + 0.5) * step));
            }
        }
    }
    Ok(bytes)
}
