//! Finite-volume free surfaces on connected air intervals. Horizontal faces
//! are intersected once, including at a change of footprint or ceiling height.
use crate::{grid::Grid, voxel::column};
use std::ops::Range;

use crate::voxel::surface::{self, overlap, Cell, Rect};

#[derive(Clone, Copy)]
pub(crate) struct Pool {
    rect: Rect,
    floor: f64,
    ceiling: f64,
    volume: f64,
    ordinal: usize,
    count: usize,
}

impl Pool {
    fn capacity(self) -> f64 {
        (self.ceiling - self.floor) * self.rect.area()
    }
    fn head(self) -> f64 {
        self.floor + self.volume / self.rect.area()
    }
}

/// Only wet, spatially resolved compartments are retained in a checkpoint.
struct Stored {
    stacks: Cell<Range<usize>>,
    wet: Vec<Pool>,
}
#[derive(Clone, Default)]
pub(crate) struct WaterField {
    cells: std::collections::BTreeMap<usize, std::sync::Arc<Stored>>,
    pub active: bool,
}

impl WaterField {
    pub fn swap_columns(&mut self, a: usize, b: usize) {
        crate::grid::swap_sparse(&mut self.cells, a, b);
    }
    pub fn contains_water(&self) -> bool {
        !self.cells.is_empty()
    }
    pub fn cave_volume(&self) -> f64 {
        self.cells
            .values()
            .flat_map(|p| p.wet.iter())
            .filter(|p| p.ceiling.is_finite())
            .map(|p| p.volume)
            .sum()
    }
    /// Cell, local X/Z bounds, floor, free surface, and sky connection.
    pub fn survey(&self) -> Vec<f32> {
        self.cells
            .iter()
            .flat_map(|(&i, pools)| {
                pools.wet.iter().flat_map(move |p| {
                    [
                        i as f32,
                        p.rect.x[0] as f32,
                        p.rect.z[0] as f32,
                        p.rect.x[1] as f32,
                        p.rect.z[1] as f32,
                        p.floor as f32,
                        p.head().min(p.ceiling) as f32,
                        u8::from(p.ceiling.is_infinite()) as f32,
                    ]
                })
            })
            .collect()
    }
    pub fn at(
        &self,
        cell: usize,
        x: f64,
        z: f64,
    ) -> Option<impl Iterator<Item = (f64, f64, bool)> + '_> {
        let c = self.cells.get(&cell)?;
        let range = c.stacks.get(x, z).clone();
        Some(
            c.wet[range]
                .iter()
                .map(|p| (p.floor, p.head().min(p.ceiling), p.ceiling.is_infinite())),
        )
    }
}

struct Face {
    a: usize,
    b: usize,
    sill: f64,
    roof: f64,
    // Fraction of the two-pool equilibrium exchange in a half-time step.
    exchange_area: f64,
}

struct Mesh {
    cells: Vec<Option<Cell<Range<usize>>>>,
    pools: Vec<Pool>,
    faces: Vec<Face>,
}
impl Mesh {
    fn geometry_subset(g: &Grid, indices: &[usize]) -> Self {
        let mut pools = Vec::new();
        let mut cells = vec![None; g.bed.len()];
        for &i in indices {
            cells[i] = Some(Cell::new(g, i, |rect| {
                let first = pools.len();
                if !column::detailed(g, i) && g.caves[i].is_empty() {
                    pools.push(Pool {
                        rect,
                        floor: f64::from(g.top(i)),
                        ceiling: f64::INFINITY,
                        volume: 0.,
                        ordinal: 0,
                        count: 1,
                    });
                } else {
                    let [x, z] = rect.center();
                    let solid = column::spans(g, i, x, z);
                    for (j, band) in solid.iter().enumerate() {
                        pools.push(Pool {
                            rect,
                            floor: band[1],
                            ceiling: solid.get(j + 1).map_or(f64::INFINITY, |b| b[0]),
                            volume: 0.,
                            ordinal: j,
                            count: solid.len(),
                        });
                    }
                }
                first..pools.len()
            }));
        }
        Self {
            cells,
            pools,
            faces: Vec::new(),
        }
    }
    fn faces(
        &mut self,
        g: &Grid,
        indices: &[usize],
        permeable: impl Fn(&Grid, usize) -> bool,
        dt: f64,
    ) {
        surface::faces_subset(
            g,
            &self.cells,
            indices,
            |i| permeable(g, i),
            |a, b, axis, width| {
                connect(
                    &self.pools,
                    &mut self.faces,
                    a.clone(),
                    b.clone(),
                    axis,
                    width,
                    dt,
                )
            },
        );
    }

