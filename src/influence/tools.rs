//! Physical Markovian landscape, climate, disturbance, civic, and dressing influences.
use super::spatial_weight;
use crate::{
    ecology::Species,
    grid::{Grid, Prop},
    recipe::{hash, HARDNESS},
};
use glam::DVec2;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PropSelector {
    Auto,
    Boulder,
    Deadwood,
    Reed,
    Outcrop,
}

impl PropSelector {
    pub fn parse(raw: Option<&str>) -> Result<Self, String> {
        match raw.unwrap_or("auto") {
            "auto" => Ok(Self::Auto),
            "boulder" => Ok(Self::Boulder),
            "deadwood" => Ok(Self::Deadwood),
            "reed" => Ok(Self::Reed),
            "outcrop" => Ok(Self::Outcrop),
            other => Err(format!("Unsupported prop_kind '{other}'")),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Boulder => "boulder",
            Self::Deadwood => "deadwood",
            Self::Reed => "reed",
            Self::Outcrop => "outcrop",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ToolParams {
    pub x: f64,
    pub z: f64,
    pub radius: f32,
    pub strength: f32,
    pub bearing: f32,
    pub height_m: f32,
    pub depth: f32,
    pub evaporation: f32,
    pub snowline_m: f32,
    pub prop_kind: PropSelector,
    pub seed: u32,
}

fn cell_world(g: &Grid, i: usize) -> DVec2 {
    let [ox, oz] = g.world_origin(false);
    let (px, pz) = g.pos(i);
    DVec2::new(
        ox + f64::from(px - g.origin[0]),
        oz + f64::from(pz - g.origin[1]),
    )
}

pub(crate) fn cell_slope_deg(g: &Grid, i: usize) -> f32 {
    let w = g.width;
    let h = g.height;
    let x = i % w;
    let z = i / w;
    let c = g.top(i);
    let (hl, sl) = if x > 0 { (g.top(i - 1), 1.) } else { (c, 0.) };
    let (hr, sr) = if x + 1 < w { (g.top(i + 1), 1.) } else { (c, 0.) };
    let (hu, su) = if z > 0 { (g.top(i - w), 1.) } else { (c, 0.) };
    let (hd, sd) = if z + 1 < h { (g.top(i + w), 1.) } else { (c, 0.) };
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
    dx.hypot(dz).atan().to_degrees()
}

/// Relative direct-beam insolation `[0..1]` for terrain slopes under a SW sun.
pub(crate) fn cell_insolation(g: &Grid, i: usize) -> f32 {
    let w = g.width;
    let h = g.height;
    let x = i % w;
    let z = i / w;
    let c = g.top(i);
    let (hl, sl) = if x > 0 { (g.top(i - 1), 1.) } else { (c, 0.) };
    let (hr, sr) = if x + 1 < w { (g.top(i + 1), 1.) } else { (c, 0.) };
    let (hu, su) = if z > 0 { (g.top(i - w), 1.) } else { (c, 0.) };
    let (hd, sd) = if z + 1 < h { (g.top(i + w), 1.) } else { (c, 0.) };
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
    let len = dx.hypot(1.).hypot(dz).max(1e-5);
    // Normal (-dx, 1, -dz)/len dotted with normalized SW afternoon sun (-0.35, 0.72, 0.597).
    let dot = (-dx * -0.35 + 1.0 * 0.72 - dz * 0.597) / len;
    dot.clamp(0., 1.)
}

fn lowest_neighbor(g: &Grid, i: usize) -> Option<(usize, f32)> {
    let top_i = g.top(i);
    let mut best = None;
    let mut best_drop = 0.0_f32;
    for (dx, dz) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
        if let Some(nb) = g.offset(i, dx, dz) {
            let drop = top_i - g.top(nb);
            if drop > best_drop {
                best_drop = drop;
                best = Some((nb, drop));
            }
        }
    }
    best
}

fn add_prop_unique(g: &mut Grid, prop: Prop, limit: usize) {
    if g.props.len() >= limit || g.props.iter().any(|p| p.id == prop.id) {
        return;
    }
    g.props.push(prop);
}

/// Persistent spring / river inflow with channel incision, alluvial delta fans, water table recharge, and open outlets.
pub(crate) fn apply_spring(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let n = g.bed.len();
    let area = f64::from(g.pitch).powi(2);
    let mut supplied = 0_f64;

    g.pools.active = true;
    for i in 0..n {
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i <= 0. {
            continue;
        }
        let inflow = 0.18 * p.strength * w_i;
        g.water[i] += inflow;
        g.water_table[i] = (g.water_table[i] + 0.18 * w_i).min(1.0);
        supplied += f64::from(inflow) * area;
    }

    // Propagate river water cleanly across surface columns and open rim/sea outlets.
    crate::water::flood_project(g, &[], 1);

    let mut cut_budget = 0_f64;
    let mut deltas: Vec<(usize, f32)> = Vec::new();
    for i in 0..n {
        if !g.inside_rim(i) {
            // Open boundary outlet drains river runoff leaving the chart.
            g.water[i] = 0.;
            continue;
        }
        if p.evaporation > 0. && g.water[i] > 0. {
            g.water[i] *= (1. - 0.15 * p.evaporation).max(0.);
        }
        if g.water[i] > 0.02 {
            g.water_table[i] = (g.water_table[i] + 0.08 * g.water[i].min(1.)).min(1.0);
            for (dx, dz) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
                if let Some(nb) = g.offset(i, dx, dz) {
                    g.water_table[nb] = (g.water_table[nb] + 0.03 * g.water[i].min(1.)).min(1.0);
                }
            }
            if let Some((nb, drop)) = lowest_neighbor(g, i) {
                let grade = drop / g.pitch;
                let armor = crate::settlement::cell_armor(g, i);
                if grade > 0.06 && armor < 0.8 && g.active[i] {
                    let scour = (0.045 * p.strength * g.water[i].min(1.5) * grade * (1. - armor))
                        .min(0.25);
                    let (sed, _, _, _) = g.strip_top(i, scour, false);
                    let rock = if sed < scour {
                        g.detach_bed(i, (scour - sed) * 0.35)
                    } else {
                        0.
                    };
                    let moved = sed + rock;
                    if moved > 0. {
                        g.change[i] -= moved;
                        cut_budget += f64::from(moved) * area;
                        let target = lowest_neighbor(g, nb).map_or(nb, |(k, _)| k);
                        deltas.push((target, moved * 0.72));
                    }
                }
            }
        }
        if g.is_below_sea(f64::from(g.top(i))) {
            g.water[i] *= 0.25;
        }
    }
    for (target, amount) in deltas {
        if g.active[target] {
            g.deposit_layer(target, 2, amount);
            g.change[target] += amount;
        }
    }
    supplied + cut_budget
}

/// Evaporation, water-table relaxation, and open-boundary drainage.
pub(crate) fn apply_drain(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let area = f64::from(g.pitch).powi(2);
    let mut drained = 0_f64;
    let rate = (p.evaporation.max(0.02) * p.strength).clamp(0.01, 0.95);
    for i in 0..g.bed.len() {
        let local_w = if p.radius <= 0. {
            mask.map_or(1., |m| f32::from(m[i]) / 255.)
        } else {
            spatial_weight(g, i, cx, cz, p.radius, mask)
        };
        if !g.inside_rim(i) || g.is_below_sea(f64::from(g.top(i))) {
            drained += f64::from(g.water[i]) * area;
            g.water[i] = 0.;
            continue;
        }
        if local_w > 0. && g.water[i] > 0. {
            let loss = g.water[i] * (rate * local_w).clamp(0., 0.95);
            g.water[i] = (g.water[i] - loss).max(0.);
            drained += f64::from(loss) * area;
        }
        if local_w > 0. && g.water_table[i] > 0. {
            g.water_table[i] *= (1. - 0.1 * rate * local_w).max(0.);
        }
    }
    drained
}

/// Build an embankment dam perpendicular to `bearing`, impounding valley drainage and armoring the crest.
pub(crate) fn apply_dam(g: &mut Grid, id: &str, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let rad = p.bearing.to_radians();
    let along = DVec2::new(f64::from(rad.sin()), f64::from(-rad.cos()));
    let crest_axis = along.perp();
    let half_span = f64::from(p.radius.max(g.pitch * 2.));
    let half_thick = f64::from(g.pitch).max(5.0);
    let area = f64::from(g.pitch).powi(2);

    // Pick valley floor + height_m as uniform crest target.
    let mut base_min = f32::INFINITY;
    for i in 0..g.bed.len() {
        let (x, z) = g.pos(i);
        let d = DVec2::new(f64::from(x - cx), f64::from(z - cz));
        if d.dot(crest_axis).abs() <= half_span && d.dot(along).abs() <= half_thick {
            base_min = base_min.min(g.top(i));
        }
    }
    if !base_min.is_finite() {
        return 0.;
    }
    let target_crest = base_min + p.height_m.max(2.);
    let mut added = 0_f64;
    let mut placed_anchor: Option<DVec2> = None;

    for i in 0..g.bed.len() {
        if !g.active[i] {
            continue;
        }
        let w_m = mask.map_or(1., |m| f32::from(m[i]) / 255.);
        if w_m <= 0. {
            continue;
        }
        let (x, z) = g.pos(i);
        let d = DVec2::new(f64::from(x - cx), f64::from(z - cz));
        let across = d.dot(crest_axis).abs();
        let depth_axis = d.dot(along).abs();
        if across <= half_span && depth_axis <= half_thick {
            let need = (target_crest - g.top(i)).max(0.);
            let build = (0.45 * p.strength * w_m).min(need);
            if build > 0.01 {
                g.deposit_layer(i, 7, build);
                g.cohesion[i] = g.cohesion[i].max(0.88);
                g.change[i] += build;
                added += f64::from(build) * area;
            }
            if across < g.pitch as f64 && placed_anchor.is_none() {
                placed_anchor = Some(cell_world(g, i));
            }
        }
    }
    if let Some(pt) = placed_anchor {
        crate::settlement::add_wall_segment(
            g,
            &format!("dam/{id}"),
            &format!("dam/{id}/crest"),
            [pt.x, f64::from(base_min), pt.y],
            [half_thick * 1.4, half_span * 1.6, f64::from(target_crest - base_min)],
            f64::from(p.bearing) + 90.,
        );
    }
    added
}

/// Differential stratigraphic cliff undercutting beneath resistant caprock, shedding boulder talus.
pub(crate) fn apply_weather(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let n = g.bed.len();
    let area = f64::from(g.pitch).powi(2);
    let mut moved = 0_f64;
    let mut deposits: Vec<(usize, f32, bool)> = Vec::new();
    g.change.fill(0.);

    for i in 0..n {
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i <= 0. {
            continue;
        }
        let slope = cell_slope_deg(g, i);
        if slope < 15. {
            continue;
        }
        let Some((nb, drop)) = lowest_neighbor(g, i) else {
            continue;
        };
        if drop <= 0.25 {
            continue;
        }
        // Inspect strata stack: weak sub-caprock beds amplify cliff undercutting.
        let strata_weakness = if g.strata[i].len() >= 2 {
            let cap_mat = g.strata[i].last().map_or(7, |&(m, _)| m);
            let sub_mat = g.strata[i][g.strata[i].len() - 2].0;
            let cap_h = HARDNESS.get(usize::from(cap_mat.saturating_sub(1))).copied().unwrap_or(0.5);
            let sub_h = HARDNESS.get(usize::from(sub_mat.saturating_sub(1))).copied().unwrap_or(0.5);
            if cap_h > sub_h + 0.15 {
                1.75
            } else {
                1.0
            }
        } else {
            1.0 - 0.5 * g.cohesion[i]
        };
        let erode = (0.09 * p.strength * g.weathering[i] * strata_weakness * (slope / 45.).min(1.6) * w_i)
            .min(drop * 0.45);
        if erode <= 0.005 {
            continue;
        }
        let (sed, _, _, lava) = g.strip_top(i, erode, true);
        let rock = if sed + lava < erode {
            g.detach_bed(i, (erode - sed - lava) * 0.6)
        } else {
            0.
        };
        let total = sed + lava + rock;
        if total > 0. {
            g.change[i] -= total;
            g.weathering[i] = (g.weathering[i] + 0.05 * w_i).min(3.5);
            moved += f64::from(total) * area;
            deposits.push((nb, total, strata_weakness > 1.3 && total > 0.05));
        }
    }
    for (nb, amount, spawn_boulder) in deposits {
        if g.active[nb] {
            g.deposit_layer(nb, 5, amount);
            g.change[nb] += amount;
            if spawn_boulder && hash(nb as i32, 17, p.seed).is_multiple_of(5) {
                let pt = cell_world(g, nb);
                add_prop_unique(
                    g,
                    Prop {
                        id: format!("boulder/weather/{nb}"),
                        kind: "boulder".into(),
                        x: pt.x,
                        y: f64::from(g.top(nb)),
                        z: pt.y,
                        radius_m: (0.8 + 1.2 * amount).clamp(0.7, 2.8),
                        height_m: (0.6 + 0.9 * amount).clamp(0.5, 2.2),
                        bearing: (hash(nb as i32, 3, p.seed) % 360) as f32,
                        seed: hash(nb as i32, 9, p.seed),
                    },
                    512,
                );
            }
        }
    }
    moved
}

/// Snowpack accumulation, insolation-biased melting, slope avalanching, and meltwater recharge.
pub(crate) fn apply_snow(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let n = g.bed.len();
    let area = f64::from(g.pitch).powi(2);
    let mut delta_vol = 0_f64;

    for i in 0..n {
        let w_i = if p.radius <= 0. {
            mask.map_or(1., |m| f32::from(m[i]) / 255.)
        } else {
            spatial_weight(g, i, cx, cz, p.radius, mask)
        };
        if w_i <= 0. || g.is_below_sea(f64::from(g.top(i))) {
            if g.is_below_sea(f64::from(g.top(i))) {
                g.snow[i] = 0.;
            }
            continue;
        }
        let ins = cell_insolation(g, i);
        let local_line = p.snowline_m + 18. * (ins - 0.5);
        let elev = g.top(i);
        let prev = g.snow[i];
        if elev >= local_line {
            let supply = (0.14 * p.strength * (0.4 + 0.6 * g.rain[i].min(1.5)) * (1.2 - 0.45 * ins) * w_i)
                .clamp(0., 1.2);
            g.snow[i] = (prev + supply).min(30.0);
        } else if prev > 0. {
            let melt = ((local_line - elev) / 25.).clamp(0.05, 1.0) * (0.25 + 0.55 * ins) * prev;
            let actual = melt.min(prev);
            g.snow[i] = prev - actual;
            g.water[i] += actual * 0.25;
            g.water_table[i] = (g.water_table[i] + actual * 0.35).min(1.0);
            g.pools.active = true;
        }
        delta_vol += f64::from((g.snow[i] - prev).abs()) * area;
    }

    // Avalanche sliding on steep snow-loaded walls (> 42 degrees).
    let mut slides: Vec<(usize, f32)> = Vec::new();
    for i in 0..n {
        if g.snow[i] > 0.2 && cell_slope_deg(g, i) > 42. {
            if let Some((nb, _)) = lowest_neighbor(g, i) {
                let slip = g.snow[i] * 0.35;
                g.snow[i] -= slip;
                slides.push((nb, slip));
            }
        }
    }
    for (nb, slip) in slides {
        g.snow[nb] += slip;
    }
    delta_vol
}

/// Glacial ice flow: U-valley carving on high snowpacks and terminal gravel moraine deposition.
pub(crate) fn apply_glacier(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let n = g.bed.len();
    let area = f64::from(g.pitch).powi(2);
    let mut moved = 0_f64;
    let mut moraines: Vec<(usize, f32)> = Vec::new();
    let mut ice_flow: Vec<(usize, f32)> = Vec::new();
    g.change.fill(0.);

    for i in 0..n {
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i > 0. && g.top(i) >= p.snowline_m {
            g.snow[i] = (g.snow[i] + 0.25 * p.strength * w_i).min(40.0);
        }
        let ice = g.snow[i];
        if ice <= 0.1 || !g.active[i] {
            continue;
        }
        let effective_w = if p.radius <= 0. { 1. } else { w_i.max(0.25) };
        let Some((nb, _)) = lowest_neighbor(g, i) else {
            continue;
        };
        let carve = (0.04 * p.strength * ice.min(6.) * effective_w).min(0.45);
        if carve > 0.005 {
            let (sed, _, _, _) = g.strip_top(i, carve, false);
            let rock = if sed < carve {
                g.detach_bed(i, (carve - sed) * 0.85)
            } else {
                0.
            };
            let cut = sed + rock;
            if cut > 0. {
                g.change[i] -= cut;
                moved += f64::from(cut) * area;
                moraines.push((nb, cut * 0.85));
            }
            if g.ecology.plants.contains_key(&i) && ice > 0.35 {
                g.ecology.uproot(i, |_| true);
                g.ecology.clear_cover(i);
            }
        }
        let creep = ice * 0.22;
        g.snow[i] -= creep;
        ice_flow.push((nb, creep));
    }
    for (nb, creep) in ice_flow {
        if g.top(nb) < p.snowline_m - 12. {
            g.water[nb] += creep * 0.25;
            g.water_table[nb] = (g.water_table[nb] + creep * 0.3).min(1.0);
            g.pools.active = true;
        } else {
            g.snow[nb] += creep;
        }
    }
    for (nb, till) in moraines {
        if g.active[nb] && g.top(nb) <= p.snowline_m + 15. {
            g.deposit_layer(nb, 5, till);
            g.change[nb] += till;
        }
    }
    moved
}

/// Wind-driven fuel wildfire stopped by water, snow, or wet/bare ground, leaving ash strata for succession.
pub(crate) fn apply_wildfire(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let rad = p.bearing.to_radians();
    let (wx, wz) = (rad.sin(), -rad.cos());
    let n = g.bed.len();
    let area = f64::from(g.pitch).powi(2);

    let fuel_at = |grid: &Grid, idx: usize| -> f32 {
        if !grid.active[idx]
            || grid.is_below_sea(f64::from(grid.top(idx)))
            || grid.water[idx] > 0.15
            || grid.snow[idx] > 0.08
        {
            return 0.;
        }
        let h = grid.ecology.herbs.get(idx).copied().unwrap_or(0.);
        let f = grid.ecology.flowers.get(idx).copied().unwrap_or(0.);
        let t = if grid.ecology.plants.contains_key(&idx) { 0.85 } else { 0. };
        h + f + t
    };

    let mut frontier = Vec::new();
    for i in 0..n {
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i > 0. && fuel_at(g, i) > 0.04 {
            frontier.push(i);
        }
    }
    let mut visited = BTreeSet::new();
    let max_hops = (p.strength.ceil() as usize).clamp(1, 5);
    let mut queue: Vec<(usize, usize)> = frontier.into_iter().map(|i| (i, 0)).collect();
    let mut burned = 0_f64;

    while let Some((i, hop)) = queue.pop() {
        if !visited.insert(i) {
            continue;
        }
        let fuel = fuel_at(g, i);
        if fuel <= 0.02 {
            continue;
        }
        let w_m = mask.map_or(1., |m| f32::from(m[i]) / 255.);
        if w_m <= 0. {
            continue;
        }
        // Consume herbs, flowers, and non-waterproof vegetation; leave an ash stratum.
        if !g.ecology.herbs.is_empty() {
            g.ecology.herbs[i] *= 0.05;
        }
        if !g.ecology.flowers.is_empty() {
            g.ecology.flowers[i] = 0.;
        }
        g.ecology.uproot(i, |plant| plant.species == Species::Tree && plant.crown.is_none());
        let ash = (0.04 + 0.06 * fuel).min(0.25);
        g.deposit_layer(i, 11, ash);
        burned += area * f64::from(fuel.min(1.));

        if hop < max_hops {
            for (dx, dz) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
                if let Some(nb) = g.offset(i, dx, dz) {
                    if visited.contains(&nb) {
                        continue;
                    }
                    let align = dx as f32 * wx + dz as f32 * wz;
                    if (align >= -0.25 || hop == 0) && fuel_at(g, nb) > 0.04 {
                        queue.push((nb, hop + 1));
                    }
                }
            }
        }
    }
    burned
}

