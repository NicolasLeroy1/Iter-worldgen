//! Dissolution integrates the rock actually present at both passage walls.
//! Local cuts retain their undeformed elevations across later uplift and shear.
use crate::{
    grid::Grid,
    recipe::Pass,
    voxel::{
        column,
        detail::{Column, Layers, Patch},
        surface::Cell,
    },
};
use std::sync::Arc;

fn merge(bands: &mut Vec<[f64; 2]>, mut interval: [f64; 2]) {
    let first = bands.partition_point(|b| b[1] < interval[0]);
    let mut end = first;
    while end < bands.len() && bands[end][0] <= interval[1] {
        interval[0] = interval[0].min(bands[end][0]);
        interval[1] = interval[1].max(bands[end][1]);
        end += 1;
    }
    bands.splice(first..end, [interval]);
}

pub(super) fn advance(
    g: &mut Grid,
    op: &Pass,
    cells: &[usize],
    weights: &[f32],
    seed: u32,
) -> (f64, f64) {
    let [cx, cz] = g.local_point(op.x, op.z);
    let r = op.radius as f32;
    let (ax, az) = op.axis();
    let phase = Grid::variation_phase(seed);
    let force = |x: f32, z: f32| {
        let (dx, dz) = (x - cx, z - cz);
        let along = (dx * ax + dz * az) / r;
        let across = (-dx * az + dz * ax) / r;
        (1. - ((across - 0.15 * (5. * along + phase).sin()) / 0.32).powi(2)).max(0.) * op.strength
    };
    let (mut dissolved, mut projection) = (0., 0.);
    for &i in cells {
        let (x, z) = g.pos(i);
        let mid = g.original[i] + g.displacement[i] - r * 0.12;
        if !column::detailed(g, i) {
            let hardness = g.cohesion[i] + (0.88 - g.cohesion[i]) * g.lava[i].clamp(0., 1.);
            let cut = force(x, z) * weights[i] * g.weathering[i] * (1.15 - hardness) * g.rain[i];
            dissolved += f64::from(g.dissolve_seam(i, mid, cut));
            continue;
        }
        let [ox, oz] = column::corner(g, i);
        let half = f64::from(g.pitch) * 0.5;
        let reference = g.rock_reference(i);
        let weight = crate::voxel::surface::brush_weight(g, i, op, weights[i], [cx, cz]);
        let mut removed = 0.;
        let records = Cell::new(g, i, |rect| {
            let [u, v] = rect.center();
            let c = Column::at(g, i, ox + u, oz + v);
            let mut l = c.layers;
            let mut cuts = g
                .dissolution
                .get(&i)
                .map_or_else(Vec::new, |f| f.get(u, v).clone());
            let centre = (f64::from(mid) + l.shift).min(l.bed);
            let spans = column::solid(g, i, &c);
            let gap = spans
                .windows(2)
                .find(|b| b[0][1] <= centre && centre <= b[1][0]);
            let (lo, hi) = gap.map_or((centre, centre), |b| (b[0][1], b[1][0]));
            let wall = |p| {
                let mat = c.material(g, i, p);
                let substrate = g.substrate.as_ref().filter(|_| mat > 0);
                let cohesion = substrate.map_or(g.cohesion[i], |s| s.cohesion(mat));
                let weather = substrate.map_or(g.weathering[i], |s| s.weathering(mat));
                f64::from((1.15 - cohesion) * weather)
            };
            let rate = f64::from(
                force(x + (u - half) as f32, z + (v - half) as f32) * weight(rect) * g.rain[i],
            );
            let low = (lo - rate * wall(lo.next_down())).max(f64::from(g.floor));
            let high = (hi + rate * wall(hi.next_up())).min(l.bed);
            if high > low {
                let cut: f64 = spans
                    .iter()
                    .map(|b| (high.min(b[1]) - low.max(b[0])).max(0.))
                    .sum();
                if cut > 0. {
                    let rest = |y| {
                        let y = y - l.shift;
                        g.root_strain.get(&i).map_or(y, |s| s.unwarp(y, reference)) - reference
                    };
                    merge(&mut cuts, [rest(low), rest(high)]);
                    let tissue = l.roots + l.mycelium;
                    let stripped = spans
                        .iter()
                        .map(|b| (high.min(b[1]) - low.max(b[0]).max(l.bed - tissue)).max(0.))
                        .sum();
                    l.detach_tissue(stripped);
                    if high >= l.bed {
                        l.bed = spans
                            .iter()
                            .rev()
                            .find_map(|b| (b[0] < low).then(|| low.min(b[1])))
                            .unwrap_or(low);
                    }
                    removed += cut * rect.area() / (4. * half * half);
                }
            }
            (l, cuts)
        });
        if removed == 0. {
            continue;
        }
        let before = f64::from(g.top(i)) - f64::from(g.void_thickness(i));
        let centre = records.get(half, half).0;
        let old = g.caves[i].clone();
        g.bed[i] = centre.bed as f32;
        g.roots[i] = centre.roots as f32;
        g.mycelium[i] = centre.mycelium as f32;
        let bed = g.bed[i];
        g.caves[i].retain(|v| v[1] <= bed);
        g.refresh_bed_material(i);
        let parent = Layers::parent(g, i);
        let mut old_voids = g
            .detail
            .get(&i)
            .map_or_else(Vec::new, |p| p.old_voids.clone());
        old_voids.extend(
            old.iter()
                .skip(g.caves[i].len())
                .map(|v| v.map(|y| f64::from(y - g.displacement[i]))),
        );
        let axes = column::axes(g, i);
        let strata = g.detail.get(&i).and_then(|p| p.strata.clone());
        g.detail.insert(
            i,
            Arc::new(Patch {
                axes,
                old_voids,
                offsets: records.map(|v| v.0.difference(parent)),
                strata,
            }),
        );
        g.dissolution
            .insert(i, Arc::new(records.map(|v| v.1.clone())));
        dissolved += removed;
        projection += f64::from(g.top(i)) - f64::from(g.void_thickness(i)) - before + removed;
    }
    (dissolved, projection)
}