    // Redistribute only within the previous water's horizontal footprint.
    // Moving solid contacts displace water into the closest available chamber.
    fn restore(&mut self, g: &Grid, indices: &[usize]) {
        for &i in indices {
            let cell = self.cells[i].as_ref().unwrap();
            if let Some(old) = g.pools.cells.get(&i) {
                for wet in &old.wet {
                    cell.overlapping(wet.rect, f64::from(g.pitch), |range| {
                        let stack = &mut self.pools[range.clone()];
                        let r = stack[0].rect;
                        let area = overlap(wet.rect.x, r.x) * overlap(wet.rect.z, r.z);
                        let mut remaining = wet.volume * (area / wet.rect.area());
                        let spill_up = |stack: &mut [Pool], start: usize, mut excess: f64| {
                            for q in stack.iter_mut().skip(start) {
                                let room = (q.capacity() - q.volume).max(0.);
                                let put = excess.min(room);
                                q.volume += put;
                                excess -= put;
                                if excess <= 0. {
                                    break;
                                }
                            }
                            if excess > 0. {
                                stack.last_mut().unwrap().volume += excess;
                            }
                        };
                        if stack.len() == wet.count {
                            let p = &mut stack[wet.ordinal];
                            let room = (p.capacity() - p.volume).max(0.);
                            let put = remaining.min(room);
                            p.volume += put;
                            let excess = remaining - put;
                            if excess > 0. {
                                spill_up(stack, wet.ordinal + 1, excess);
                            }
                            return;
                        }
                        for p in stack.iter_mut() {
                            let amount = (overlap([wet.floor, wet.head()], [p.floor, p.ceiling])
                                * area)
                                .min(remaining)
                                .min((p.capacity() - p.volume).max(0.));
                            p.volume += amount;
                            remaining -= amount;
                        }
                        if remaining > 0. {
                            let nearest = stack
                                .iter()
                                .enumerate()
                                .min_by(|(_, a), (_, b)| {
                                    let gap = |p: &Pool| {
                                        (p.floor - wet.ceiling).max(wet.floor - p.ceiling).max(0.)
                                    };
                                    gap(a).total_cmp(&gap(b))
                                })
                                .unwrap()
                                .0;
                            spill_up(stack, nearest, remaining);
                        }
                    });
                }
            } else {
                supply(
                    cell,
                    &mut self.pools,
                    f64::from(g.water[i]) * f64::from(g.pitch).powi(2),
                );
            }
        }
    }

    fn store(&self, g: &mut Grid, indices: &[usize], full: bool) {
        let parent_area = f64::from(g.pitch).powi(2);
        if full {
            g.pools.cells.clear();
        }
        for &i in indices {
            let c = self.cells[i].as_ref().unwrap();
            match c {
                Cell::Flat(id) => {
                    g.water[i] = (self.pools[id.start].volume / parent_area) as f32;
                    if !full {
                        g.pools.cells.remove(&i);
                    }
                }
                Cell::Detailed(_) => {
                    let ranges = c.values();
                    let all = &self.pools[ranges[0].start..ranges.last().unwrap().end];
                    g.water[i] = (all
                        .iter()
                        .filter(|p| p.ceiling.is_infinite())
                        .map(|p| p.volume)
                        .sum::<f64>()
                        / parent_area) as f32;
                    if all.iter().any(|p| p.volume > 0.) {
                        let mut wet = Vec::new();
                        let stacks = c.map(|range| {
                            let first = wet.len();
                            wet.extend(
                                self.pools[range.clone()]
                                    .iter()
                                    .copied()
                                    .filter(|p| p.volume > 0.),
                            );
                            first..wet.len()
                        });
                        g.pools
                            .cells
                            .insert(i, std::sync::Arc::new(Stored { stacks, wet }));
                    } else if !full {
                        g.pools.cells.remove(&i);
                    }
                }
            }
        }
    }
}

fn connect(
    pools: &[Pool],
    faces: &mut Vec<Face>,
    a: Range<usize>,
    b: Range<usize>,
    axis: usize,
    width: f64,
    dt: f64,
) {
    let (mut i, mut j) = (a.start, b.start);
    while i < a.end && j < b.end {
        let (p, q) = (pools[i], pools[j]);
        let sill = p.floor.max(q.floor);
        let roof = p.ceiling.min(q.ceiling);
        if sill < roof && width > 0. {
            let length = |r: Rect| {
                if axis == 0 {
                    r.x[1] - r.x[0]
                } else {
                    r.z[1] - r.z[0]
                }
            };
            let distance = (length(p.rect) + length(q.rect)) * 0.5;
            let area = 1. / (1. / p.rect.area() + 1. / q.rect.area());
            let exchange_area =
                -area * (-super::DIFFUSIVITY * width * dt / (distance * area)).exp_m1();
            faces.push(Face {
                a: i,
                b: j,
                sill,
                roof,
                exchange_area,
            });
        }
        if p.ceiling <= q.ceiling {
            i += 1;
        }
        if q.ceiling <= p.ceiling {
            j += 1;
        }
    }
}

fn exchange(face: &Face, pools: &mut [Pool]) {
    let a = pools[face.a];
    let b = pools[face.b];
    let diff = a.head().max(face.sill) - b.head().max(face.sill);
    let (from, to) = if diff > 0. {
        (face.a, face.b)
    } else {
        (face.b, face.a)
    };
    let p = pools[from];
    let q = pools[to];
    let amount = (diff.abs().min(face.roof - face.sill) * face.exchange_area)
        .min(p.volume)
        .min((p.head() - face.sill).max(0.) * p.rect.area())
        .min((q.capacity() - q.volume).max(0.));
    pools[from].volume -= amount;
    pools[to].volume += amount;
}

