use super::{
    grading::{cut_depth, dry, haul, TOLERANCE_M},
    Budget, Site, Terrain,
};
use crate::{
    grid::Grid,
    recipe::Pass,
    settlement::{ground_at, Structure},
    voxel::column,
};
use glam::DVec2;
use std::collections::BTreeMap;

/// Broad-phase overlap in regional coordinates, followed by a leaf-centre
/// footprint test. Two neighbouring lots may share a parent terrain cell.
struct Footprint {
    centre: DVec2,
    half: DVec2,
    along: DVec2,
}

impl Footprint {
    fn new(g: &Grid, b: &Structure) -> Self {
        let (sin, cos) = b.bearing.to_radians().sin_cos();
        Self {
            centre: DVec2::from_array(g.local_point(b.x, b.z).map(f64::from)),
            half: DVec2::new(b.width_m, b.length_m) * 0.5,
            along: DVec2::new(sin, -cos),
        }
    }

    fn cells(&self, g: &Grid) -> Vec<usize> {
        let pitch = f64::from(g.pitch);
        let across = self.along.perp();
        let extent = self.along.abs() * self.half.y + across.abs() * self.half.x;
        let corner = DVec2::from_array(g.origin.map(f64::from)) - DVec2::splat(pitch * 0.5);
        let lower = ((self.centre - extent - corner) / pitch)
            .floor()
            .max(DVec2::ZERO);
        let upper = ((self.centre + extent - corner) / pitch).ceil();
        let projection = pitch * 0.5 * (self.along.x.abs() + self.along.y.abs());
        let mut cells = Vec::new();
        for z in lower.y as usize..(upper.y as usize).min(g.height) {
            for x in lower.x as usize..(upper.x as usize).min(g.width) {
                let i = z * g.width + x;
                let (px, pz) = g.pos(i);
                let d = DVec2::new(px.into(), pz.into()) - self.centre;
                if d.dot(self.along).abs() < self.half.y + projection
                    && d.dot(across).abs() < self.half.x + projection
                {
                    cells.push(i);
                }
            }
        }
        cells
    }

    fn across(&self, p: DVec2) -> Option<f64> {
        let d = p - self.centre;
        let cross = d.dot(self.along.perp());
        (cross.abs() <= self.half.x && d.dot(self.along).abs() <= self.half.y).then_some(cross)
    }
}

struct Lot {
    structure: usize,
    footprint: Footprint,
    centre: DVec2,
    before: f64,
    samples: Vec<(usize, f64)>,
}

fn grade_bench(
    g: &Grid,
    sites: &mut [Site],
    samples: &[usize],
    target: f64,
    effort: f64,
    budget: &mut Budget,
) {
    let mut donors = Vec::new();
    let mut fills = Vec::new();
    for &j in samples {
        let s = &sites[j];
        let error = s.layers.top() - target;
        let allowance = effort * s.weight;
        if allowance <= 0. || error.abs() < 1e-8 || !dry(g, s) {
            continue;
        }
        let area = s.rect.area();
        if error < 0. {
            fills.push((j, allowance.min(-error) * area));
        } else {
            let depth = cut_depth(g, s, allowance.min(error));
            if depth > 1e-8 {
                donors.push((j, depth * area));
            }
        }
    }
    // Deepest cuts/fills first, preserving stable native-cell order on ties.
    donors.sort_by(|a, b| sites[b.0].layers.top().total_cmp(&sites[a.0].layers.top()));
    fills.sort_by(|a, b| sites[a.0].layers.top().total_cmp(&sites[b.0].layers.top()));
    haul(g, sites, &mut donors, &mut fills, budget);
}

