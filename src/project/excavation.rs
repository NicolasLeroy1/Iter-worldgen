use super::check_cancellation;
use crate::{
    grid::Grid,
    recipe::{smooth, WORLD_LIMIT},
    voxel::{
        column,
        detail::{Column, Layers, Patch},
    },
};
use glam::{DVec2, Vec2};
use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct Tool {
    #[serde(default)]
    pub muted: bool,
    #[serde(default = "one")]
    pub duration: usize,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub z: f64,
    #[serde(default)]
    pub bearing: f32,
    #[serde(default)]
    pub length: f32,
    #[serde(default)]
    pub path: Option<Vec<[f64; 2]>>,
    pub radius: f32,
    pub resolution_m: Option<f32>,
    pub depth: f32,
}

fn one() -> usize {
    1
}

struct Segment {
    start: Vec2,
    direction: Vec2,
    length: f32,
    offset: f32,
}

struct Cell {
    index: usize,
    influence: f32,
}

pub(crate) struct Excavation {
    pub muted: bool,
    pub duration: usize,
    footprint: Vec<Cell>,
    start: Vec2,
    segments: Vec<Segment>,
    length: f32,
    radius: f32,
    spacing: f32,
    depth: f32,
    minimum: Vec2,
    maximum: Vec2,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Spoil {
    pub rock: f64,
    pub lava: f64,
    pub sediment: f64,
    pub ash: f64,
    pub solid_delta: f64,
    pub parent_delta: f64,
    pub sample_pitch: f32,
}

impl Spoil {
    pub fn add(&mut self, other: Self) {
        self.rock += other.rock;
        self.lava += other.lava;
        self.sediment += other.sediment;
        self.ash += other.ash;
        self.solid_delta += other.solid_delta;
        self.parent_delta += other.parent_delta;
        if other.sample_pitch > 0.
            && (self.sample_pitch == 0. || other.sample_pitch < self.sample_pitch)
        {
            self.sample_pitch = other.sample_pitch;
        }
    }
}

impl Tool {
    pub fn prepare(
        self,
        grid: &Grid,
        influence: Option<&[u8]>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Excavation, String> {
        if !(1..=256).contains(&self.duration)
            || self
                .resolution_m
                .is_some_and(|p| !(0.001..=64.).contains(&p))
            || !(0.5..=1600.).contains(&self.radius)
            || !(0.01..=2048.).contains(&self.depth)
            || !(0. ..=32768.).contains(&self.length)
            || !(0. ..360.).contains(&self.bearing)
        {
            return Err("Invalid excavation duration, radius, depth, length or bearing".into());
        }
        let angle = f64::from(self.bearing).to_radians();
        let start = DVec2::new(self.x, self.z);
        let points: Vec<_> = match self.path {
            Some(path) => path.into_iter().map(DVec2::from).collect(),
            None => vec![
                start,
                start + f64::from(self.length) * DVec2::new(angle.sin(), -angle.cos()),
            ],
        };
        if !(1..=32).contains(&points.len())
            || points.iter().any(|point| {
                point
                    .to_array()
                    .iter()
                    .any(|value| !value.is_finite() || value.abs() > f64::from(WORLD_LIMIT))
            })
        {
            return Err("Excavation needs 1–32 valid path points in world metres".into());
        }
        let points: Vec<Vec2> = points
            .into_iter()
            .map(|p| grid.local_point(p.x, p.y).into())
            .collect();
        let minimum = points.iter().copied().reduce(Vec2::min).unwrap() - self.radius;
        let maximum = points.iter().copied().reduce(Vec2::max).unwrap() + self.radius;
        let mut length = 0.;
        let mut segments = Vec::new();
        for pair in points.windows(2) {
            let delta = pair[1] - pair[0];
            let distance = delta.length();
            if distance > 0. {
                segments.push(Segment {
                    start: pair[0],
                    direction: delta / distance,
                    length: distance,
                    offset: length,
                });
                length += distance;
            }
        }
        let mut tool = Excavation {
            muted: self.muted,
            duration: self.duration,
            footprint: Vec::new(),
            start: points[0],
            segments,
            length,
            radius: self.radius,
            spacing: self.resolution_m.unwrap_or(self.radius / 8.),
            depth: self.depth,
            minimum,
            maximum,
        };
        if tool.muted {
            return Ok(tool);
        }
        let half = grid.pitch / 2.;
        let mut leaves = 0;
        for i in 0..grid.bed.len() {
            if i % 4096 == 0 {
                check_cancellation(cancelled)?;
            }
            let weight = influence.map_or(1., |mask| f32::from(mask[i]) / 255.);
            let point = Vec2::from(grid.pos(i));
            if grid.active[i]
                && weight > 0.
                && point.cmpge(minimum - half).all()
                && point.cmple(maximum + half).all()
                && tool.nearest(point).0 <= self.radius + half * std::f32::consts::SQRT_2
            {
                if tool.spacing < grid.pitch || column::detailed(grid, i) {
                    tool.partition(grid, i, &mut leaves)?;
                }
                tool.footprint.push(Cell {
                    index: i,
                    influence: weight,
                });
            }
        }
        Ok(tool)
    }
}

impl Excavation {
    fn nearest(&self, point: Vec2) -> (f32, f32) {
        let (mut closest, mut along) = (point.distance_squared(self.start), 0.);
        for segment in &self.segments {
            let offset = (point - segment.start)
                .dot(segment.direction)
                .clamp(0., segment.length);
            let d = point.distance_squared(segment.start + offset * segment.direction);
            if d < closest {
                closest = d;
                along = segment.offset + offset;
            }
        }
        (closest.sqrt(), along)
    }

