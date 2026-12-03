//! A refuge occupies existing roofed air and needs a dry pedestrian connection
//! to daylight. Build a local graph of the same adaptive floor/roof intervals
//! used by voxel sampling and underground water.
use super::{
    build, cell, construction, direction, ordinate, Centre, Domain, Grid, Pass, Route, Settlements,
};
use crate::voxel::column;
use glam::{DVec2, DVec3};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const WIDTH: f64 = 3.;
const LENGTH: f64 = 4.;
const HEIGHT: f64 = 2.4;
const PATH_WIDTH: f64 = 1.15;
const HEADROOM: f64 = 1.85;
const STEP: f64 = 0.48;

#[derive(Clone, Copy)]
struct Floor {
    y: f64,
    roof: f64,
    wet: bool,
}

fn floors(g: &Grid, i: usize, p: DVec2) -> Vec<Floor> {
    let [ox, oz] = column::corner(g, i);
    let x = p.x - ox;
    let z = p.y - oz;
    let solids = column::spans(g, i, x, z);
    solids
        .iter()
        .enumerate()
        .map(|(n, band)| {
            let y = band[1];
            let roof = solids.get(n + 1).map_or(f64::INFINITY, |b| b[0]);
            let wet = (roof.is_infinite() && g.is_below_sea(y))
                || g.pools.at(i, x, z).map_or_else(
                    || {
                        roof.is_infinite()
                            && g.water[i] > 0.
                            && f64::from(g.top(i) + g.water[i]) > y + 0.1
                    },
                    |mut pools| pools.any(|(bottom, head, _)| bottom < y + 0.1 && head > y + 0.10),
                );
            Floor { y, roof, wet }
        })
        .collect()
}

fn floor_at(g: &Grid, p: DVec2, y: f64) -> Option<Floor> {
    floors(g, cell(g, p)?, p)
        .into_iter()
        .filter(|s| (s.y - y).abs() <= STEP && s.roof - s.y >= HEADROOM)
        .min_by(|a, b| (a.y - y).abs().total_cmp(&(b.y - y).abs()))
}

fn point(p: DVec2, y: f64) -> [f64; 3] {
    [p.x, y, p.y]
}

fn local_rock(g: &Grid, i: usize) -> bool {
    g.detail.contains_key(&i)
        || g.dissolution.contains_key(&i)
        || g.fractures.contains_key(&i)
        || g.substrate.as_ref().is_some_and(|s| s.touches(i))
}

fn strips(g: &Grid, i: usize) -> (Vec<f64>, Vec<Vec<f64>>) {
    if local_rock(g, i) || g.pools.at(i, 0., 0.).is_some() {
        return column::strips(g, i);
    }
    // A refinement request alone introduces no wall, floor step or water surface.
    let bounds = vec![0., f64::from(g.pitch)];
    (bounds.clone(), vec![bounds])
}