/// Directional coastal storm surge: wave scour on exposed coasts, inland sand overwash, and shore damage.
pub(crate) fn apply_storm_surge(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let rad = p.bearing.to_radians();
    let (wx, wz) = (rad.sin(), -rad.cos());
    let sea = g.sea_level.unwrap_or(0.);
    let reach_y = sea + 5.5 * p.strength.sqrt();
    let area = f64::from(g.pitch).powi(2);
    let mut moved = 0_f64;
    let mut overwash: Vec<(usize, f32)> = Vec::new();
    g.change.fill(0.);
    g.pools.active = true;

    for i in 0..g.bed.len() {
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i <= 0. {
            continue;
        }
        let top = g.top(i);
        if top < sea - 3. || top > reach_y {
            continue;
        }
        let armor = crate::settlement::cell_armor(g, i);
        let energy = (1. - ((top - sea).max(0.) / (reach_y - sea).max(0.5))) * (1. - armor) * w_i;
        if energy <= 0.02 {
            continue;
        }
        g.water[i] = (g.water[i] + 0.18 * energy).min(3.0);
        let scour = 0.11 * p.strength * energy * (1. - 0.65 * g.cohesion[i]);
        let (sed, _, _, _) = g.strip_top(i, scour, false);
        let rock = if sed < scour {
            g.detach_bed(i, (scour - sed) * 0.25)
        } else {
            0.
        };
        let total = sed + rock;
        if total > 0. {
            g.change[i] -= total;
            moved += f64::from(total) * area;
            let step_x = wx.round() as isize;
            let step_z = wz.round() as isize;
            if let Some(inland) = g.offset(i, step_x, step_z) {
                overwash.push((inland, total * 0.8));
            }
        }
    }
    for (nb, sand) in overwash {
        if g.active[nb] {
            g.deposit_layer(nb, 2, sand);
            g.change[nb] += sand;
        }
    }
    for s in &mut g.settlements.structures {
        if s.base_m <= f64::from(reach_y) && !matches!(s.kind, "wall" | "pier") {
            let hit = (0.12 * f64::from(p.strength)).min(0.45);
            s.damage = (s.damage + hit).min(1.);
        }
    }
    moved
}

