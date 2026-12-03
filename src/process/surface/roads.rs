//! Shape each reached carriageway station to its planned longitudinal grade.
mod survey;
use super::{
    grading::{cut_depth, dry, haul, TOLERANCE_M},
    Budget, Site, Terrain,
};
use crate::{
    grid::Grid,
    recipe::Pass,
    settlement::{self, RoadGrade, Route, ROAD_SURFACE_M},
    voxel::{column, surface::Cell},
};
use glam::DVec2;

#[derive(Default)]
struct Road {
    bed: Vec<(usize, f64)>,
    shoulders: Vec<(usize, f64)>,
    junctions: Vec<(usize, f64)>,
    reach: f64,
    length: f64,
}

/// A branch shares the older road's physical pavement where the two widths overlap.
fn older_floor(route: &Route, leaf: DVec2) -> Option<f64> {
    if route.kind != "road" {
        return None;
    }
    let mut nearest = None;
    let mut distance2 = (route.width_m * 0.5).powi(2);
    for pair in route.points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let start = DVec2::new(a[0], a[2]);
        let delta = DVec2::new(b[0], b[2]) - start;
        if delta.length_squared() <= 1e-10 {
            continue;
        }
        let t = ((leaf - start).dot(delta) / delta.length_squared()).clamp(0., 1.);
        let d = leaf.distance_squared(start + t * delta);
        if d <= distance2 {
            distance2 = d;
            nearest = Some(a[1] + t * (b[1] - a[1]) - ROAD_SURFACE_M);
        }
    }
    nearest
}

/// Inspect the actual leaf below each station even when a bridge, foundation
/// or boundary excluded it from the earthwork site list. Allow only the rise
/// between the station and its own voxel centre at the local running grade.
fn stations_supported(
    g: &Grid,
    index: usize,
    cells: &[(usize, Cell<usize>)],
    sites: &[Site],
) -> bool {
    let points = &g.settlements.routes[index].points;
    points.iter().enumerate().all(|(k, &[x, y, z])| {
        let p = DVec2::new(x, z);
        let Some(i) = settlement::cell(g, p) else {
            return false;
        };
        let Ok(at) = cells.binary_search_by_key(&i, |(cell, _)| *cell) else {
            return false;
        };
        let [cx, cz] = column::corner(g, i);
        let s = &sites[*cells[at].1.get(x - cx, z - cz)];
        if !dry(g, s) {
            return false;
        }
        let [dx, dz] = s.rect.center();
        let leaf = DVec2::new(cx + dx, cz + dz);
        let mut grade = 0_f64;
        for neighbour in &points[k.saturating_sub(1)..=(k + 1).min(points.len() - 1)] {
            let run = p.distance(DVec2::new(neighbour[0], neighbour[2]));
            if run > 1e-6 {
                grade = grade.max((neighbour[1] - y).abs() / run);
            }
        }
        let floor = s.layers.top();
        (floor - (y - ROAD_SURFACE_M)).abs() <= TOLERANCE_M + grade * p.distance(leaf)
            || g.settlements.routes[..index]
                .iter()
                .find_map(|r| older_floor(r, leaf))
                .is_some_and(|target| (floor - target).abs() <= TOLERANCE_M)
    })
}

/// Distribute the residual volume over both verges. Their displacement tapers
/// to zero at the carriageway and at the edge of the working corridor.
fn match_shoulder_volume(shoulders: &mut [(usize, f64)], need: f64) {
    let available: f64 = shoulders.iter().map(|(_, v)| v).sum();
    if available > need {
        let share = need / available;
        for (_, v) in shoulders {
            *v *= share;
        }
    }
}

