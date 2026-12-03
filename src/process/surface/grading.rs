use super::{Budget, Site, Terrain};
use crate::{grid::Grid, voxel::column};

pub(super) const TOLERANCE_M: f64 = 0.08;

pub(super) fn dry(g: &Grid, s: &Site) -> bool {
    let top = s.layers.top();
    let [x, z] = s.rect.center();
    g.sea_dry(top) && crate::water::surface_head(g, s.cell, x, z, top) - top <= 0.30
}

/// Loose surface cover and the upper solid stratum are available for excavation.
/// Underground air pockets retain at least 30 cm of supporting rock.
pub(super) fn cut_depth(g: &Grid, s: &Site, depth: f64) -> f64 {
    let mut depth = depth;
    if depth > s.layers.sediment + s.layers.lava {
        let [x, z] = s.rect.center();
        let spans = column::spans(g, s.cell, x, z);
        let roof = spans.last().unwrap()[0] + 0.30;
        let rock = (s.layers.bed - roof.max(f64::from(g.floor))).max(0.);
        depth = depth.min(s.layers.sediment + s.layers.lava + rock);
    }
    depth
}

/// Exchange loose material between measured capacities (m³). Residual capacities
/// stay available to other local sources and sinks within the same cycle.
pub(super) fn haul(
    g: &Grid,
    sites: &mut [Site],
    cuts: &mut [(usize, f64)],
    fills: &mut [(usize, f64)],
    budget: &mut Budget,
) {
    let mut receiver = 0;
    for (donor, available) in cuts.iter_mut() {
        let donor = *donor;
        while *available > 0. && receiver < fills.len() {
            let (j, room) = &mut fills[receiver];
            if *room <= 0. {
                receiver += 1;
                continue;
            }
            let volume = (*available).min(*room);
            let area = sites[donor].rect.area();
            let load = Terrain::harvest(g, &mut sites[donor], volume, volume / area);
            if load[0] <= 0. {
                *available = 0.;
                break;
            }
            budget.travel += sites[donor].pos.distance(sites[*j].pos) * load[0];
            budget.moved += load[0];
            let dest = &mut sites[*j];
            let area = dest.rect.area();
            let gravel = (load[0] - load[1] - load[2]).max(0.) / area;
            dest.deposit(5, gravel);
            dest.deposit(2, load[2] / area);
            dest.deposit(11, load[1] / area);
            // Account the actual load. Close only round-off-sized capacity so
            // even tiny leaves can participate without stranding a receiver.
            *available -= load[0];
            *room -= load[0];
            let roundoff = volume * (8. * f64::EPSILON);
            if *available <= roundoff {
                *available = 0.;
            }
            if *room <= roundoff {
                *room = 0.;
                receiver += 1;
            }
        }
    }
}

/// Refine working parent cells only when their existing leaves are coarser.
pub(super) fn refine(
    g: &mut Grid,
    cells: impl IntoIterator<Item = usize>,
    target: f32,
) -> Result<Option<f32>, String> {
    let mut to_refine = Vec::new();
    let mut coarsest = 0_f32;
    for i in cells {
        let pitch = g.pitch / g.refinement.get(&i).copied().unwrap_or(1) as f32;
        coarsest = coarsest.max(pitch);
        if pitch > target {
            to_refine.push(i);
        }
    }
    if coarsest == 0. {
        return Ok(None);
    }
    let resolution = if to_refine.is_empty() {
        coarsest
    } else {
        column::refine(g, &to_refine, target)?
    };
    Ok(Some(resolution))
}
