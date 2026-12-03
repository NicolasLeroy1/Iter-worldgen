//! Horizontal control volumes induced by the volumetric material contacts.
//! Each shared face is visited once, even when its two sides refine differently.
use super::column;
use crate::grid::Grid;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: [f64; 2],
    pub z: [f64; 2],
}
pub(crate) fn overlap(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[1].min(b[1]) - a[0].max(b[0])).max(0.)
}
impl Rect {
    pub fn area(self) -> f64 {
        (self.x[1] - self.x[0]) * (self.z[1] - self.z[0])
    }
    pub fn size(self) -> [f32; 2] {
        [
            (self.x[1] - self.x[0]) as f32,
            (self.z[1] - self.z[0]) as f32,
        ]
    }
    pub fn center(self) -> [f64; 2] {
        [(self.x[0] + self.x[1]) * 0.5, (self.z[0] + self.z[1]) * 0.5]
    }
}

/// Regional weights already contain the painted influence. Recover that factor
/// once per parent and integrate the brush shape on each of its actual faces.
pub(crate) fn brush_weight<'a>(
    g: &Grid,
    i: usize,
    op: &'a crate::recipe::Pass,
    regional: f32,
    centre: [f32; 2],
) -> impl Fn(Rect) -> f32 + 'a {
    let (x, z) = g.pos(i);
    let offset = [x - centre[0], z - centre[1]];
    let pitch = g.pitch;
    let scale = (regional > 0. && column::detailed(g, i)).then(|| {
        let mean = op.footprint(offset, [pitch; 2]);
        if mean > 0. {
            regional / mean
        } else {
            0.
        }
    });
    move |rect| match scale {
        None => regional,
        Some(scale) => {
            let [u, v] = rect.center();
            op.footprint(
                [
                    offset[0] + (u - f64::from(pitch) * 0.5) as f32,
                    offset[1] + (v - f64::from(pitch) * 0.5) as f32,
                ],
                rect.size(),
            ) * scale
        }
    }
}

#[derive(Clone)]
struct Row {
    xs: std::sync::Arc<[f64]>,
    start: usize,
}
#[derive(Clone)]
pub(crate) struct Layout<T> {
    zs: Vec<f64>,
    rows: Vec<Row>,
    values: Vec<T>,
}
#[derive(Clone)]
pub(crate) enum Cell<T> {
    Flat(T),
    Detailed(Layout<T>),
}

