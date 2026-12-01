//! Kinematic deformation around a finite, oriented contact between two crustal blocks.
use crate::{
    grid::Grid,
    recipe::{Kind, Pass},
};

#[derive(Default)]
pub(crate) struct Motion {
    pub uplift: f64,
    pub subsidence: f64,
    pub shifted_cells: usize,
}

/// The supplied footprint already includes the artist's influence and protection masks.
/// Vertical rates describe local shortening or extension; area converts them to solid volume.
pub(crate) fn advance(
    g: &mut Grid,
    op: &Pass,
    weights: &[f32],
    cells: &[usize],
    tick: usize,
) -> Motion {
    if op.kind == Kind::Transform {
        return Motion {
            shifted_cells: shear(g, op, weights, tick),
            ..Motion::default()
        };
    }
    let (ax, az) = op.axis();
    let radius = op.radius as f32;
    let mut motion = Motion::default();
    for &i in cells {
        let (x, z) = g.pos(i);
        let (dx, dz) = (x - op.x as f32, z - op.z as f32);
        let along = (ax * dx + az * dz) / radius;
        let across = (-az * dx + ax * dz) / radius;
        // Deformation starts at the centre, then propagates towards the tips.
        let arrival = 0.6 * along.abs() * op.cycles.saturating_sub(1) as f32;
        let active = (tick as f32 + 1. - arrival).clamp(0., 1.);
        let profile = match op.kind {
            Kind::Convergence => {
                // Uplift on the overriding block, with a narrower trench on the other side.
                0.82 * gaussian((across - 0.18) / 0.24) - 0.70 * gaussian((across + 0.15) / 0.10)
            }
            Kind::Rift => {
                // A downthrown graben between two uplifted rift shoulders.
                0.32 * gaussian((across.abs() - 0.30) / 0.13) - 0.82 * gaussian(across / 0.18)
            }
            _ => unreachable!("not a plate-boundary process"),
        };
        let requested = weights[i] * op.strength * profile * active;
        let lowest = g.caves[i].first().map_or(g.bed[i], |interval| interval[0]);
        let translation = requested.max(-(lowest - g.floor).max(0.));
        let previous = g.bed[i];
        g.bed[i] += translation;
        let applied = g.bed[i] - previous;
        g.displacement[i] += applied;
        for interval in &mut g.caves[i] {
            interval[0] += applied;
            interval[1] += applied;
        }
        motion.uplift += f64::from(applied.max(0.));
        motion.subsidence += f64::from((-applied).max(0.));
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
fn shear(g: &mut Grid, op: &Pass, weights: &[f32], tick: usize) -> usize {
    let (ax, az) = op.axis();
    let east_major = ax.abs() >= az.abs();
    let (major, minor) = if east_major { (ax, az) } else { (az, ax) };
    let lanes = Lanes {
        cx: ((op.x as f32 - g.origin[0]) / g.pitch).round() as isize,
        cz: ((op.z as f32 - g.origin[1]) / g.pitch).round() as isize,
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
        let steps_at = |t: usize| (t as f32 * rate).min(max_offset).floor() as usize;
        let steps = steps_at(tick + 1) - steps_at(tick);
        if steps == 0 {
            continue;
        }
        // A right rotation moves each sample forward through adjacent ribbon cells.
        reverse_columns(g, &ring);
        reverse_columns(g, &ring[..steps]);
        reverse_columns(g, &ring[steps..]);
        shifted += ring.len() * steps;
    }
    shifted
}

fn reverse_columns(g: &mut Grid, indices: &[usize]) {
    for (&a, &b) in indices
        .iter()
        .zip(indices.iter().rev())
        .take(indices.len() / 2)
    {
        g.bed.swap(a, b);
        g.lava.swap(a, b);
        g.sediment.swap(a, b);
        g.ash.swap(a, b);
        g.rock.swap(a, b);
        g.cohesion.swap(a, b);
        g.weathering.swap(a, b);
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
        }
    }
}
