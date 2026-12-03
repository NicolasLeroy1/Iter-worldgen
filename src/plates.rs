//! Kinematic deformation around a finite, oriented contact between two crustal blocks.
use crate::grid::swap_sparse;
use crate::{
    grid::Grid,
    recipe::{Kind, Pass},
};

#[derive(Default)]
pub(crate) struct Motion {
    pub uplift: f64,
    pub subsidence: f64,
    pub shifted_cells: usize,
    pub projection: f64,
}

/// The supplied footprint already includes the artist's influence and protection masks.
/// Vertical rates describe local shortening or extension; area converts them to solid volume.
pub(crate) fn advance(
    g: &mut Grid,
    op: &Pass,
    weights: &[f32],
    cells: &[usize],
    tick: usize,
    accum_key: Option<&str>,
) -> Motion {
    if op.kind == Kind::Transform {
        return Motion {
            shifted_cells: shear(g, op, weights, tick, accum_key),
            ..Motion::default()
        };
    }
    let (ax, az) = op.axis();
    let [cx, cz] = g.local_point(op.x, op.z);
    let radius = op.radius as f32;
    let mut motion = Motion::default();
    let slip = |x: f32, z: f32| {
        let (dx, dz) = (x - cx, z - cz);
        let along = (ax * dx + az * dz) / radius;
        let across = (-az * dx + ax * dz) / radius;
        if op.kind == Kind::Fault {
            let across = across - 0.1 * (4. * along).sin();
            let front = -1. + 2. * (tick as f32 + 0.5) / op.cycles as f32;
            return (-7. * (along - front).powi(2) - 4. * across * across).exp()
                * (18. * across).tanh();
        }
        let arrival = 0.6 * along.abs() * op.cycles.saturating_sub(1) as f32;
        let active = (tick as f32 + 1. - arrival).clamp(0., 1.);
        let profile = match op.kind {
            Kind::Convergence => {
                0.82 * gaussian((across - 0.18) / 0.24) - 0.70 * gaussian((across + 0.15) / 0.10)
            }
            Kind::Rift => {
                0.32 * gaussian((across.abs() - 0.30) / 0.13) - 0.82 * gaussian(across / 0.18)
            }
            _ => unreachable!(),
        };
        active * profile
    };
    for &i in cells {
        use crate::voxel::{
            column,
            detail::{Column, Layers, Patch},
            surface::Cell,
        };
        let (x, z) = g.pos(i);
        let force = weights[i] * op.strength;
        let bounded = |requested: f32, lowest: f32| {
            if op.kind == Kind::Fault {
                requested
            } else {
                requested.max(-(lowest - g.floor).max(0.))
            }
        };
        if !column::detailed(g, i) {
            let lowest = g.caves[i].first().map_or(g.bed[i], |v| v[0]);
            let delta = g.translate_rock(i, bounded(force * slip(x, z), lowest));
            if op.kind == Kind::Fault {
                let new_low = g.caves[i].first().map_or(g.bed[i], |v| v[0]).min(g.bed[i]);
                if new_low < g.floor {
                    g.floor = (new_low - 20.).max(-32768.);
                }
            }
            motion.uplift += f64::from(delta.max(0.));
            motion.subsidence += f64::from((-delta).max(0.));
            continue;
        }
        let [ox, oz] = column::corner(g, i);
        let half = f64::from(g.pitch) * 0.5;
        let area = f64::from(g.pitch).powi(2);
        let mut integrated = 0.;
        let weight = crate::voxel::surface::brush_weight(g, i, op, weights[i], [cx, cz]);
        let layers = Cell::new(g, i, |rect| {
            let [u, v] = rect.center();
            let c = Column::at(g, i, ox + u, oz + v);
            let mut l = c.layers;
            let lowest = column::solid(g, i, &c)[0][1] as f32;
            let delta = f64::from(bounded(
                op.strength * weight(rect) * slip(x + (u - half) as f32, z + (v - half) as f32),
                lowest,
            ));
            let amount = delta * rect.area() / area;
            integrated += amount;
            motion.uplift += amount.max(0.);
            motion.subsidence += (-amount).max(0.);
            l.bed += delta;
            l.shift += delta;
            (l, delta)
        });
        let delta = g.translate_rock(i, layers.get(half, half).1 as f32);
        motion.projection += f64::from(delta) - integrated;
        let parent = Layers::parent(g, i);
        let offsets = layers.map(|&(mut l, _)| {
            l.shift -= f64::from(delta);
            l.difference(parent)
        });
        let axes = column::axes(g, i);
        let old_voids = g
            .detail
            .get(&i)
            .map_or_else(Vec::new, |p| p.old_voids.clone());
        let strata = g.detail.get(&i).and_then(|p| p.strata.clone());
        g.detail.insert(
            i,
            std::sync::Arc::new(Patch {
                axes,
                offsets,
                old_voids,
                strata,
            }),
        );
        if op.kind == Kind::Fault {
            let new_low = g.caves[i].first().map_or(g.bed[i], |v| v[0]).min(g.bed[i]);
            if new_low < g.floor {
                g.floor = (new_low - 20.).max(-32768.);
            }
        }
    }
    motion
}