impl<T> Cell<T> {
    pub fn new(g: &Grid, i: usize, mut make: impl FnMut(Rect) -> T) -> Self {
        let span = [0., f64::from(g.pitch)];
        if !column::detailed(g, i) && g.caves[i].is_empty() {
            return Self::Flat(make(Rect { x: span, z: span }));
        }
        let (zs, rows) = column::strips(g, i);
        Self::from_strips(zs, rows, make)
    }
    pub fn from_strips(zs: Vec<f64>, rows: Vec<Vec<f64>>, mut make: impl FnMut(Rect) -> T) -> Self {
        let mut values = Vec::new();
        let rows = rows
            .into_iter()
            .zip(zs.windows(2))
            .map(|(xs, z)| {
                let start = values.len();
                for x in xs.windows(2) {
                    values.push(make(Rect {
                        x: [x[0], x[1]],
                        z: [z[0], z[1]],
                    }));
                }
                Row {
                    xs: xs.into(),
                    start,
                }
            })
            .collect();
        Self::Detailed(Layout { zs, rows, values })
    }
    pub fn values_mut(&mut self) -> &mut [T] {
        match self {
            Self::Flat(v) => std::slice::from_mut(v),
            Self::Detailed(p) => &mut p.values,
        }
    }
    pub fn get(&self, x: f64, z: f64) -> &T {
        let bin = |cuts: &[f64], p| {
            cuts.partition_point(|v| *v <= p)
                .saturating_sub(1)
                .min(cuts.len() - 2)
        };
        match self {
            Self::Flat(v) => v,
            Self::Detailed(p) => {
                let row = &p.rows[bin(&p.zs, z)];
                &p.values[row.start + bin(&row.xs, x)]
            }
        }
    }
    pub fn map<U>(&self, mut f: impl FnMut(&T) -> U) -> Cell<U> {
        match self {
            Self::Flat(v) => Cell::Flat(f(v)),
            Self::Detailed(p) => Cell::Detailed(Layout {
                zs: p.zs.clone(),
                rows: p.rows.clone(),
                values: p.values.iter().map(f).collect(),
            }),
        }
    }
    pub fn x_planes(&self, z: f64) -> &[f64] {
        match self {
            Self::Flat(_) => &[],
            Self::Detailed(p) => {
                let k =
                    p.zs.partition_point(|v| *v <= z)
                        .saturating_sub(1)
                        .min(p.rows.len() - 1);
                &p.rows[k].xs
            }
        }
    }
    pub fn values(&self) -> &[T] {
        match self {
            Self::Flat(v) => std::slice::from_ref(v),
            Self::Detailed(p) => &p.values,
        }
    }
    fn zs<'a>(&'a self, flat: &'a [f64; 2]) -> &'a [f64] {
        match self {
            Self::Flat(_) => flat,
            Self::Detailed(p) => &p.zs,
        }
    }
    fn row<'a>(&'a self, z: usize, flat: &'a [f64; 2]) -> (&'a [f64], &'a [T]) {
        match self {
            Self::Flat(v) => (flat, std::slice::from_ref(v)),
            Self::Detailed(p) => {
                let row = &p.rows[z];
                (&row.xs, &p.values[row.start..row.start + row.xs.len() - 1])
            }
        }
    }
    pub fn overlapping(&self, rect: Rect, pitch: f64, mut visit: impl FnMut(&T)) {
        let flat = [0., pitch];
        let range = |cuts: &[f64], bounds: [f64; 2], limit: usize| -> Range<usize> {
            let start = cuts
                .partition_point(|v| *v <= bounds[0])
                .saturating_sub(1)
                .min(limit);
            let end = cuts.partition_point(|v| *v < bounds[1]).min(limit);
            start..end.max(start)
        };
        let z_cuts = self.zs(&flat);
        for z in range(z_cuts, rect.z, z_cuts.len().saturating_sub(1)) {
            let (xs, vals) = self.row(z, &flat);
            for v in &vals[range(xs, rect.x, vals.len())] {
                visit(v);
            }
        }
    }
}

fn intersect(a: &[f64], b: &[f64], mut face: impl FnMut(usize, usize, f64)) {
    let (mut i, mut j) = (0, 0);
    while i + 1 < a.len() && j + 1 < b.len() {
        let width = a[i + 1].min(b[j + 1]) - a[i].max(b[j]);
        if width > 0. {
            face(i, j, width);
        }
        let (u, v) = (a[i + 1], b[j + 1]);
        if u <= v {
            i += 1;
        }
        if v <= u {
            j += 1;
        }
    }
}

pub(crate) fn faces_subset<T>(
    g: &Grid,
    cells: &[Option<Cell<T>>],
    indices: &[usize],
    active: impl Fn(usize) -> bool,
    mut visit: impl FnMut(&T, &T, usize, f64),
) {
    let flat = [0., f64::from(g.pitch)];
    for &i in indices {
        let Some(c) = &cells[i] else {
            continue;
        };
        if !active(i) {
            continue;
        }
        let zs = c.zs(&flat);
        for z in 0..zs.len() - 1 {
            let (xs, values) = c.row(z, &flat);
            for v in values.windows(2) {
                visit(&v[0], &v[1], 0, zs[z + 1] - zs[z]);
            }
            if z > 0 {
                let (cuts, above) = c.row(z - 1, &flat);
                intersect(cuts, xs, |a, b, w| visit(&above[a], &values[b], 1, w));
            }
        }
        if let Some(k) = g.offset(i, 1, 0).filter(|&k| cells[k].is_some() && active(k)) {
            let east = cells[k].as_ref().unwrap();
            intersect(zs, east.zs(&flat), |a, b, w| {
                visit(
                    c.row(a, &flat).1.last().unwrap(),
                    &east.row(b, &flat).1[0],
                    0,
                    w,
                )
            });
        }
        if let Some(k) = g.offset(i, 0, 1).filter(|&k| cells[k].is_some() && active(k)) {
            let (s, v) = c.row(zs.len() - 2, &flat);
            let (t, u) = cells[k].as_ref().unwrap().row(0, &flat);
            intersect(s, t, |a, b, w| visit(&v[a], &u[b], 1, w));
        }
    }
}