/// Seismic rock fatigue: attenuates from epicenter, raises weathering, sheds steep slopes, weakens thin roofs.
pub(crate) fn apply_seismic_fatigue(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let n = g.bed.len();
    let area = f64::from(g.pitch).powi(2);
    let mut shaken = 0_f64;
    let mut slumped: Vec<(usize, f32)> = Vec::new();
    g.change.fill(0.);

    for i in 0..n {
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i <= 0. {
            continue;
        }
        let (x, z) = g.pos(i);
        let dist = (x - cx).hypot(z - cz);
        let atten = 1. / (1. + (dist / p.radius.max(10.)).powi(2));
        let dose = 0.28 * p.strength * atten * (1.15 - 0.6 * g.cohesion[i]) * w_i;
        g.weathering[i] = (g.weathering[i] + dose).min(4.0);
        if cell_slope_deg(g, i) > 22. {
            if let Some((nb, drop)) = lowest_neighbor(g, i) {
                let fail = (0.08 * dose).min(drop * 0.35);
                if fail > 0.005 {
                    let (sed, _, _, _) = g.strip_top(i, fail, false);
                    let rock = g.detach_bed(i, (fail - sed).max(0.) * 0.5);
                    let total = sed + rock;
                    if total > 0. {
                        g.change[i] -= total;
                        shaken += f64::from(total) * area;
                        slumped.push((nb, total));
                    }
                }
            }
        }
    }
    for (nb, amt) in slumped {
        if g.active[nb] {
            g.deposit_layer(nb, 5, amt);
            g.change[nb] += amt;
        }
    }
    shaken
}

