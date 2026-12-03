use crate::{
    grid::Grid,
    process::{mountain, replay},
    recipe::{Pass, Recipe},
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
        if !(-1..=512).contains(&self.cycles) || !matches!(self.backend.as_str(), "cpu" | "gpu") {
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
    origin: [f64; 2],
    #[serde(default)]
    voxel_bricks: Vec<crate::voxel::substrate::Brick>,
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
        || !b.floor.is_finite()
        || !b.origin.iter().all(|v| v.is_finite())
        || b.passes.len() > 64
        || b.passes.iter().any(|p| !p.valid())
        || b.passes.iter().map(|p| p.cycles).sum::<usize>() > 512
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
    g.set_world_corner(b.origin.map(|v| v - f64::from(b.pitch) * 0.5));
    g.floor = b.floor;
    for (i, col) in bed.chunks_exact(3).enumerate() {
        g.active[i] = mask[i] != 0;
        g.bed[i] = col[0];
        g.cohesion[i] = col[1].clamp(0., 1.);
        g.rain[i] = col[2].max(0.);
    }
    crate::voxel::substrate::Substrate::install(&mut g, b.voxel_bricks, &Default::default())?;
    let bed_before = g.bed.clone();
    g.ash = ash;
    g.sediment.clone_from(&g.ash);
    g.original = g.heights();
    crate::water::compartments::seed(&mut g);
    g.seal_rim();
    let budgets = replay(
        &mut g,
        &b.passes,
        b.variation as u32,
        b.settings.limit()?,
        &b.settings.backend,
    )?;
    let cut: Vec<_> = (0..n)
        .map(|i| bed_before[i] + g.displacement[i] - g.bed[i])
        .collect();
    let mut result = json!({"surface":floats(&g.heights()),"erosion":floats(&cut),"sediment":floats(&g.sediment),"lava":floats(&g.lava),"ash":floats(&g.ash),"displacement":floats(&g.displacement),"water":floats(&g.water),"sections":floats(&sections(&g)),"last_change":floats(&g.change),"budgets":budgets});
    add_terrain_detail(&mut result, &g);
    add_growth_fields(&mut result, &g);
    Ok(result)
}
fn add_terrain_detail(out: &mut Value, g: &Grid) {
    let detail = crate::voxel::column::survey(g);
    if !detail.is_empty() {
        out["terrain_detail"] = json!(floats(&detail));
    }
    if g.pools.contains_water() {
        let half = f64::from(g.pitch) * 0.5;
        let head: Vec<_> = (0..g.bed.len())
            .map(|i| crate::water::surface_head(g, i, half, half, f64::from(g.top(i))) as f32)
            .collect();
        out["water_head"] = json!(floats(&head));
        out["water_detail"] = json!(floats(&g.pools.survey()));
        out["cave_water_m3"] = json!(g.pools.cave_volume());
    }
}

fn add_growth_fields(survey: &mut Value, g: &Grid) {
    if !g.settlements.centres.is_empty() {
        survey["settlements"] = json!(g.settlements);
    }
    if !g.minerals.seams.is_empty() {
        survey["minerals"] = g.minerals.survey(g);
    }
    if !g.ecology.plants.is_empty() {
        survey["plants"] = Value::Array(
            g.ecology
                .stems()
                .map(|(i, plant)| {
                    let mut record = json!(plant);
                    record["cell"] = json!(i);
                    record["ground_m"] = json!(g.local_surface(i, plant.offset_m));
                    if let Some(rows) = g.joints_for(i, plant) {
                        record["descending_axes"] =
                            json!(rows.iter().filter(|j| j[6] == -3. && j[0] == 0.).count());
                        record["root_depth"] = json!(rows
                            .iter()
                            .filter(|j| j[6] < 0.)
                            .map(|j| -j[2])
                            .fold(0., f32::max));
                        record["root_radius"] = json!(rows
                            .iter()
                            .filter(|j| j[6] < 0.)
                            .map(|j| j[1].hypot(j[3]))
                            .fold(0., f32::max));
                        record["joints"] = json!(floats(rows.as_flattened()));
                    }
                    record
                })
                .collect(),
        );
    }
    for (name, field) in [
        ("roots", &g.roots),
        ("mycelium", &g.mycelium),
        ("herbs", &g.ecology.herbs),
        ("flowers", &g.ecology.flowers),
        ("beach_sand", &g.ecology.sand),
        ("snow", &g.snow),
        ("water_table", &g.water_table),
    ] {
        if field.iter().any(|&v| v > 0.) {
            survey[name] = json!(floats(field));
        }
    }
    if !g.props.is_empty() {
        survey["props"] = json!(g.props);
    }
    let mut strata_sections: Vec<f32> = Vec::new();
    for (i, layers) in g.strata.iter().enumerate() {
        if layers.len() > 1 {
            let mut y = g.bed[i];
            for &(mat, thick) in layers {
                if thick > 0.01 {
                    strata_sections.extend_from_slice(&[i as f32, y, y + thick, f32::from(mat)]);
                    y += thick;
                }
            }
        }
    }
    if !strata_sections.is_empty() {
        survey["strata_sections"] = json!(floats(&strata_sections));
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
        for [a, b] in crate::voxel::column::centre_voids(g, i) {
            sections.extend([i as f32, top, a, b, -1.]);
        }
    }
    sections
}
/// Normalize the public command envelope before selecting the replay engine.
/// Legacy recipes continue to use their selected compute backend.
fn route_document(request: &mut Value) -> Result<bool, String> {
    if request.get("format").is_some() {
        *request = json!({"project": request.take()});
    } else if request["recipe"].get("format").and_then(Value::as_str)
        == Some("iter-worldgen-project")
    {
        if request.get("project").is_some() {
            return Err("Supply either project or recipe".into());
        }
        let document = request.as_object_mut().unwrap().remove("recipe").unwrap();
        request["project"] = document;
    } else if request.get("substrate").is_some()
        || request.get("events").is_some()
        || request.get("strokes").is_some()
        || request.get("voxel_bricks").is_some()
        || request.get("masks").is_some()
    {
        return Err("Wrap the full authoring document in the project field".into());
    }
    if request.get("project").is_some() {
        if request.get("recipe").is_some()
            || request.get("focus").is_some_and(|v| v.as_i64() != Some(-1))
        {
            return Err("Project replay requires a single project and whole-terrain focus".into());
        }
        return Ok(true);
    }
    Ok(false)
}

pub fn sample(mut v: Value) -> Result<Value, String> {
    if route_document(&mut v)? {
        return crate::project::sample(v);
    }
    let (r, g, budgets, removed) = simulate(v)?;
    Ok(survey(&r, &g, &budgets, removed))
}

pub(crate) fn survey(r: &Recipe, g: &Grid, budgets: &[Value], removed: f64) -> Value {
    let elevation = g.heights();
    let cover: Vec<_> = elevation
        .iter()
        .enumerate()
        .flat_map(|(i, &top)| {
            let dry = g.sea_level.is_none_or(|sl| top > sl);
            [u8::from(dry), g.surface_material(i), 0, 0]
        })
        .collect();
    let mut out = json!({"engine_version":env!("CARGO_PKG_VERSION"),"model":r.model,"recipe":r,"width":g.width,"height":g.height,"pitch":g.pitch,
        "origin":g.world_origin(true),"regions":[],"places":[],"cover":B64.encode(cover),
        "sections":floats(&sections(g)),"elevation":floats(&elevation),"sculpt":floats(&g.change),"rain":floats(&g.rain),"ash":floats(&g.initial_ash),"mobile_ash":floats(&g.ash),"water":floats(&g.water),
        "ash_emitted":g.ash_emitted,"ash_exported":g.ash_exported,"budgets":budgets});
    add_terrain_detail(&mut out, g);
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
pub fn volume(mut v: Value) -> Result<Vec<u8>, String> {
    let project = route_document(&mut v)?;
    if let Some(raw) = v.get("window") {
        if ["bottom", "top", "vertical_pitch"]
            .iter()
            .any(|k| v.get(k).is_some())
        {
            return Err("Choose a voxel window or full terrain bounds".into());
        }
        let window: crate::voxel::Window =
            serde_json::from_value(raw.clone()).map_err(|e| e.to_string())?;
        window.count()?;
        let g = if project {
            crate::project::volume_grid(v)?
        } else {
            simulate(v)?.1
        };
        return crate::voxel::nrrd(&g, window.origin, window.size, [window.pitch; 3], true);
    }
    let get = |key: &str, fallback: f32| -> Result<f32, String> {
        match v.get(key) {
            None => Ok(fallback),
            Some(val) => val
                .as_f64()
                .filter(|x| x.is_finite())
                .map(|x| x as f32)
                .ok_or_else(|| format!("Invalid voxel {key}")),
        }
    };
    let bottom = get("bottom", -128.)?;
    let top = get("top", 256.)?;
    let step = get("vertical_pitch", 4.)?;
    if !(0.125..=256.).contains(&step)
        || bottom >= top
        || !(-32768. ..=32768.).contains(&bottom)
        || !(-32768. ..=32768.).contains(&top)
    {
        return Err("Invalid voxel bounds or vertical pitch".into());
    }
    let g = if project {
        crate::project::volume_grid(v)?
    } else {
        simulate(v)?.1
    };
    let ny = ((top - bottom) / step).ceil() as usize;
    if ny > (64 * 1024 * 1024) / (g.width * g.height) {
        return Err("Voxel export exceeds 64 Mi cells".into());
    }
    let [ox, oz] = g.world_origin(false);
    crate::voxel::nrrd(
        &g,
        [ox, f64::from(bottom + 0.5 * step), oz],
        [g.width, ny, g.height],
        [f64::from(g.pitch), f64::from(step), f64::from(g.pitch)],
        false,
    )
}
