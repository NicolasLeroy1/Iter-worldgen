//! Embedded roots and mycelial cords expand and push the overlying column upward.
use crate::{
    grid::Grid,
    recipe::{smooth, Kind, Pass},
};
use std::f32::consts::TAU;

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
fn network(kind: Kind, angle: f32, distance: f32, radius: f32, pitch: f32, phase: f32) -> f32 {
    let r = distance / radius;
    let width = pitch * 1.15;
    if kind == Kind::Roots {
        let bend = 0.16 * ((5. * r + phase).sin() - phase.sin());
        let width = width.max(radius * (0.075 - 0.047 * r));
        let trunk = profile(distance, width.max(radius * 0.14));
        let main = profile(cord_distance(angle - bend, 5., distance), width);
        let fork = (r - 0.25).max(0.) * 0.72;
        let branch_distance = cord_distance(angle - bend - fork, 5., distance).min(cord_distance(
            angle - bend + fork,
            5.,
            distance,
        ));
        let lateral = 0.48 * profile(branch_distance, width * 0.83);
        trunk.max((1. - 0.65 * r) * main.max(lateral))
    } else {
        let bend = 0.24 * ((8. * r + phase).sin() - phase.sin());
        let cord_width = width.max(radius * 0.034);
        let radial = profile(cord_distance(angle - bend, 9., distance), cord_width);
        // Joining bands bend between radial cords, producing a connected net.
        let band = 4.5 * r + 0.17 * r * (3. * angle + phase).sin();
        let band_distance = (band - band.round()).abs() * radius / 4.5;
        radial.max(0.7 * profile(band_distance, cord_width))
    }
}

struct Site {
    cell: usize,
    distance: f32,
    capacity: f32,
    uptake: f32,
}

pub(crate) fn advance(
    g: &mut Grid,
    op: &Pass,
    cells: &[usize],
    weights: &[f32],
    tick: usize,
    seed: u32,
) -> f64 {
    let col = ((op.x as f32 - g.origin[0]) / g.pitch).round() as isize;
    let row = ((op.z as f32 - g.origin[1]) / g.pitch).round() as isize;
    if col < 0 || row < 0 || col as usize >= g.width || row as usize >= g.height {
        return 0.;
    }
    let source = row as usize * g.width + col as usize;
    if !g.active[source] || weights[source] <= 0. {
        return 0.;
    }

    let radial = op.radius as f32;
    let phase = Grid::variation_phase(seed);
    let (ax, az) = op.axis();
    let woody = op.kind == Kind::Roots;
    let tip_speed = (if woody { 20. } else { 30. }) * op.strength.sqrt(); // m per cycle
    let steps = ((tip_speed / g.pitch).ceil() as usize).clamp(1, 24);
    let reach = |time: f32| time * tip_speed + g.pitch * 0.72;
    let mut sites = Vec::new();
    for &i in cells {
        let (x, z) = g.pos(i);
        let (dx, dz) = (x - op.x as f32, z - op.z as f32);
        let distance = dx.hypot(dz);
        if distance > reach((tick + 1) as f32) {
            continue;
        }
        let angle = (ax * dz - az * dx).atan2(ax * dx + az * dz);
        let form = network(op.kind, angle, distance, radial, g.pitch, phase);
        if form <= 0. {
            continue;
        }
        let dampness = (0.20 + 0.60 * g.rain[i] + 0.25 * g.water[i].min(2.)).clamp(0.05, 1.);
        let hardness = g.cohesion[i] + (0.88 - g.cohesion[i]) * g.lava[i].clamp(0., 1.);
        let compliance = (0.18 + 0.82 * (1. - hardness) + 0.16 * g.sediment[i].min(1.)).min(1.);
        let capacity = (if woody { 8. } else { 3. }) * op.strength * weights[i] * form;
        let uptake = (if woody { 0.22 } else { 0.32 }) * dampness * compliance;
        // Splitting the time step keeps mature-site thickening independent of cell pitch.
        sites.push(Site {
            cell: i,
            distance,
            capacity,
            uptake: 1. - (1. - uptake).powf(1. / steps as f32),
        });
    }

    let mut changes = Vec::with_capacity(sites.len());
    let mut uplift = 0.;
    for step in 1..=steps {
        let front = reach(tick as f32 + step as f32 / steps as f32);
        let tissue = if woody { &g.roots } else { &g.mycelium };
        for site in &sites {
            let i = site.cell;
            if site.distance > front || tissue[i] >= site.capacity {
                continue;
            }
            // Gather from the previous substep, then commit all columns together.
            // A protected cell cannot act as the bridge between two colonies.
            let colonized = i == source
                || tissue[i] > 0.
                || [
                    (-1, 0),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                    (-1, -1),
                    (-1, 1),
                    (1, -1),
                    (1, 1),
                ]
                .into_iter()
                .filter_map(|(dx, dz)| g.offset(i, dx, dz))
                .any(|k| weights[k] > 0. && tissue[k] >= 0.002);
            if colonized {
                changes.push((i, (site.capacity - tissue[i]) * site.uptake));
            }
        }
        for (i, increase) in changes.drain(..) {
            let before = g.bed[i];
            g.bed[i] += increase;
            let heave = g.bed[i] - before;
            if woody {
                g.roots[i] += heave;
            } else {
                g.mycelium[i] += heave;
            }
            g.displacement[i] += heave;
            for interval in &mut g.caves[i] {
                interval[0] += heave;
                interval[1] += heave;
            }
            uplift += f64::from(heave);
        }
    }
    uplift
}