/// A pass funds only its own surveyed plots. Existing foundations retire once
/// level so subsequent floods, faults, or ruin passes can damage them normally.
pub(super) fn grade_lots(
    g: &mut Grid,
    op: &Pass,
    weights: &[f32],
    owner: &str,
) -> Result<(Budget, Option<f32>), String> {
    let mut region: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut lots = Vec::new();
    for index in 0..g.settlements.structures.len() {
        let b = &g.settlements.structures[index];
        if b.centre_id != owner || b.damage >= 0.65 || b.grading.as_ref().is_none_or(|p| p.ready) {
            continue;
        }
        let footprint = Footprint::new(g, b);
        let cells = footprint.cells(g);
        let Some(&first) = cells.first() else {
            continue;
        };
        let level = g.top(first);
        // Flat, homogeneous farmland requires no cuts or new subdivisions.
        if op.resolution_m.is_none()
            && b.grading.as_ref().unwrap().targets.is_empty()
            && cells.iter().all(|&i| {
                g.top(i) == level
                    && g.sea_dry(f64::from(level))
                    && weights[i] > 0.
                    && g.water[i] <= 0.30
                    && !g.pools.active
                    && !column::detailed(g, i)
            })
        {
            let b = &mut g.settlements.structures[index];
            b.grading.as_mut().unwrap().targets.push(f64::from(level));
            b.record_grade(level.into(), true, 0.);
            continue;
        }
        let centre = DVec2::new(b.x, b.z);
        let Some(before) = ground_at(g, centre) else {
            continue;
        };
        let lot = lots.len();
        for i in cells {
            region.entry(i).or_default().push(lot);
        }
        lots.push(Lot {
            structure: index,
            centre,
            before,
            footprint,
            samples: Vec::new(),
        });
    }

    let mut budget = Budget::default();
    let target = op.resolution_m.unwrap_or(2.).min(2.);
    let Some(resolution) = super::grading::refine(
        g,
        region.keys().copied().filter(|&i| weights[i] > 0.),
        target,
    )?
    else {
        return Ok((budget, None));
    };
    let mut sites = Vec::new();
    let mut cells = Vec::with_capacity(region.len());
    let brush = g.local_point(op.x, op.z);
    for (i, candidates) in region {
        let c = Terrain::read_cell(g, op, weights, brush, i, &mut sites);
        for &j in c.values() {
            for &k in &candidates {
                if let Some(across) = lots[k].footprint.across(sites[j].pos) {
                    lots[k].samples.push((j, across));
                    break;
                }
            }
        }
        cells.push((i, c));
    }

    let mut results = Vec::new();
    for lot in lots {
        if lot.samples.is_empty() {
            continue;
        }
        let b = &g.settlements.structures[lot.structure];
        let mut targets = b.grading.as_ref().unwrap().targets.clone();
        let bands = if targets.is_empty() {
            let (lo, hi) = lot
                .samples
                .iter()
                .map(|(j, _)| sites[*j].layers.top())
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), top| {
                    (lo.min(top), hi.max(top))
                });
            b.grade_bands(hi - lo)
        } else {
            targets.len()
        };
        let mut benches = vec![Vec::new(); bands];
        for (j, across) in lot.samples {
            benches[b.grade_band(across, bands)].push(j);
        }
        if targets.is_empty() {
            targets = benches
                .iter()
                .map(|bench| {
                    let (volume, area) = bench.iter().fold((0., 0.), |(v, a), &j| {
                        let s = &sites[j];
                        (v + s.layers.top() * s.rect.area(), a + s.rect.area())
                    });
                    if area > 0. {
                        volume / area
                    } else {
                        lot.before
                    }
                })
                .collect();
        }
        let mut ready = true;
        for (bench, &target) in benches.iter().zip(&targets) {
            grade_bench(
                g,
                &mut sites,
                bench,
                target,
                0.18 * f64::from(op.strength),
                &mut budget,
            );
            ready &= bench.iter().all(|&j| {
                let s = &sites[j];
                (s.layers.top() - target).abs() <= TOLERANCE_M && dry(g, s)
            });
        }
        results.push((lot.structure, lot.centre, lot.before, targets, ready));
    }
    Terrain::commit_cells(cells, &sites, g, &mut budget);
    for (i, centre, before, targets, ready) in results {
        let delta = ground_at(g, centre).unwrap_or(before) - before;
        let base = targets.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let b = &mut g.settlements.structures[i];
        if b.grading.as_ref().unwrap().targets.is_empty() {
            b.grading.as_mut().unwrap().targets = targets;
        }
        b.record_grade(base, ready, delta);
    }
    Ok((budget, Some(resolution)))
}