    fn demand(&self, point: Vec2, tick: usize, influence: f32) -> f32 {
        let (distance, along) = self.nearest(point);
        let edge = 1. - smooth(0.55, 1., distance / self.radius);
        let fraction = if self.length == 0. {
            1. / self.duration as f32
        } else {
            let t = tick as f32 - along / self.length * (self.duration - 1) as f32;
            (t + 1.).clamp(0., 1.) - t.clamp(0., 1.)
        };
        self.depth * influence * edge * fraction
    }

    fn partition(
        &self,
        g: &Grid,
        i: usize,
        leaves: &mut usize,
    ) -> Result<(Vec<f64>, Vec<Vec<f64>>), String> {
        let pitch = f64::from(g.pitch);
        let local = Vec2::from(g.pos(i)) - g.pitch / 2.;
        let n = (g.pitch / self.spacing).ceil().max(1.) as usize;
        let step = pitch / n.next_power_of_two() as f64;
        let bounds = |k: usize| {
            [
                f64::from(self.minimum[k] - local[k]).clamp(0., pitch),
                f64::from(self.maximum[k] - local[k]).clamp(0., pitch),
            ]
        };
        let cuts = |[lo, hi]: [f64; 2]| {
            ((lo / step).floor() as usize..=(hi / step).ceil() as usize)
                .map(|j| (j as f64 * step).clamp(0., pitch))
        };
        let [_, mut zs] = column::axes(g, i);
        let z_bounds = bounds(1);
        zs.extend(cuts(z_bounds));
        column::sorted(&mut zs);
        let xs: Vec<_> = cuts(bounds(0)).collect();
        let mut rows = Vec::with_capacity(zs.len() - 1);
        for z in zs.windows(2) {
            let mut row = column::row(g, i, (z[0] + z[1]) * 0.5);
            if z[1] > z_bounds[0] && z[0] < z_bounds[1] {
                row.extend_from_slice(&xs);
                column::sorted(&mut row);
            }
            *leaves += row.len() - 1;
            if *leaves > 1_048_576 {
                return Err("Excavation exceeds one million local subcolumns. Increase resolution_m or shorten the path.".into());
            }
            rows.push(row);
        }
        Ok((zs, rows))
    }