impl Road {
    fn move_earth(
        &self,
        g: &Grid,
        sites: &mut [Site],
        cells: &[(usize, Cell<usize>)],
        plan: &mut RoadGrade,
        effort: f64,
        budget: &mut Budget,
    ) {
        let mut cuts = Vec::new();
        let mut fills = Vec::new();
        let mut net = 0.;
        for &(j, target) in &self.bed {
            let s = &sites[j];
            let error = s.layers.top() - target;
            let area = s.rect.area();
            net += error * area;
            if s.weight <= 0. || !dry(g, s) {
                continue;
            }
            let depth = error.abs().min(effort * s.weight);
            if error > 1e-8 {
                cuts.push((j, cut_depth(g, s, depth) * area));
            } else if error < -1e-8 {
                fills.push((j, depth * area));
            }
        }
        haul(g, sites, &mut cuts, &mut fills, budget);
        // Exchange only the long-term material surplus/deficit with the
        // shoulders: one side having slower crews is no reason to mine a ditch.
        let need = if net < 0. { &fills } else { &cuts }
            .iter()
            .map(|(_, v)| v)
            .sum::<f64>()
            .min(net.abs());
        if need > 1e-8 {
            let mut capacity = Vec::new();
            for &(j, limit) in &self.shoulders {
                let s = &sites[j];
                if s.weight <= 0. || !dry(g, s) {
                    continue;
                }
                let [x, z] = s.rect.center();
                let top = s.layers.top();
                // Preserve the first measured surface through later finer brush passes.
                let original = plan.shoulder_baseline.entry(s.cell).or_insert_with(|| {
                    let index = cells.binary_search_by_key(&s.cell, |(i, _)| *i).unwrap();
                    cells[index].1.map(|&j| sites[j].initial.top()).into()
                });
                let initial = *original.get(x, z);
                let sea_floor = g.sea_level.map_or(f64::NEG_INFINITY, |sl| f64::from(sl) + 0.11);
                let amount = if net < 0. {
                    cut_depth(
                        g,
                        s,
                        (top - (initial - limit).max(sea_floor))
                            .max(0.)
                            .min(effort * s.weight),
                    )
                } else {
                    (initial + limit - top).max(0.).min(effort * s.weight)
                };
                if amount > 0. {
                    capacity.push((j, amount * s.rect.area()));
                }
            }
            match_shoulder_volume(&mut capacity, need);
            if net < 0. {
                haul(g, sites, &mut capacity, &mut fills, budget);
            } else {
                haul(g, sites, &mut cuts, &mut capacity, budget);
            }
        }
    }

    fn supported(&self, g: &Grid, sites: &[Site]) -> bool {
        let supported = |j: usize, h: f64| {
            (sites[j].layers.top() - h).abs() <= TOLERANCE_M && dry(g, &sites[j])
        };
        self.reach >= self.length
            && !(self.bed.is_empty() && self.junctions.is_empty())
            && self
                .bed
                .iter()
                .chain(&self.junctions)
                .all(|&(j, h)| supported(j, h))
    }
}

pub(super) fn grade_roads(
    g: &mut Grid,
    op: &Pass,
    weights: &[f32],
    owner: &str,
) -> Result<(Budget, Option<f32>), String> {
    let mut budget = Budget::default();
    let Some(survey::Corridors {
        segments,
        region,
        mut roads,
    }) = survey::survey(g, op, owner)
    else {
        return Ok((budget, None));
    };
    let target = op.resolution_m.unwrap_or(1.).min(1.);
    // A planted/foundation survey fixes a volume-balanced target from its
    // current leaf footprints. Subdividing those boundary leaves during work
    // would change the material assigned to that still-active lot.
    let refinable = region
        .iter()
        .filter(|(i, c)| {
            weights[**i] > 0.
                && !c.buildings.iter().any(|&b| {
                    g.settlements.structures[b]
                        .grading
                        .as_ref()
                        .is_some_and(|p| !p.ready && !p.targets.is_empty())
                })
        })
        .map(|(&i, _)| i)
        .collect::<Vec<_>>();
    let resolution = super::grading::refine(g, refinable, target)?;
    let world_offset =
        DVec2::from_array(g.world_origin(false)) - DVec2::from_array(g.origin.map(f64::from));
    let mut cells = Vec::new();
    let mut sites = Vec::new();
    let centre = g.local_point(op.x, op.z);
    for (i, candidates) in region {
        let cell = Terrain::read_cell(g, op, weights, centre, i, &mut sites);
        for &j in cell.values() {
            let p = sites[j].pos + world_offset;
            survey::assign_leaf(g, &segments, &mut roads, &candidates, p, j, &sites[j]);
        }
        cells.push((i, cell));
    }
    let effort = 0.18 * f64::from(op.strength);

    for (&index, road) in &roads {
        let mut plan = g.settlements.routes[index].grading.take().unwrap();
        road.move_earth(g, &mut sites, &cells, &mut plan, effort, &mut budget);
        g.settlements.routes[index].grading = Some(plan);
    }
    for (&index, road) in &roads {
        let ready = road.supported(g, &sites) && stations_supported(g, index, &cells, &sites);
        let plan = g.settlements.routes[index].grading.as_mut().unwrap();
        plan.worked_length_m = road.reach;
        plan.ready = ready;
        if ready {
            plan.shoulder_baseline.clear();
        }
    }
    Terrain::commit_cells(cells, &sites, g, &mut budget);
    Ok((budget, resolution))
}