// A regional flood source enters the lowest exposed terrain in its footprint.
// Tied floors receive the same added depth, independent of subdivision.
fn supply(cell: &Cell<Range<usize>>, pools: &mut [Pool], volume: f64) {
    if volume == 0. {
        return;
    }
    match cell {
        Cell::Flat(i) => pools[i.start].volume += volume,
        Cell::Detailed(_) => {
            let tops = || cell.values().iter().map(|r| r.end - 1);
            let lowest = tops().map(|i| pools[i].floor).fold(f64::INFINITY, f64::min);
            let area = tops()
                .filter(|&i| pools[i].floor == lowest)
                .map(|i| pools[i].rect.area())
                .sum::<f64>();
            for i in tops() {
                if pools[i].floor == lowest {
                    pools[i].volume += volume * (pools[i].rect.area() / area);
                }
            }
        }
    }
}

fn active_wet_region(g: &Grid, source: &[f32]) -> (Vec<usize>, bool) {
    let n = g.bed.len();
    if !source.is_empty() {
        return ((0..n).collect(), true);
    }
    let (mut min_c, mut max_c, mut min_r, mut max_r) = (usize::MAX, 0, usize::MAX, 0);
    let mut any = false;
    for i in 0..n {
        if g.water[i] > 0. || g.pools.cells.contains_key(&i) {
            let (c, r) = (i % g.width, i / g.width);
            min_c = min_c.min(c);
            max_c = max_c.max(c);
            min_r = min_r.min(r);
            max_r = max_r.max(r);
            any = true;
        }
    }
    if !any {
        return (Vec::new(), false);
    }
    let pad = 4usize;
    let c0 = min_c.saturating_sub(pad);
    let c1 = (max_c + pad + 1).min(g.width);
    let r0 = min_r.saturating_sub(pad);
    let r1 = (max_r + pad + 1).min(g.height);
    let count = (c1 - c0) * (r1 - r0);
    if count * 2 >= n {
        return ((0..n).collect(), true);
    }
    let mut indices = Vec::with_capacity(count);
    for r in r0..r1 {
        for c in c0..c1 {
            indices.push(r * g.width + c);
        }
    }
    (indices, false)
}

pub(super) fn advance(
    g: &mut Grid,
    source: &[f32],
    ticks: usize,
    permeable: impl Fn(&Grid, usize) -> bool,
) {
    let (indices, full) = active_wet_region(g, source);
    if indices.is_empty() {
        return;
    }
    let mut mesh = Mesh::geometry_subset(g, &indices);
    mesh.restore(g, &indices);
    let (steps, _) = super::timestep(g.pitch);
    let dt = 1. / steps as f64;
    mesh.faces(g, &indices, permeable, dt * 0.5);
    let area = f64::from(g.pitch).powi(2);
    for _ in 0..ticks * steps {
        if !source.is_empty() {
            for (i, &depth) in source.iter().enumerate() {
                if depth != 0. {
                    supply(
                        mesh.cells[i].as_ref().unwrap(),
                        &mut mesh.pools,
                        f64::from(depth) * area * dt,
                    );
                }
            }
        }
        for f in &mesh.faces {
            exchange(f, &mut mesh.pools);
        }
        for f in mesh.faces.iter().rev() {
            exchange(f, &mut mesh.pools);
        }
    }
    mesh.store(g, &indices, full);
}

pub(crate) fn remap(g: &mut Grid) {
    if g.pools.contains_water() {
        let indices: Vec<usize> = (0..g.bed.len()).collect();
        let mut mesh = Mesh::geometry_subset(g, &indices);
        mesh.restore(g, &indices);
        mesh.store(g, &indices, true);
    }
}

pub(crate) fn seed(g: &mut Grid) {
    let Some(s) = &g.substrate else { return };
    if !s.has_water() {
        return;
    }
    let indices: Vec<usize> = (0..g.bed.len()).collect();
    let mut mesh = Mesh::geometry_subset(g, &indices);
    for (i, c) in mesh.cells.iter().enumerate() {
        let Some(c @ Cell::Detailed(_)) = c else {
            continue;
        };
        if !s.touches(i) {
            continue;
        }
        let corner = column::corner(g, i);
        for range in c.values() {
            let stack = &mut mesh.pools[range.clone()];
            let r = stack[0].rect;
            let x = corner[0] + (r.x[0] + r.x[1]) * 0.5;
            let z = corner[1] + (r.z[0] + r.z[1]) * 0.5;
            for interval in s.initial_water(i, x, z) {
                for p in stack.iter_mut() {
                    p.volume += overlap(interval, [p.floor, p.ceiling]) * r.area();
                }
            }
        }
    }
    mesh.store(g, &indices, true);
    g.pools.active = g.pools.contains_water();
}