fn gaussian(x: f32) -> f32 {
    (-x * x).exp()
}

/// Map strike-aligned integer lanes onto the raster. Each along/across pair has a
/// unique world cell, including on oblique faults. The longest step is one diagonal.
struct Lanes {
    cx: isize,
    cz: isize,
    east_major: bool,
    direction: isize,
    slope: f32,
}

impl Lanes {
    fn index(&self, g: &Grid, along: isize, across: isize) -> usize {
        let major = along * self.direction;
        let minor = (major as f32 * self.slope).round() as isize;
        let (x, z) = if self.east_major {
            (self.cx + major, self.cz + minor + self.direction * across)
        } else {
            (self.cx + minor - self.direction * across, self.cz + major)
        };
        if x < 0 || z < 0 || x >= g.width as isize || z >= g.height as isize {
            return usize::MAX;
        }
        z as usize * g.width + x as usize
    }

    fn ring(&self, g: &Grid, half_length: isize, lane: isize, out: &mut Vec<usize>) {
        out.clear();
        for along in -half_length..half_length {
            out.push(self.index(g, along, lane));
        }
        for across in (-lane + 1..=lane).rev() {
            out.push(self.index(g, half_length, across));
        }
        for along in (-half_length + 1..=half_length).rev() {
            out.push(self.index(g, along, -lane));
        }
        for across in -lane..lane {
            out.push(self.index(g, -half_length, across));
        }
    }
}

/// Apply opposing strike-slip motion in whole-cell increments. Return paths join
/// the two flanks at the fault tips so each moved parcel has a neighbouring source
/// and receiver. A protected cell pins its ribbon. No parcel jumps across an edge.
fn shear(
    g: &mut Grid,
    op: &Pass,
    weights: &[f32],
    tick: usize,
    accum_key: Option<&str>,
) -> usize {
    let (ax, az) = op.axis();
    let east_major = ax.abs() >= az.abs();
    let (major, minor) = if east_major { (ax, az) } else { (az, ax) };
    let [cx, cz] = g.local_point(op.x, op.z);
    let lanes = Lanes {
        cx: ((cx - g.origin[0]) / g.pitch).round() as isize,
        cz: ((cz - g.origin[1]) / g.pitch).round() as isize,
        east_major,
        direction: major.signum() as isize,
        slope: minor / major,
    };
    let edge = lanes
        .cx
        .min(g.width as isize - 1 - lanes.cx)
        .min(lanes.cz.min(g.height as isize - 1 - lanes.cz));
    if edge < 2 {
        return 0;
    }
    let radius = (op.radius as f32 / g.pitch).min(2. * edge as f32);
    let core_length = (0.42 * radius * major.abs()).round().max(1.) as isize;
    let max_lane = (0.23 * radius / major.abs()).round().max(1.) as isize;
    let stride_m = g.pitch / major.abs();
    let mut ring = Vec::new();
    let mut shifted = 0;
    let mut moved_settlements: std::collections::HashMap<usize, [f64; 2]> =
        std::collections::HashMap::new();
    let track_settlements = !g.settlements.centres.is_empty() || !g.props.is_empty();
    for lane in 1..=max_lane {
        lanes.ring(g, core_length + lane, lane, &mut ring);
        let weight = ring
            .iter()
            .map(|&i| weights.get(i).copied().unwrap_or(0.))
            .fold(1_f32, f32::min);
        let spread = 1. - (lane - 1) as f32 / max_lane as f32;
        let rate = op.strength * spread * weight / stride_m;
        // Finite rupture length bounds the cumulative offset of either block.
        let max_offset = (core_length as f32 * 0.5).max(1.);
        let steps = if let Some(prefix) = accum_key {
            let k = format!("{prefix}:{lane}");
            let prev = g.transform_accum.get(&k).copied().unwrap_or(0.);
            let next = (prev + f64::from(rate)).min(f64::from(max_offset));
            g.transform_accum.insert(k, next);
            next.floor() as usize - prev.floor() as usize
        } else {
            let steps_at = |t: usize| (t as f32 * rate).min(max_offset).floor() as usize;
            steps_at(tick + 1) - steps_at(tick)
        };
        if steps == 0 {
            continue;
        }
        if track_settlements {
            let n = ring.len();
            let shift = steps % n;
            for (k, &from) in ring.iter().enumerate() {
                let to = ring[(k + shift) % n];
                let (fx, fz) = g.pos(from);
                let (tx, tz) = g.pos(to);
                moved_settlements.insert(from, [f64::from(tx - fx), f64::from(tz - fz)]);
            }
        }
        // A right rotation moves each sample forward through adjacent ribbon cells.
        reverse_columns(g, &ring);
        reverse_columns(g, &ring[..steps]);
        reverse_columns(g, &ring[steps..]);
        shifted += ring.len() * steps;
    }
    if !moved_settlements.is_empty() {
        let [ox, oz] = g.world_origin(true);
        let pitch = f64::from(g.pitch);
        let (width, height) = (g.width as isize, g.height as isize);
        let cell_of = |x: f64, z: f64| -> Option<usize> {
            let col = ((x - ox) / pitch).floor() as isize;
            let row = ((z - oz) / pitch).floor() as isize;
            (col >= 0 && row >= 0 && col < width && row < height)
                .then(|| row as usize * width as usize + col as usize)
        };
        for c in &mut g.settlements.centres {
            if let Some([dx, dz]) = cell_of(c.x, c.z).and_then(|i| moved_settlements.get(&i)) {
                c.x += dx;
                c.z += dz;
            }
        }
        for s in &mut g.settlements.structures {
            if let Some([dx, dz]) = cell_of(s.x, s.z).and_then(|i| moved_settlements.get(&i)) {
                s.x += dx;
                s.z += dz;
            }
        }
        for r in &mut g.settlements.routes {
            for pt in &mut r.points {
                if let Some([dx, dz]) = cell_of(pt[0], pt[2]).and_then(|i| moved_settlements.get(&i))
                {
                    pt[0] += dx;
                    pt[2] += dz;
                }
            }
        }
        for p in &mut g.props {
            if let Some([dx, dz]) = cell_of(p.x, p.z).and_then(|i| moved_settlements.get(&i)) {
                p.x += dx;
                p.z += dz;
            }
        }
    }
    shifted
}