/// Visit each occupied horizontal leaf touched by this oriented rectangle.
/// A thin partition between the centreline and either shoulder must be tested.
fn footprint(
    g: &Grid,
    p: DVec2,
    axis: DVec2,
    width: f64,
    length: f64,
    mut visit: impl FnMut(usize, DVec2) -> bool,
) -> bool {
    let across = axis.perp();
    let bounds = axis.abs() * (length * 0.5) + across.abs() * (width * 0.5);
    let (Some(first), Some(last)) = (cell(g, p - bounds), cell(g, p + bounds)) else {
        return false;
    };
    for row in first / g.width..=last / g.width {
        for col in first % g.width..=last % g.width {
            let i = row * g.width + col;
            let corner = DVec2::from_array(column::corner(g, i));
            let (zs, rows) = strips(g, i);
            for (z, xs) in zs.windows(2).zip(rows) {
                for x in xs.windows(2) {
                    let half = DVec2::new(x[1] - x[0], z[1] - z[0]) * 0.5;
                    let mid = corner + DVec2::new(x[0], z[0]) + half;
                    let d = mid - p;
                    if d.abs().cmpge(bounds + half).any()
                        || d.dot(axis).abs() >= length * 0.5 + half.dot(axis.abs())
                        || d.dot(across).abs() >= width * 0.5 + half.dot(across.abs())
                    {
                        continue;
                    }
                    if !visit(i, mid) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

fn open_path(g: &Grid, a: [f64; 3], b: [f64; 3], mask: Option<&[u8]>) -> bool {
    let (from, to) = (ordinate(a), ordinate(b));
    let length = from.distance(to);
    if (b[1] - a[1]).abs() > 0.32 * length + 0.05 {
        return false;
    }
    if length <= 1e-8 {
        return floor_at(g, from, a[1]).is_some_and(|s| !s.wet);
    }
    let axis = (to - from) / length;
    let side = axis.perp() * (PATH_WIDTH / 2.);
    for offset in [-side, DVec2::ZERO, side] {
        // Check every material face, including a thin authored wall between
        // footfall samples. Small native floor steps leave the head clear.
        for height in [STEP + 0.04, HEADROOM] {
            let p = |v: [f64; 3]| DVec3::new(v[0] + offset.x, v[1] + height, v[2] + offset.y);
            if column::horizontal_reach(g, p(a), p(b)) < 1. {
                return false;
            }
        }
    }
    footprint(g, (to + from) * 0.5, axis, PATH_WIDTH, length, |i, p| {
        let t = ((p - from).dot(axis) / length).clamp(0., 1.);
        g.active[i]
            && mask.is_none_or(|m| m[i] > 0)
            && floor_at(g, p, a[1] + (b[1] - a[1]) * t).is_some_and(|s| !s.wet)
    })
}

#[derive(Clone, Copy)]
struct Space {
    min: DVec2,
    max: DVec2,
    floor: Floor,
}

// On each side of a vertical plane the horizontal intervals are disjoint.
// Stacked floors share both interval endpoints. This permits a range lookup
// even when a large old leaf abuts hundreds of much smaller neighbours.
type Faces = BTreeMap<(usize, bool, i64), Vec<(f64, f64, usize)>>;

fn face(space: Space, axis: usize, high: bool) -> ((usize, bool, i64), f64, f64) {
    let at = if high {
        space.max[axis]
    } else {
        space.min[axis]
    };
    (
        // Use 1e-5 m quantization so georeferenced coordinates up to 1e7 m match reliably.
        (axis, high, (at * 1e5).round() as i64),
        space.min[1 - axis],
        space.max[1 - axis],
    )
}

fn index_faces(spaces: &[Space]) -> Faces {
    let mut faces = Faces::new();
    for (i, &space) in spaces.iter().enumerate() {
        for axis in 0..2 {
            for high in [false, true] {
                let (key, lo, hi) = face(space, axis, high);
                faces.entry(key).or_default().push((lo, hi, i));
            }
        }
    }
    for members in faces.values_mut() {
        members.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    faces
}

fn adjacent(faces: &Faces, space: Space) -> Vec<usize> {
    let mut neighbours = Vec::new();
    for axis in 0..2 {
        for high in [false, true] {
            let ((_, _, at), lo, hi) = face(space, axis, high);
            let Some(members) = faces.get(&(axis, !high, at)) else {
                continue;
            };
            let first = members.partition_point(|&(_, end, _)| end <= lo);
            neighbours.extend(
                members[first..]
                    .iter()
                    .take_while(|&&(begin, _, _)| begin < hi)
                    .map(|p| p.2),
            );
        }
    }
    neighbours
}

impl Space {
    fn centre(self) -> DVec2 {
        (self.min + self.max) * 0.5
    }
    fn border(self, other: Self) -> Option<DVec2> {
        let lo = self.min.max(other.min);
        let hi = self.max.min(other.max);
        let d = hi - lo;
        ((d.x.abs() < 1e-6 && d.y > 1e-5) || (d.y.abs() < 1e-6 && d.x > 1e-5))
            .then(|| (lo + hi) * 0.5)
    }
}

fn neighbours(g: &Grid, i: usize) -> impl Iterator<Item = usize> {
    let (x, z) = (i % g.width, i / g.width);
    [
        Some(i),
        (x > 0).then(|| i - 1),
        (x + 1 < g.width).then(|| i + 1),
        (z > 0).then(|| i - g.width),
        (z + 1 < g.height).then(|| i + g.width),
    ]
    .into_iter()
    .flatten()
}

fn room(g: &Grid, p: DVec2, y: f64, heading: f64, mask: Option<&[u8]>) -> Option<f64> {
    let axis = direction(heading);
    let (mut high, mut ceiling) = (f64::NEG_INFINITY, f64::INFINITY);
    let clear = footprint(g, p, axis, WIDTH, LENGTH, |i, q| {
        if !g.active[i] || mask.is_some_and(|m| m[i] == 0) {
            return false;
        }
        let Some(floor) = floor_at(g, q, y) else {
            return false;
        };
        high = high.max(floor.y);
        ceiling = ceiling.min(floor.roof);
        !floor.wet && floor.roof.is_finite()
    });
    (clear && high.is_finite() && ceiling - high >= HEIGHT + 0.20).then_some(high)
}

struct Plan {
    centre: DVec2,
    base: f64,
    bearing: f64,
    path: Vec<[f64; 3]>,
}

fn find(d: &Domain, op: &Pass, built: &Settlements) -> Option<Plan> {
    let g = d.g;
    let origin = DVec2::new(f64::from(op.x), f64::from(op.z));
    let mut cells = BTreeSet::new();
    for (i, &w) in d.weights.iter().enumerate() {
        if w > 0. && (!g.caves[i].is_empty() || local_rock(g, i)) {
            cells.extend(neighbours(g, i));
        }
    }
    let mut spaces = Vec::new();
    let mut queue = VecDeque::new();
    for i in cells {
        if !g.active[i] || d.mask.is_some_and(|m| m[i] == 0) {
            continue;
        }
        let corner = DVec2::from_array(column::corner(g, i));
        let (zs, rows) = strips(g, i);
        for (z, xs) in zs.windows(2).zip(rows) {
            for x in xs.windows(2) {
                let min = corner + DVec2::new(x[0], z[0]);
                let max = corner + DVec2::new(x[1], z[1]);
                for floor in floors(g, i, (min + max) * 0.5) {
                    if floor.wet || floor.roof - floor.y < HEADROOM {
                        continue;
                    }
                    let id = spaces.len();
                    if floor.roof.is_infinite() {
                        queue.push_back(id);
                    }
                    spaces.push(Space { min, max, floor });
                }
            }
        }
    }
    // Breadth-first from daylight. Keeping the crossed face produces a real
    // walk through offset leaf rectangles on either side of each transition.
    let faces = index_faces(&spaces);
    let mut previous = vec![None; spaces.len()];
    while let Some(a) = queue.pop_front() {
        let from = spaces[a];
        for b in adjacent(&faces, from) {
            let to = spaces[b];
            if previous[b].is_some()
                || !to.floor.roof.is_finite()
                || (to.floor.y - from.floor.y).abs() > STEP
            {
                continue;
            }
            let Some(portal) = from.border(to) else {
                continue;
            };
            let through = point(portal, 0.5 * (from.floor.y + to.floor.y));
            if open_path(g, point(from.centre(), from.floor.y), through, d.mask)
                && open_path(g, through, point(to.centre(), to.floor.y), d.mask)
            {
                previous[b] = Some((a, through));
                queue.push_back(b);
            }
        }
    }
    let mut candidates: Vec<_> = (0..spaces.len())
        .filter(|&b| previous[b].is_some() && d.weight(spaces[b].centre()) > 0.)
        .collect();
    candidates.sort_by(|&a, &b| {
        spaces[a]
            .centre()
            .distance_squared(origin)
            .total_cmp(&spaces[b].centre().distance_squared(origin))
    });
    for b in candidates {
        let space = spaces[b];
        let (parent, portal) = previous[b]?;
        let axis = (space.centre() - ordinate(portal)).normalize_or_zero();
        let bearing = axis.x.atan2(-axis.y).to_degrees();
        // In small leaves the room may span several compatible neighbours.
        let p = space
            .centre()
            .lerp(ordinate(portal) + axis * (LENGTH / 2. + 0.2), 0.5);
        if d.weight(p) <= 0.
            || built
                .structures
                .iter()
                .any(|b| (b.base_m - space.floor.y).abs() < HEIGHT && b.contains(p, 2.))
        {
            continue;
        }
        let Some(base) = room(g, p, space.floor.y, bearing, d.mask) else {
            continue;
        };
        let door = point(p - axis * (LENGTH / 2.), base);
        if !open_path(g, portal, door, d.mask) {
            continue;
        }
        let mut path = vec![door, portal];
        let mut node = parent;
        loop {
            path.push(point(spaces[node].centre(), spaces[node].floor.y));
            let Some((before, via)) = previous[node] else {
                break;
            };
            path.push(via);
            node = before;
        }
        path.reverse();
        return Some(Plan {
            centre: p,
            base,
            bearing,
            path,
        });
    }
    None
}

pub(super) fn advance(state: &mut Settlements, d: &Domain, op: &Pass, rate: f64) {
    let id = format!("building/{}/{}/refuge", op.x, op.z);
    if let Some(b) = state.structures.iter_mut().find(|b| b.centre_id == id) {
        if b.accessible == Some(true) {
            let work = rate * d.weight(b.position());
            construction(&mut b.work, &mut b.stage, &mut b.damage, work);
            if let Some(r) = state.routes.iter_mut().find(|r| r.centre_id == id) {
                construction(&mut r.work, &mut r.stage, &mut r.damage, work);
            }
        }
        return;
    }
    let Some(plan) = find(d, op, state) else {
        return;
    };
    let p = plan.centre;
    state.centres.push(Centre {
        id: id.clone(),
        kind: "refuge",
        x: p.x,
        z: p.y,
        attempt: 0,
        credit: 0.,
        last_access_size: None,
    });
    let mut b = build(
        format!("{id}/shelter"),
        &id,
        "refuge",
        p,
        plan.base,
        [WIDTH, LENGTH, HEIGHT],
        plan.bearing,
    );
    b.accessible = Some(true);
    state.structures.push(b);
    state.routes.push(Route {
        grading: None,
        id: format!("{id}/access"),
        centre_id: id,
        target_centre_id: None,
        kind: "cave_path",
        points: plan.path,
        width_m: PATH_WIDTH,
        stage: 0,
        damage: 0.,
        traffic: 0.,
        work: 0.,
    });
}

pub(super) fn inspect(g: &Grid, s: &mut Settlements) {
    for b in s.structures.iter_mut().filter(|b| b.kind == "refuge") {
        let intact = room(g, b.position(), b.base_m, b.bearing, None).is_some();
        let Some(path) = s
            .routes
            .iter()
            .find(|r| r.centre_id == b.centre_id && r.kind == "cave_path")
        else {
            continue;
        };
        let start = path.points[0];
        let daylight =
            floor_at(g, ordinate(start), start[1]).is_some_and(|f| f.roof.is_infinite() && !f.wet);
        b.accessible = Some(
            intact
                && daylight
                && path
                    .points
                    .windows(2)
                    .all(|p| open_path(g, p[0], p[1], None)),
        );
        if !intact {
            b.damage = b.damage.max(0.65);
        }
    }
}
