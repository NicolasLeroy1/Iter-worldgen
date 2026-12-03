//! Root and mycelial fronts travel in metres through adjoining viable footprints.
use super::{Budget, Terrain};
use crate::{
    grid::Grid,
    recipe::{rectangle_average, smooth, Kind, Pass},
};
use std::{cmp::Reverse, collections::BinaryHeap, f32::consts::TAU};
// Distance to the nearest of a group of radial cords, measured along the arc.
fn cord_distance(angle: f32, count: f32, distance: f32) -> f32 {
    let sector = TAU / count;
    ((angle + sector * 0.5).rem_euclid(sector) - sector * 0.5).abs() * distance
}

fn profile(distance: f32, width: f32) -> f32 {
    1. - smooth(0., width, distance)
}

/// The shape sets local carrying capacity. A site still needs a living neighbour
/// in order to grow. Masks, available water and resistance can interrupt a cord.
fn network(kind: Kind, angle: f32, distance: f32, radius: f32, phase: f32) -> f32 {
    let r = distance / radius;
    let axes = if kind == Kind::Roots {
        4. + (phase * 0.5).floor()
    } else {
        7. + phase.floor()
    };
    if kind == Kind::Roots {
        let bend = 0.16 * ((5. * r + phase).sin() - phase.sin());
        let width = radius * (0.075 - 0.047 * r);
        let trunk = profile(distance, width.max(radius * 0.14));
        let main = profile(cord_distance(angle - bend, axes, distance), width);
        let fork = (r - 0.25).max(0.) * 0.72;
        let branch_distance = cord_distance(angle - bend - fork, axes, distance)
            .min(cord_distance(angle - bend + fork, axes, distance));
        let lateral = 0.48 * profile(branch_distance, width * 0.83);
        trunk.max((1. - 0.65 * r) * main.max(lateral))
    } else {
        let bend = 0.24 * ((8. * r + phase).sin() - phase.sin());
        let cord_width = radius * 0.034;
        let radial = profile(cord_distance(angle - bend, axes, distance), cord_width);
        // Joining bands bend between radial cords, producing a connected net.
        let band = 4.5 * r + 0.17 * r * (3. * angle + phase).sin();
        let band_distance = (band - band.round()).abs() * radius / 4.5;
        radial.max(0.7 * profile(band_distance, cord_width))
    }
}

impl Terrain {
    pub(super) fn tissue(
        &mut self,
        g: &Grid,
        op: &Pass,
        tick: usize,
        seed: u32,
        budget: &mut Budget,
    ) {
        let [cx, cz] = g.local_point(op.x, op.z);
        let half = g.pitch * 0.5;
        let col = ((cx - g.origin[0] + half) / g.pitch).floor() as isize;
        let row = ((cz - g.origin[1] + half) / g.pitch).floor() as isize;
        if col < 0 || row < 0 || col >= g.width as isize || row >= g.height as isize {
            return;
        }
        let base = row as usize * g.width + col as usize;
        let (x, z) = g.pos(base);
        let Some(base_cell) = &self.cells[base] else {
            return;
        };
        let source = *base_cell.get(f64::from(cx - x + half), f64::from(cz - z + half));
        let woody = matches!(op.kind, Kind::Roots | Kind::GiantTree);
        let kind = if woody { Kind::Roots } else { Kind::Mycelium };
        let plant = matches!(op.kind, Kind::GiantTree | Kind::GiantMushroom);
        let radial = op.radius as f32;
        let phase = Grid::variation_phase(seed);
        let (ax, az) = op.axis();
        let speed = (if woody { 20. } else { 30. }) * op.strength.sqrt();
        let mut capacity = vec![0.; self.sites.len()];
        let mut arrival = vec![f64::INFINITY; self.sites.len()];
        let mut front = BinaryHeap::new();
        for (i, s) in self.sites.iter().enumerate() {
            let (dx, dz) = (s.pos.x as f32 - cx, s.pos.y as f32 - cz);
            if s.weight <= 0. || dx.hypot(dz) > (tick + 1) as f32 * speed + half {
                continue;
            }
            let size = [
                (s.rect.x[1] - s.rect.x[0]) as f32,
                (s.rect.z[1] - s.rect.z[0]) as f32,
            ];
            let form = rectangle_average(size, radial * 0.016, |u, v| {
                let (x, z) = (dx + u, dz + v);
                network(
                    kind,
                    (ax * z - az * x).atan2(ax * x + az * z),
                    x.hypot(z),
                    radial,
                    phase,
                )
            });
            capacity[i] = s.weight
                * f64::from(
                    form * op.strength
                        * if plant {
                            0.6
                        } else if woody {
                            8.
                        } else {
                            3.
                        },
                );
            if capacity[i] > 0.
                && (i == source
                    || (if woody {
                        s.layers.roots
                    } else {
                        s.layers.mycelium
                    }) >= 0.002)
            {
                arrival[i] = 0.;
                front.push(Reverse((0_u64, i)));
            }
        }
        let neighbors = self.neighbors();
        while let Some(Reverse((key, i))) = front.pop() {
            let d = f64::from_bits(key);
            if d != arrival[i] {
                continue;
            }
            for &(j, f) in &neighbors[i] {
                let t = d + self.faces[f].distance / f64::from(speed);
                if capacity[j] > 0. && t < 1. && t < arrival[j] {
                    arrival[j] = t;
                    front.push(Reverse((t.to_bits(), j)));
                }
            }
        }
        for (i, s) in self.sites.iter_mut().enumerate() {
            if arrival[i] >= 1. {
                continue;
            }
            let [u, v] = s.rect.center();
            let water = (crate::water::surface_head(g, s.cell, u, v, s.layers.top())
                - s.layers.top())
            .clamp(0., 2.);
            let wet = (0.2 + 0.6 * s.rain + 0.25 * water).clamp(0.05, 1.);
            let hardness = s.hardness + (0.88 - s.hardness) * s.layers.lava.clamp(0., 1.);
            let compliance =
                (0.18 + 0.82 * (1. - hardness) + 0.16 * s.layers.sediment.min(1.)).min(1.);
            let uptake = (if woody { 0.22 } else { 0.32 }) * wet * compliance;
            let tissue = if woody {
                &mut s.layers.roots
            } else {
                &mut s.layers.mycelium
            };
            let heave =
                (capacity[i] - *tissue).max(0.) * (1. - (1. - uptake).powf(1. - arrival[i]));
            *tissue += heave;
            s.layers.bed += heave;
            s.layers.shift += heave;
            budget.heave += heave * s.rect.area();
        }
    }
}
