//! A mooring needs a contiguous approach wide and deep enough for its hull.
//! Working frontage expands once the hinterland can support another berth.
use super::{build, direction, footprint, shore, site, Domain, Grid, Settlements, Structure};
use glam::DVec2;
use serde::Serialize;

#[derive(Clone, Serialize)]
pub struct BerthAccess {
    pub pier_id: String,
    pub vessel_id: String,
    pub draft_m: f64,
    pub depth_m: f64,
    pub navigable: bool,
    pub approach: Vec<[f64; 2]>,
}

pub(super) fn draft(kind: &str) -> f64 {
    if kind == "cargo_boat" {
        1.15
    } else {
        0.65
    }
}

fn sounding(g: &Grid, path: &[[f64; 2]], beam: f64) -> f64 {
    let mut least = f64::INFINITY;
    for pair in path.windows(2) {
        let a = DVec2::from_array(pair[0]);
        let delta = DVec2::from_array(pair[1]) - a;
        let side = delta.normalize_or_zero().perp() * beam * 0.55;
        let steps = (delta.length() / (0.25 * f64::from(g.pitch)).clamp(0.75, 3.))
            .ceil()
            .max(1.) as usize;
        for i in 0..=steps {
            let p = a + delta * (i as f64 / steps as f64);
            for point in [p - side, p, p + side] {
                let Some(s) = site(g, point) else {
                    return 0.;
                };
                least = least.min(s.head - s.ground);
            }
        }
    }
    if least.is_finite() {
        least.max(0.)
    } else {
        0.
    }
}

fn approach(g: &Grid, vessel: &Structure) -> Option<(Vec<[f64; 2]>, f64)> {
    let axis = direction(vessel.bearing);
    let p = vessel.position();
    let start = p - axis * (vessel.length_m * 0.5);
    let bow = p + axis * (vessel.length_m * 0.65);
    let required = draft(vessel.kind) + 0.15;
    for turn in [0., 30., -30., 60., -60., 90., -90.] {
        let end = bow + direction(vessel.bearing + turn) * vessel.length_m * 4.;
        let path = vec![start.to_array(), bow.to_array(), end.to_array()];
        let depth = sounding(g, &path, vessel.width_m);
        if depth >= required {
            return Some((path, depth));
        }
    }
    None
}

fn commission(state: &mut Settlements, d: &Domain, pier: &Structure, owner: &str, cargo: bool) {
    let kind = if cargo { "cargo_boat" } else { "fishing_boat" };
    let id = format!("{}/{kind}", pier.id);
    if state.berths.iter().any(|b| b.vessel_id == id) {
        return;
    }
    let dims = if cargo {
        [4.2, 13., 8.2]
    } else {
        [2.8, 8.5, 5.2]
    };
    let axis = direction(pier.bearing);
    let end = pier.position() + axis * (pier.length_m * 0.5);
    for side in [1., -1.] {
        let p = end
            + axis * (dims[1] * 0.15)
            + axis.perp() * side * (0.6 + (pier.width_m + dims[0]) * 0.5);
        let Some(s) = d.open(p) else {
            continue;
        };
        if d.weight(p) <= 0.
            || state
                .structures
                .iter()
                .any(|s| s.id != pier.id && s.contains(p, dims[0] * 0.5))
        {
            continue;
        }
        if footprint(d, p, pier.bearing, dims[0], dims[1], false).is_none() {
            continue;
        }
        let mut vessel = build(id.clone(), owner, kind, p, s.head, dims, pier.bearing);
        if let Some((path, depth)) = approach(d.g, &vessel) {
            vessel.stage = 2;
            vessel.work = 12.;
            state.berths.push(BerthAccess {
                pier_id: pier.id.clone(),
                vessel_id: id,
                depth_m: depth,
                draft_m: draft(kind),
                navigable: true,
                approach: path,
            });
            state.structures.push(vessel);
            break;
        }
    }
}

pub(super) fn advance(state: &mut Settlements, d: &Domain, owner: &str) {
    let works = state
        .structures
        .iter()
        .filter(|s| s.centre_id == owner && s.stage == 2 && s.damage < 0.6);
    let loaded = works.clone().any(|s| s.kind == "storehouse");
    let demand = works
        .clone()
        .filter(|s| {
            matches!(
                s.kind,
                "cottage" | "fishery" | "workshop" | "market" | "storehouse"
            )
        })
        .count();
    let piers: Vec<_> = works.filter(|s| s.kind == "pier").cloned().collect();
    for pier in &piers {
        commission(state, d, pier, owner, false);
        if loaded && demand >= 4 {
            commission(state, d, pier, owner, true);
        }
    }
    let outer_id = format!("{owner}/outer-pier");
    if demand < 5 || piers.len() != 1 || state.structures.iter().any(|s| s.id == outer_id) {
        return;
    }
    let first = &piers[0];
    let axis = direction(first.bearing);
    let land = first.position() - axis * (first.length_m * 0.5);
    for distance in [18., -18., 27., -27., 36., -36., 45., -45.] {
        for inset in [0., 4., 8., 12.] {
            let p = land + axis.perp() * distance - axis * inset;
            if d.weight(p) < 0.1
                || d.dry(p).is_none()
                || state.structures.iter().any(|s| s.contains(p, 4.))
            {
                continue;
            }
            let Some(b) = shore(d, p, first.bearing, 1.8) else {
                continue;
            };
            let bearing = b.waterward.x.atan2(-b.waterward.y).to_degrees();
            let mid = p + b.waterward * (0.5 * b.length);
            if footprint(d, mid, bearing, 4.5, b.length, false).is_none() {
                continue;
            }
            let Some(path) =
                super::routes::connect(d, &state.structures, &state.routes, land, p, 80)
            else {
                continue;
            };
            if path.iter().any(|r| r.bridge) {
                continue;
            }
            state.add_path(path, owner, &format!("{owner}/quayside"), 3.);
            state.structures.push(build(
                outer_id,
                owner,
                "pier",
                mid,
                b.level + 0.45,
                [4.5, b.length, 0.65],
                bearing,
            ));
            return;
        }
    }
}

pub(super) fn sound(g: &Grid, state: &mut Settlements) {
    for berth in &mut state.berths {
        let Some(vessel) = state.structures.iter().find(|s| s.id == berth.vessel_id) else {
            continue;
        };
        berth.depth_m = sounding(g, &berth.approach, vessel.width_m);
        if berth.depth_m < berth.draft_m + 0.15 {
            if let Some((path, depth)) = approach(g, vessel) {
                berth.approach = path;
                berth.depth_m = depth;
            }
        }
        berth.navigable = berth.depth_m >= berth.draft_m + 0.15
            && vessel.damage < 0.65
            && state
                .structures
                .iter()
                .any(|s| s.id == berth.pier_id && s.damage < 0.65);
    }
}