/// Stepped open-pit quarry cutting strata benches inside `radius` and dumping gravel spoil downslope.
pub(crate) fn apply_quarry(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let n = g.bed.len();
    let area = f64::from(g.pitch).powi(2);
    let rad = p.bearing.to_radians();
    let (wx, wz) = (rad.sin(), -rad.cos());
    let mut extracted = 0_f64;
    let mut spoil_cells = Vec::new();
    g.change.fill(0.);

    for i in 0..n {
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i <= 0. || g.is_below_sea(f64::from(g.top(i))) {
            continue;
        }
        if crate::settlement::cell_armor(g, i) >= 0.85 {
            continue;
        }
        let (x, z) = g.pos(i);
        let dist = (x - cx).hypot(z - cz);
        let norm = (dist / p.radius.max(12.)).clamp(0., 1.);
        // Terraced step benches every ~35% radius.
        let bench_steps = ((1. - norm) * 3.0).ceil().clamp(1., 3.) / 3.0;
        let cut = (0.35 * p.strength * bench_steps * (p.depth / 6.).clamp(0.2, 4.) * w_i).min(1.5);
        if cut <= 0.005 {
            continue;
        }
        let (sed, _, _, lava) = g.strip_top(i, cut, true);
        let rock = if sed + lava < cut {
            g.detach_bed(i, cut - sed - lava)
        } else {
            0.
        };
        let total = sed + lava + rock;
        if total > 0. {
            g.change[i] -= total;
            g.ecology.uproot(i, |_| true);
            g.ecology.clear_cover(i);
            extracted += f64::from(total) * area;
            // Dump partial spoil slightly beyond quarry edge along bearing.
            let sx = ((cx + wx * p.radius * 1.12 - g.origin[0]) / g.pitch).round() as isize;
            let sz = ((cz + wz * p.radius * 1.12 - g.origin[1]) / g.pitch).round() as isize;
            if sx > 0 && sz > 0 && (sx as usize) < g.width - 1 && (sz as usize) < g.height - 1 {
                spoil_cells.push((sz as usize * g.width + sx as usize, total * 0.25));
            }
        }
    }
    for (dst, amt) in spoil_cells {
        if g.active[dst] {
            g.deposit_layer(dst, 5, amt);
            g.change[dst] += amt;
        }
    }
    extracted
}