    fn refine(
        &self,
        g: &Grid,
        cell: &Cell,
        tick: usize,
        leaves: &mut usize,
    ) -> Result<Option<(Patch, Spoil)>, String> {
        let i = cell.index;
        let (zs, rows) = self.partition(g, i, leaves)?;
        let mut xs: Vec<_> = rows.iter().flatten().copied().collect();
        column::sorted(&mut xs);
        let axes = [xs, zs.clone()];
        let pitch = f64::from(g.pitch);
        let [ox, oz] = column::corner(g, i);
        let local = Vec2::from(g.pos(i)) - g.pitch / 2.;
        let mut spoil = Spoil {
            sample_pitch: g.pitch
                / ((g.pitch / self.spacing).ceil().max(1.) as usize).next_power_of_two() as f32,
            ..Spoil::default()
        };
        let has_strata = g.detail.get(&i).is_some_and(|p| p.strata.is_some())
            || !g.strata[i].is_empty();
        let mut collected_strata = if has_strata { Some(Vec::new()) } else { None };
        let offsets = crate::voxel::surface::Cell::from_strips(zs, rows, |rect| {
            let [mx, mz] = rect.center();
            let ray = Column::at(g, i, ox + mx, oz + mz);
            let mut layers = ray.layers;
            let mut strata = ray.strata.clone();
            let demand = f64::from(self.demand(
                local + Vec2::new(mx as f32, mz as f32),
                tick,
                cell.influence,
            ));
            if demand > 0. {
                let area = rect.area() / (pitch * pitch);
                let (sediment, ash, lava) = if !strata.is_empty() {
                    let [sed, ash, sand, lava] =
                        crate::voxel::detail::strip_strata(&mut strata, demand, None);
                    layers.sediment = (layers.sediment - sed).max(0.);
                    layers.ash = (layers.ash - ash).max(0.);
                    layers.sand = (layers.sand - sand).max(0.);
                    layers.lava = (layers.lava - lava).max(0.);
                    (sed, ash, lava)
                } else {
                    let sediment = demand.min(layers.sediment);
                    let ash = sediment.min(layers.ash);
                    let lava = (demand - sediment).min(layers.lava);
                    layers.sediment -= sediment;
                    layers.ash -= ash;
                    layers.sand = (layers.sand - (sediment - ash)).max(0.);
                    layers.lava -= lava;
                    (sediment, ash, lava)
                };
                let mut left = demand - sediment - lava;
                let mut removed = 0.;
                let mut rock_delta = 0.;
                if left > 0. {
                    let bands = column::solid(g, i, &ray);
                    for &[bottom, top] in bands.iter().rev() {
                        let (lo, hi) = (bottom.max(g.floor.into()), top.min(layers.bed));
                        if hi <= lo {
                            continue;
                        }
                        let take = left.min(hi - lo);
                        layers.bed = hi - take;
                        removed += take;
                        left -= take;
                        if layers.bed > lo || lo <= f64::from(g.floor) {
                            break;
                        }
                    }
                    // Measure the solid difference independently of the spoil ledger.
                    rock_delta = bands
                        .iter()
                        .map(|&[lo, hi]| (hi.min(ray.layers.bed) - lo.max(layers.bed)).max(0.))
                        .sum::<f64>();
                }
                layers.detach_tissue(removed);
                spoil.rock += area * removed;
                spoil.sediment += area * sediment;
                spoil.ash += area * ash;
                spoil.lava += area * lava;
                spoil.solid_delta += area
                    * ((layers.sediment - ray.layers.sediment) + (layers.lava - ray.layers.lava)
                        - rock_delta);
            }
            if let Some(list) = &mut collected_strata {
                list.push(strata);
            }
            layers
        });
        if spoil.solid_delta == 0. {
            return Ok(None);
        }
        let old_voids = g
            .detail
            .get(&i)
            .map_or_else(Vec::new, |p| p.old_voids.clone());
        let strata = collected_strata.map(|list| {
            let mut idx = 0;
            offsets.map(|_| {
                let s = list[idx].clone();
                idx += 1;
                s
            })
        });
        Ok(Some((
            Patch {
                offsets,
                axes,
                old_voids,
                strata,
            },
            spoil,
        )))
    }

    pub fn step(
        &self,
        grid: &mut Grid,
        tick: usize,
        cumulative: &mut Vec<f32>,
        mut exclude: impl FnMut(usize, f32),
    ) -> Result<Spoil, String> {
        let mut leaves = 0;
        cumulative.resize(self.footprint.len(), 0.);
        grid.change.fill(0.);
        let mut spoil = Spoil::default();
        for (cell, total) in self.footprint.iter().zip(cumulative) {
            grid.change[cell.index] = *total;
            let i = cell.index;
            let demand = self.demand(grid.pos(i).into(), tick, cell.influence);
            let refined = self.spacing < grid.pitch || column::detailed(grid, i);
            let patch = if refined {
                self.refine(grid, cell, tick, &mut leaves)?
            } else {
                None
            };
            if demand == 0. && patch.is_none() {
                continue;
            }
            let before = grid.top(i);
            let void_before = grid.void_thickness(i);
            let caves = if refined {
                grid.caves[i].clone()
            } else {
                Vec::new()
            };
            let (sediment, ash, _, lava) = grid.strip_top(i, demand, true);
            let rock = grid.detach_bed(i, (demand - sediment - lava).max(0.));
            let point = Vec2::from(grid.pos(i));
            if patch.is_some() || sediment + lava + rock > 0. {
                grid.ecology.uproot(i, |p| {
                    self.demand(point + Vec2::from(p.offset_m), tick, cell.influence) > 0.
                });
                if demand > 0. {
                    grid.ecology.clear_cover(i);
                }
            }
            let change = grid.top(i) - before;
            *total += change;
            grid.change[i] = *total;
            exclude(i, change);
            let delta =
                f64::from(change) + f64::from(void_before) - f64::from(grid.void_thickness(i));
            spoil.parent_delta += delta;
            if let Some((mut patch, integrated)) = patch {
                for v in caves.iter().skip(grid.caves[i].len()) {
                    patch
                        .old_voids
                        .push(v.map(|y| f64::from(y - grid.displacement[i])));
                }
                let parent = Layers::parent(grid, i);
                for l in patch.offsets.values_mut() {
                    *l = l.difference(parent);
                }
                grid.detail.insert(i, std::sync::Arc::new(patch));
                spoil.add(integrated);
            } else {
                spoil.sediment += f64::from(sediment);
                spoil.ash += f64::from(ash);
                spoil.lava += f64::from(lava);
                spoil.rock += f64::from(rock);
                spoil.solid_delta += delta;
            }
        }
        Ok(spoil)
    }
}
