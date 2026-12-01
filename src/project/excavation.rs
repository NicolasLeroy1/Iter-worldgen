use super::check_cancellation;
use crate::{grid::Grid, recipe::smooth};
use glam::Vec2;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Tool {
    #[serde(default = "one")]
    pub duration: usize,
    #[serde(default)]
    x: f32,
    #[serde(default)]
    z: f32,
    #[serde(default)]
    bearing: f32,
    #[serde(default)]
    length: f32,
    #[serde(default)]
    path: Option<Vec<[f32; 2]>>,
    radius: f32,
    depth: f32,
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
    arrival: f32,
    depth: f32,
}

pub(super) struct Excavation {
    pub duration: usize,
    stationary: bool,
    footprint: Vec<Cell>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Spoil {
    pub rock: f64,
    pub lava: f64,
    pub sediment: f64,
    pub ash: f64,
    pub solid_delta: f64,
}

impl Spoil {
    pub fn add(&mut self, other: Self) {
        self.rock += other.rock;
        self.lava += other.lava;
        self.sediment += other.sediment;
        self.ash += other.ash;
        self.solid_delta += other.solid_delta;
    }
}

impl Tool {
    pub fn prepare(
        self,
        grid: &Grid,
        influence: Option<&[u8]>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Excavation, String> {
        if !(1..=48).contains(&self.duration)
            || !(0.5..=1600.).contains(&self.radius)
            || !(0.01..=2048.).contains(&self.depth)
            || !(0. ..=32768.).contains(&self.length)
            || !(0. ..360.).contains(&self.bearing)
        {
            return Err("Invalid excavation duration, radius, depth, length or bearing".into());
        }
        let angle = self.bearing.to_radians();
        let start = Vec2::new(self.x, self.z);
        let points: Vec<_> = match self.path {
            Some(path) => path.into_iter().map(Vec2::from).collect(),
            None => vec![
                start,
                start + self.length * Vec2::new(angle.sin(), -angle.cos()),
            ],
        };
        if !(1..=32).contains(&points.len())
            || points.iter().any(|point| {
                point
                    .to_array()
                    .iter()
                    .any(|value| !(-32768. ..=32768.).contains(value))
            })
        {
            return Err("Excavation needs 1–32 valid path points in world metres".into());
        }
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
        let mut footprint = Vec::new();
        for i in 0..grid.bed.len() {
            if i % 4096 == 0 {
                check_cancellation(cancelled)?;
            }
            if !grid.active[i] {
                continue;
            }
            let influence = influence.map_or(1., |mask| f32::from(mask[i]) / 255.);
            let point = Vec2::from(grid.pos(i));
            if influence == 0. || !point.cmpge(minimum).all() || !point.cmple(maximum).all() {
                continue;
            }
            let (mut closest, mut along) = (point.distance_squared(points[0]), 0.);
            for segment in &segments {
                let offset = (point - segment.start)
                    .dot(segment.direction)
                    .clamp(0., segment.length);
                let squared = point.distance_squared(segment.start + offset * segment.direction);
                if squared < closest {
                    closest = squared;
                    along = segment.offset + offset;
                }
            }
            let edge = 1. - smooth(0.55, 1., closest.sqrt() / self.radius);
            if edge > 0. {
                let arrival = if length > 0. {
                    along / length * (self.duration - 1) as f32
                } else {
                    0.
                };
                footprint.push(Cell {
                    index: i,
                    arrival,
                    depth: self.depth * edge * influence,
                });
            }
        }
        Ok(Excavation {
            duration: self.duration,
            stationary: length == 0.,
            footprint,
        })
    }
}

impl Excavation {
    pub fn step(&self, grid: &mut Grid, tick: usize, delta: &mut [f32]) -> Spoil {
        let mut spoil = Spoil::default();
        for cell in &self.footprint {
            let fraction = if self.stationary {
                1. / self.duration as f32
            } else {
                let t = tick as f32 - cell.arrival;
                (t + 1.).clamp(0., 1.) - t.clamp(0., 1.)
            };
            if fraction <= 0. {
                continue;
            }
            let i = cell.index;
            let before = grid.top(i);
            let void_before = grid.void_thickness(i);
            let demand = cell.depth * fraction;
            let sediment = demand.min(grid.sediment[i]);
            let ash = sediment.min(grid.ash[i]);
            let lava = (demand - sediment).min(grid.lava[i]);
            grid.sediment[i] -= sediment;
            grid.ash[i] -= ash;
            grid.lava[i] -= lava;
            let rock = grid.detach_bed(i, (demand - sediment - lava).max(0.));
            let change = grid.top(i) - before;
            delta[i] += change;
            spoil.sediment += f64::from(sediment);
            spoil.ash += f64::from(ash);
            spoil.lava += f64::from(lava);
            spoil.rock += f64::from(rock);
            spoil.solid_delta +=
                f64::from(change) + f64::from(void_before) - f64::from(grid.void_thickness(i));
        }
        spoil
    }
}