/// Construct dry masonry perimeter walls that render in 3D/DCC and confer `cell_armor`.
pub(crate) fn apply_wall(g: &mut Grid, id: &str, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let r = p.radius.max(16.);
    let seg_len = 14.0_f64;
    let count = ((std::f32::consts::TAU * r) as f64 / seg_len)
        .round()
        .clamp(6., 40.) as usize;
    let before = g.settlements.structures.len();

    for k in 0..count {
        let theta = k as f64 * std::f64::consts::TAU / count as f64;
        let lx = cx + r * theta.cos() as f32;
        let lz = cz + r * theta.sin() as f32;
        let col = ((lx - g.origin[0]) / g.pitch).round() as isize;
        let row = ((lz - g.origin[1]) / g.pitch).round() as isize;
        if col <= 0 || row <= 0 || col >= (g.width - 1) as isize || row >= (g.height - 1) as isize {
            continue;
        }
        let cell = row as usize * g.width + col as usize;
        if !g.active[cell]
            || mask.is_some_and(|m| m[cell] < 32)
            || !g.sea_dry(f64::from(g.top(cell)))
            || g.water[cell] > 0.2
        {
            continue;
        }
        let pt = cell_world(g, cell);
        let bearing_deg = (theta.to_degrees() + 90.).rem_euclid(360.);
        crate::settlement::add_wall_segment(
            g,
            &format!("wall/{id}"),
            &format!("wall/{id}/seg-{k}"),
            [pt.x, f64::from(g.top(cell)), pt.y],
            [2.2, seg_len + 1.5, f64::from(p.height_m.clamp(1.5, 18.))],
            bearing_deg,
        );
    }
    (g.settlements.structures.len() - before) as f64
}

