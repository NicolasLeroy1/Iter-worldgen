use super::super::grading::TOLERANCE_M;
use super::Road;
use crate::{
    grid::Grid,
    recipe::{Kind, Pass},
    settlement::ROAD_SURFACE_M,
    voxel::column,
};
use glam::DVec2;
use std::collections::BTreeMap;

pub(super) struct Segment {
    route: usize,
    start: DVec2,
    delta: DVec2,
    length2: f64,
    floor: f64,
    rise: f64,
    station: f64,
    length: f64,
    half_width: f64,
    working: bool,
    bridge: bool,
}

impl Segment {
    fn project(&self, p: DVec2) -> (f64, f64, f64) {
        let t = (p - self.start).dot(self.delta) / self.length2;
        let t = t.clamp(0., 1.);
        (
            p.distance(self.start + t * self.delta),
            self.floor + t * self.rise,
            t,
        )
    }

    fn cells(&self, g: &Grid, radius: f64, visit: impl FnMut(usize)) {
        let end = self.start + self.delta;
        visit_cells(
            g,
            self.start.min(end) - radius,
            self.start.max(end) + radius,
            visit,
        );
    }
}

fn visit_cells(g: &Grid, low: DVec2, high: DVec2, mut visit: impl FnMut(usize)) {
    let pitch = f64::from(g.pitch);
    let origin = DVec2::from_array(g.world_origin(true));
    let low = ((low - origin) / pitch).floor().max(DVec2::ZERO);
    let high = ((high - origin) / pitch).ceil();
    for row in low.y as usize..(high.y as usize).min(g.height) {
        for col in low.x as usize..(high.x as usize).min(g.width) {
            visit(row * g.width + col);
        }
    }
}

#[derive(Default)]
pub(super) struct Candidates {
    segments: Vec<usize>,
    pub(super) buildings: Vec<usize>,
}

fn flat_bed(g: &Grid, rows: &[Segment]) -> bool {
    if rows.is_empty() || g.pools.active {
        return false;
    }
    rows.iter().all(|s| {
        if s.rise.abs() > 1e-8 {
            return false;
        }
        let mut flat = true;
        s.cells(g, s.half_width, |i| {
            flat &= !column::detailed(g, i)
                && (f64::from(g.top(i)) - s.floor).abs() <= TOLERANCE_M
                && g.top(i) > 0.1
                && g.water[i] <= 0.30;
        });
        flat
    })
}

pub(super) struct Corridors {
    pub(super) segments: Vec<Segment>,
    pub(super) region: BTreeMap<usize, Candidates>,
    pub(super) roads: BTreeMap<usize, Road>,
}

/// Survey active workfronts, then index neighbouring rights of way and plots
/// only where their footprints can intersect construction.
pub(super) fn survey(g: &mut Grid, op: &Pass, owner: &str) -> Option<Corridors> {
    let explicit = format!("{owner}/");
    let is_working = |route: &crate::settlement::Route| {
        let owned = if op.kind == Kind::Road {
            route.id.starts_with(&explicit)
        } else {
            route.centre_id == owner && !route.id.starts_with("road/")
        };
        owned && route.damage < 0.65 && route.grading.as_ref().is_some_and(|p| !p.ready)
    };
    if !g.settlements.routes.iter().any(is_working) {
        return None;
    }
    let mut segments = Vec::new();
    let mut region = BTreeMap::<usize, Candidates>::new();
    let mut roads = BTreeMap::<usize, Road>::new();
    let mut already_level = Vec::new();
    let mut previous_link = "";
    let mut approach_open = true;
    for (index, route) in g.settlements.routes.iter().enumerate() {
        let bridge = route.kind == "bridge";
        if !bridge && route.kind != "road" {
            continue;
        }
        let working = is_working(route);
        let first = segments.len();
        let mut length = 0.;
        for pair in route.points.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let start = DVec2::new(a[0], a[2]);
            let delta = DVec2::new(b[0], b[2]) - start;
            if delta.length_squared() <= 1e-10 {
                continue;
            }
            segments.push(Segment {
                route: index,
                start,
                delta,
                length2: delta.length_squared(),
                floor: a[1] - ROAD_SURFACE_M,
                rise: b[1] - a[1],
                station: length,
                length: delta.length(),
                half_width: route.width_m * 0.5,
                working,
                bridge,
            });
            length += delta.length();
        }
        let prefix = route
            .id
            .rsplit_once("/link-")
            .map(|(p, _)| p)
            .unwrap_or(&route.id);
        if prefix != previous_link {
            approach_open = true;
        }
        previous_link = prefix;
        if working {
            if op.resolution_m.is_none() && flat_bed(g, &segments[first..]) {
                already_level.push((index, length));
                for s in &mut segments[first..] {
                    s.working = false;
                }
            } else {
                let old = route.grading.as_ref().unwrap().worked_length_m;
                // Crews advance from the network-facing endpoint. Nearby cuts
                // still consume several cycles after the survey front passes.
                let reach = if approach_open {
                    (old + 2.4 * route.width_m * f64::from(op.strength)).min(length)
                } else {
                    old
                };
                roads.insert(
                    index,
                    Road {
                        reach,
                        length,
                        ..Road::default()
                    },
                );
                approach_open &= old >= length;
                for (j, s) in segments[first..]
                    .iter()
                    .enumerate()
                    .take_while(|(_, s)| s.station < reach)
                {
                    s.cells(g, 3.5 * s.half_width, |i| {
                        region.entry(i).or_default().segments.push(first + j)
                    });
                }
            }
        } else if bridge {
            approach_open &= route.stage > 0;
        }
    }
    for (i, length) in already_level {
        let plan = g.settlements.routes[i].grading.as_mut().unwrap();
        plan.ready = true;
        plan.worked_length_m = length;
    }
    if region.is_empty() {
        return None;
    }

    for (j, s) in segments
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.working || s.station >= roads[&s.route].reach)
    {
        s.cells(g, s.half_width, |i| {
            if let Some(c) = region.get_mut(&i) {
                c.segments.push(j);
            }
        });
    }
    for (j, b) in g.settlements.structures.iter().enumerate() {
        let p = DVec2::new(b.x, b.z);
        let radius = b.width_m.hypot(b.length_m) * 0.5;
        visit_cells(g, p - radius, p + radius, |i| {
            if let Some(c) = region.get_mut(&i) {
                c.buildings.push(j);
            }
        });
    }

    Some(Corridors {
        segments,
        region,
        roads,
    })
}