fn reverse_columns(g: &mut Grid, indices: &[usize]) {
    for (&a, &b) in indices
        .iter()
        .zip(indices.iter().rev())
        .take(indices.len() / 2)
    {
        if let Some(s) = &mut g.substrate {
            s.swap(a, b);
        }
        swap_sparse(&mut g.root_strain, a, b);
        swap_sparse(&mut g.refinement, a, b);
        swap_sparse(&mut g.fractures, a, b);
        swap_sparse(&mut g.dissolution, a, b);
        swap_sparse(&mut g.detail, a, b);
        g.pools.swap_columns(a, b);
        g.bed.swap(a, b);
        g.lava.swap(a, b);
        g.sediment.swap(a, b);
        g.ash.swap(a, b);
        g.snow.swap(a, b);
        g.water_table.swap(a, b);
        g.strata.swap(a, b);
        g.rock.swap(a, b);
        g.cohesion.swap(a, b);
        g.weathering.swap(a, b);
        g.ecology.swap_columns(a, b);
        g.minerals.swap_columns(a, b);
        g.roots.swap(a, b);
        g.mycelium.swap(a, b);
        g.caves.swap(a, b);
        g.displacement.swap(a, b);
        // original is a fixed map, while the reference used to dissolve a seam
        // (original + displacement) belongs to its moving column of rock.
        if !g.original.is_empty() {
            let reference_delta = g.original[b] - g.original[a];
            g.displacement[a] += reference_delta;
            g.displacement[b] -= reference_delta;
            if let Some(seam) = g.minerals.seams.get_mut(&a) {
                seam.level -= f64::from(reference_delta);
            }
            if let Some(seam) = g.minerals.seams.get_mut(&b) {
                seam.level += f64::from(reference_delta);
            }
            for (idx, sign) in [(a, -1.), (b, 1.)] {
                if let Some(patch) = g.detail.get_mut(&idx) {
                    if !patch.old_voids.is_empty() {
                        let mut updated = (**patch).clone();
                        let shift = sign * f64::from(reference_delta);
                        for v in &mut updated.old_voids {
                            v[0] += shift;
                            v[1] += shift;
                        }
                        *patch = std::sync::Arc::new(updated);
                    }
                }
            }
        }
    }
}