/// Physical rule-based scatter (`boulder`, `deadwood`, `reed`, `outcrop`) exported in surveys and `props.glb`.
pub(crate) fn apply_scatter(g: &mut Grid, p: &ToolParams, mask: Option<&[u8]>) -> f64 {
    let [cx, cz] = g.local_point(p.x, p.z);
    let before = g.props.len();
    let stride = if g.bed.len() > 20_000 { 2 } else { 1 };
    let target_new = (24. * p.strength).round() as usize;
    let mut added = 0usize;

    for i in (0..g.bed.len()).step_by(stride) {
        if added >= target_new || g.props.len() >= 512 {
            break;
        }
        let w_i = spatial_weight(g, i, cx, cz, p.radius, mask);
        if w_i < 0.15 {
            continue;
        }
        if crate::settlement::cell_armor(g, i) >= 0.7 {
            continue;
        }
        let ground = g.top(i);
        if g.is_below_sea(f64::from(ground)) || g.water[i] > 0.8 {
            continue;
        }
        let slope = cell_slope_deg(g, i);
        let h = hash(i as i32, p.bearing.round() as i32, p.seed);
        let unit = (h % 1000) as f32 / 1000.;
        if unit > (0.28 * p.strength * w_i).min(0.85) {
            continue;
        }
        let chosen = match p.prop_kind {
            PropSelector::Auto => {
                if g.water_table[i] > 0.35
                    || g.water[i] > 0.02
                    || g.sea_level.is_some_and(|sl| (ground - sl).abs() < 1.0)
                {
                    PropSelector::Reed
                } else if g.ash[i] > 0.02 || g.ecology.plants.contains_key(&i) {
                    PropSelector::Deadwood
                } else if slope > 26. && g.sediment[i] < 0.25 {
                    PropSelector::Outcrop
                } else if slope > 14. || g.sediment[i] > 0.25 {
                    PropSelector::Boulder
                } else {
                    continue;
                }
            }
            specific => {
                let ok = match specific {
                    PropSelector::Boulder => slope > 10. || g.sediment[i] > 0.15,
                    PropSelector::Deadwood => g.ash[i] > 0.01 || !g.ecology.plants.is_empty(),
                    PropSelector::Reed => {
                        g.water_table[i] > 0.25
                            || g.water[i] > 0.01
                            || g.sea_level.is_some_and(|sl| (ground - sl).abs() < 1.5)
                    }
                    PropSelector::Outcrop => slope > 18. && g.cohesion[i] > 0.45,
                    PropSelector::Auto => false,
                };
                if !ok {
                    continue;
                }
                specific
            }
        };
        let pt = cell_world(g, i);
        let scale = 0.7 + 0.8 * (((h >> 10) % 1000) as f32 / 1000.);
        let (r_m, h_m) = match chosen {
            PropSelector::Boulder => (1.1 * scale, 0.85 * scale),
            PropSelector::Deadwood => (2.4 * scale, 0.45 * scale),
            PropSelector::Reed => (1.3 * scale, 1.45 * scale),
            PropSelector::Outcrop => (2.2 * scale, 1.5 * scale),
            PropSelector::Auto => unreachable!(),
        };
        let prop_id = format!("{}/{i}", chosen.as_str());
        let prev_len = g.props.len();
        add_prop_unique(
            g,
            Prop {
                id: prop_id,
                kind: chosen.as_str().into(),
                x: pt.x,
                y: f64::from(ground),
                z: pt.y,
                radius_m: r_m,
                height_m: h_m,
                bearing: ((h >> 20) % 360) as f32,
                seed: h,
            },
            512,
        );
        if g.props.len() > prev_len {
            added += 1;
        }
    }
    (g.props.len() - before) as f64
}