pub(super) fn assign_leaf(
    g: &Grid,
    segments: &[Segment],
    roads: &mut BTreeMap<usize, Road>,
    candidates: &Candidates,
    p: DVec2,
    j: usize,
    site: &super::Site,
) {
    let reserved = candidates
        .buildings
        .iter()
        .any(|&b| g.settlements.structures[b].contains(p, 0.));
    if reserved {
        return;
    }
    // On shared pavement the earliest surveyed carriageway owns the
    // physically graded surface. Crossing approaches meet that same bed.
    let mut beds = BTreeMap::<usize, (f64, f64, bool)>::new();
    let mut shoulder = None::<(usize, f64)>;
    let mut abutments = Vec::new();
    for &k in &candidates.segments {
        let s = &segments[k];
        let (distance, floor, t) = s.project(p);
        let ratio = distance / s.half_width;
        if s.bridge {
            if ratio <= 1. && t > 0. && t < 1. {
                let points = &g.settlements.routes[s.route].points;
                let end = [points.first().unwrap(), points.last().unwrap()]
                    .into_iter()
                    .find(|at| {
                        p.distance_squared(DVec2::new(at[0], at[2])) <= 2. * s.half_width.powi(2)
                    });
                let Some(end) = end else {
                    return;
                };
                if !super::dry(g, site) {
                    return;
                }
                abutments.push(*end);
            }
            continue;
        }
        let reached = s.working
            && s.station + t * s.length <= roads[&s.route].reach
            && roads[&s.route].reach > 0.;
        if ratio <= 1. {
            let nearest = beds
                .entry(s.route)
                .or_insert((f64::INFINITY, floor, reached));
            if distance < nearest.0 {
                *nearest = (distance, floor, reached);
            }
        } else if reached && ratio < 3.5 && shoulder.is_none_or(|(_, old)| ratio < old) {
            shoulder = Some((s.route, ratio));
        }
    }
    // A transverse lane can still be inside the bridge footprint for its
    // first few metres on shore. Only its linked, dry carriageway can shape
    // that abutment. Other roads, verges and everything offshore stay clear.
    for end in abutments {
        let tied = beds.keys().any(|&i| {
            let points = &g.settlements.routes[i].points;
            [points.first().unwrap(), points.last().unwrap()]
                .into_iter()
                .any(|p| p.iter().zip(end).all(|(a, b)| (a - b).abs() < 1e-5))
        });
        if !tied {
            return;
        }
    }
    if let Some((_, &(_, target, _))) = beds.first_key_value() {
        // A finer survey can reveal an unsupported fringe on a
        // previously completed lane. The first crew that reaches the
        // junction pays for that shared contact at the older datum.
        let mut funded = false;
        for (route, (_, _, reached)) in beds {
            if reached {
                let r = roads.get_mut(&route).unwrap();
                if funded {
                    r.junctions.push((j, target));
                } else {
                    r.bed.push((j, target));
                    funded = true;
                }
            }
        }
    } else if let Some((route, ratio)) = shoulder {
        let depth = ((ratio - 1.) / 2.5 * std::f64::consts::PI).sin()
            * g.settlements.routes[route].width_m
            * 0.7;
        roads.get_mut(&route).unwrap().shoulders.push((j, depth));
    }
}
