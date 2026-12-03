//! Sparse, independently pitched material bricks over procedural or imported rock.
//! Coordinates denote a brick's minimum corner. Runs use X-fastest, then Y, then Z.
use super::{
    octree::{Node, INHERIT},
    Window, WATER,
};
use crate::{
    grid::Grid,
    recipe::{HARDNESS, MATERIALS},
};
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc};

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Brick {
    Raster {
        origin: [f64; 3],
        pitch: f64,
        size: [usize; 3],
        runs: Vec<(usize, u8)>,
    },
    Adaptive {
        origin: [f64; 3],
        extent_m: f64,
        octree: Node,
    },
}

struct StoredBrick {
    origin: [f64; 3],
    pitch: f64,
    size: [usize; 3],
    side: usize,
    planes: [Vec<usize>; 2],
    tree: Node,
    has_water: bool,
    native: bool,
}
#[derive(Clone, Copy)]
struct Band {
    lo: f64,
    hi: f64,
    material: u8,
}

/// Each profile starts in basement rock and ends in open air. Solid bands are disjoint.
pub(crate) struct Profile(Vec<Band>);
impl Profile {
    fn new(height: f64, material: u8) -> Self {
        Self(vec![Band {
            lo: f64::NEG_INFINITY,
            hi: height,
            material,
        }])
    }
    fn paint(&mut self, lo: f64, hi: f64, material: u8) {
        let start = self.0.partition_point(|b| b.hi <= lo);
        let end = self.0.partition_point(|b| b.lo < hi);
        let mut pieces = Vec::with_capacity(3);
        if let Some(b) = self.0.get(start).filter(|b| b.lo < lo) {
            pieces.push(Band { hi: lo, ..*b });
        }
        if material != 0 {
            pieces.push(Band { lo, hi, material });
        }
        if end > 0 {
            let b = self.0[end - 1];
            if b.hi > hi {
                pieces.push(Band { lo: hi, ..b });
            }
        }
        self.0.splice(start..end, pieces);
    }
    pub(super) fn top(&self) -> f64 {
        self.0.last().unwrap().hi
    }
    fn material(&self, y: f64) -> u8 {
        let i = self.0.partition_point(|b| b.hi <= y);
        self.0
            .get(i)
            .filter(|b| b.lo <= y)
            .map_or(0, |b| b.material)
    }
}

struct Base {
    hardness: [f32; 11],
    weather: [f32; 11],
    bricks: Vec<StoredBrick>,
    height: Vec<f32>,
    rock: Vec<u8>,
    overlaps: HashMap<usize, Vec<usize>>,
    projected: HashMap<usize, (f32, Vec<[f32; 2]>)>,
}
#[derive(Clone)]
pub(crate) struct Substrate {
    base: Arc<Base>,
    source: Vec<usize>,
}

impl StoredBrick {
    fn build(input: Brick, total: &mut usize) -> Result<Self, String> {
        let native = matches!(input, Brick::Adaptive { .. });
        let (origin, pitch, size, tree, mut planes, has_water) = match input {
            Brick::Raster {
                origin,
                pitch,
                size,
                runs,
            } => {
                let n = Window {
                    origin,
                    pitch,
                    size,
                }
                .count()?;
                *total += n;
                if size.iter().any(|&v| v > 128) || *total > 4 * 1024 * 1024 {
                    return Err("Brick exceeds substrate storage budget".into());
                }
                let mut end = 0;
                let mut offsets = Vec::new();
                let mut has_water = false;
                for (length, mat) in runs {
                    if length == 0 || length > n - end || (mat > WATER && mat != INHERIT) {
                        return Err("Invalid substrate material run".into());
                    }
                    has_water |= mat == WATER;
                    end += length;
                    offsets.push((end, mat));
                }
                if end != n {
                    return Err("Material runs must fill the brick".into());
                }
                let side = size.into_iter().max().unwrap().next_power_of_two();
                let tree = Node::from_runs(size, &offsets, [0; 3], side);
                // Only real material changes split projected surface work. A stack
                // of planar layers should still have a single horizontal footprint.
                let mut planes = [vec![], vec![]];
                if offsets.len() > 1 {
                    let mut values = Vec::with_capacity(n);
                    for (end, mat) in offsets {
                        values.resize(end, mat);
                    }
                    for (k, axis, stride) in [(0, 0, 1), (1, 2, size[0] * size[1])] {
                        let mut contact = vec![false; size[axis]];
                        for (i, &m) in values.iter().enumerate().skip(stride) {
                            let j = i / stride % size[axis];
                            if j > 0 && m != values[i - stride] {
                                contact[j] = true;
                            }
                        }
                        planes[k].extend((1..contact.len()).filter(|&j| contact[j]));
                    }
                }
                (origin, pitch, size, tree, planes, has_water)
            }
            Brick::Adaptive {
                origin,
                extent_m,
                octree,
            } => {
                let depth = octree.validate(total)?;
                let octree = octree.compact();
                let side = 1usize
                    .checked_shl(depth)
                    .filter(|_| depth <= 52)
                    .ok_or("Octree depth exceeds coordinate precision")?;
                let pitch = extent_m / side as f64;
                for v in origin {
                    let end = v + extent_m;
                    if !end.is_finite() || v + pitch <= v || end + pitch <= end || pitch <= 0. {
                        return Err("Octree leaves must have distinct finite coordinates".into());
                    }
                }
                let mut planes = [vec![], vec![]];
                octree.planes(0., 0., side as f64, None, &mut |x, z| {
                    planes[0].push(x as usize);
                    planes[1].push(z as usize);
                });
                let has_water = octree.contains(WATER);
                (origin, pitch, [side; 3], octree, planes, has_water)
            }
        };
        for (axis, limit) in planes.iter_mut().zip([size[0], size[2]]) {
            axis.extend([0, limit]);
            axis.sort_unstable();
            axis.dedup();
        }
        Ok(Self {
            origin,
            pitch,
            size,
            side: size.into_iter().max().unwrap().next_power_of_two(),
            tree,
            planes,
            has_water,
            native,
        })
    }
}

impl Base {
    fn profile(&self, i: usize, x: f64, z: f64, water: bool) -> Profile {
        let mut p = if water {
            Profile(Vec::new())
        } else {
            Profile::new(self.height[i].into(), self.rock[i] + 1)
        };
        for &idx in self.overlaps.get(&i).into_iter().flatten() {
            let b = &self.bricks[idx];
            let col = ((x - b.origin[0]) / b.pitch).floor();
            let row = ((z - b.origin[2]) / b.pitch).floor();
            if col < 0. || row < 0. || col >= b.size[0] as f64 || row >= b.size[2] as f64 {
                continue;
            }
            b.tree
                .column(col, row, 0., b.side as f64, &mut |lo, hi, mat| {
                    if lo < b.size[1] as f64 {
                        let value = match (water, mat) {
                            (true, WATER) => WATER,
                            (true, _) | (false, WATER) => 0,
                            (false, solid) => solid,
                        };
                        p.paint(
                            b.origin[1] + lo * b.pitch,
                            b.origin[1] + hi.min(b.size[1] as f64) * b.pitch,
                            value,
                        );
                    }
                });
        }
        p
    }
}

pub(crate) struct Ray<'a> {
    profile: Profile,
    reference_voids: &'a [[f32; 2]],
    shift: f64,
    strain: Option<(crate::tree::RockStrain, f64)>,
    pub relief: f64,
}
impl Ray<'_> {
    pub(crate) fn boundaries(&self, mut visit: impl FnMut(f64)) {
        let mut boundary = |y: f64| {
            if y.is_finite() {
                let y = y + self.shift;
                visit(self.strain.map_or(y, |(s, reference)| s.warp(y, reference)));
            }
        };
        for b in &self.profile.0 {
            boundary(b.lo);
            boundary(b.hi);
        }
        for v in self.reference_voids {
            boundary(f64::from(v[0]));
            boundary(f64::from(v[1]));
        }
    }

    fn reference_y(&self, y: f64) -> f64 {
        self.strain
            .map_or(y, |(s, reference)| s.unwarp(y, reference))
            - self.shift
    }
    pub(super) fn reference_air(&self, y: f64) -> bool {
        let y = self.reference_y(y);
        self.reference_voids
            .iter()
            .any(|v| y >= f64::from(v[0]) && y < f64::from(v[1]))
    }
    pub(super) fn rock(&self, g: &Grid, i: usize, y: f64) -> u8 {
        let base_y = self.reference_y(y);
        if g.caves[i]
            .iter()
            .any(|v| y >= f64::from(v[0]) && y < f64::from(v[1]))
            && !self.reference_air(y)
        {
            return 0;
        }
        self.profile.material(base_y)
    }
}

pub(crate) fn grid_planes(
    cuts: &mut Vec<f64>,
    a: f64,
    b: f64,
    origin: f64,
    pitch: f64,
    count: usize,
) {
    let first = ((a.min(b) - origin) / pitch).ceil().max(0.) as usize;
    let last = ((a.max(b) - origin) / pitch).floor().min(count as f64);
    if last < first as f64 {
        return;
    }
    for i in first..=last as usize {
        let t = (origin + i as f64 * pitch - a) / (b - a);
        if t > 0. && t < 1. {
            cuts.push(t);
        }
    }
}

impl Substrate {
    pub(crate) fn install(
        g: &mut Grid,
        input: Vec<Brick>,
        materials: &std::collections::BTreeMap<String, crate::recipe::Material>,
    ) -> Result<(), String> {
        if input.is_empty() {
            return Ok(());
        }
        if input.len() > 64 {
            return Err("Use at most 64 substrate bricks".into());
        }
        let mut bricks = Vec::new();
        let mut total = 0;
        for input in input {
            let brick = StoredBrick::build(input, &mut total)?;
            let [cx, cz] = g.world_origin(true);
            let max: [f64; 3] =
                std::array::from_fn(|k| brick.origin[k] + brick.pitch * brick.size[k] as f64);
            if brick.origin[1] < -32768.
                || max[1] > 32768.
                || brick.origin[0] < cx
                || brick.origin[2] < cz
                || max[0] > cx + g.width as f64 * f64::from(g.pitch)
                || max[2] > cz + g.height as f64 * f64::from(g.pitch)
            {
                return Err("Brick exceeds substrate extent".into());
            }
            bricks.push(brick);
        }
        let mut base = Base {
            hardness: std::array::from_fn(|i| {
                materials
                    .get(MATERIALS[i])
                    .map_or(HARDNESS[i], |m| m.cohesion)
            }),
            weather: std::array::from_fn(|i| {
                materials.get(MATERIALS[i]).map_or(1., |m| m.weathering)
            }),
            bricks,
            height: g.bed.clone(),
            rock: g.rock.clone(),
            projected: HashMap::new(),
            overlaps: HashMap::new(),
        };
        let [ox, oz] = g.world_origin(false);
        let pitch = f64::from(g.pitch);
        for (idx, b) in base.bricks.iter().enumerate() {
            let bounds = |axis: usize, origin: f64, count: usize| {
                let lo = (b.origin[axis] - origin) / pitch + 0.5;
                let hi = lo + b.pitch * b.size[axis] as f64 / pitch;
                (lo.floor().max(0.) as usize)..(hi.ceil() as usize).min(count)
            };
            for row in bounds(2, oz, g.height) {
                for col in bounds(0, ox, g.width) {
                    base.overlaps
                        .entry(row * g.width + col)
                        .or_default()
                        .push(idx);
                }
            }
        }
        for i in 0..g.bed.len() {
            let (x, z) = (
                ox + (i % g.width) as f64 * pitch,
                oz + (i / g.width) as f64 * pitch,
            );
            if !base.overlaps.get(&i).into_iter().flatten().any(|&idx| {
                let b = &base.bricks[idx];
                x >= b.origin[0]
                    && z >= b.origin[2]
                    && x < b.origin[0] + b.size[0] as f64 * b.pitch
                    && z < b.origin[2] + b.size[2] as f64 * b.pitch
            }) {
                continue;
            }
            let profile = base.profile(i, x, z, false);
            let roof = profile.0.last().unwrap();
            let caves: Vec<_> = profile
                .0
                .windows(2)
                .filter(|p| p[0].hi < p[1].lo)
                .map(|p| [p[0].hi as f32, p[1].lo as f32])
                .collect();
            g.bed[i] = roof.hi as f32;
            g.floor = g.floor.min(caves.first().map_or(g.bed[i], |v| v[0]) - 100.);
            if roof.material != g.rock[i] + 1 {
                g.rock[i] = roof.material - 1;
                g.cohesion[i] = base.hardness[usize::from(g.rock[i])];
                g.weathering[i] = base.weather[usize::from(g.rock[i])];
            }
            g.caves[i].clone_from(&caves);
            base.projected.insert(i, (g.bed[i], caves));
        }
        g.substrate = Some(Self {
            base: Arc::new(base),
            source: (0..g.bed.len()).collect(),
        });
        Ok(())
    }
    pub(crate) fn has_water(&self) -> bool {
        self.base.bricks.iter().any(|b| b.has_water)
    }
    pub(crate) fn initial_water(&self, i: usize, x: f64, z: f64) -> impl Iterator<Item = [f64; 2]> {
        self.base
            .profile(i, x, z, true)
            .0
            .into_iter()
            .map(|band| [band.lo, band.hi])
    }
    pub(crate) fn cohesion(&self, mat: u8) -> f32 {
        self.base.hardness[usize::from(mat - 1)]
    }
    pub(crate) fn weathering(&self, mat: u8) -> f32 {
        self.base.weather[usize::from(mat - 1)]
    }
    pub(crate) fn swap(&mut self, a: usize, b: usize) {
        self.source.swap(a, b);
    }
    pub(crate) fn touches(&self, i: usize) -> bool {
        self.base.overlaps.contains_key(&self.source[i])
    }

    /// Horizontal footprint boundaries inside this column, measured from its minimum corner.
    pub(crate) fn partition(&self, g: &Grid, i: usize, axes: &mut [Vec<f64>; 2]) {
        let src = self.source[i];
        let pitch = f64::from(g.pitch);
        let [ox, oz] = g.world_origin(true);
        let corner = [
            ox + (src % g.width) as f64 * pitch,
            oz + (src / g.width) as f64 * pitch,
        ];
        for &idx in self.base.overlaps.get(&src).into_iter().flatten() {
            let b = &self.base.bricks[idx];
            for (k, axis) in [0, 2].into_iter().enumerate() {
                let start = b.origin[axis] - corner[k];
                for &j in &b.planes[k] {
                    let x = start + j as f64 * b.pitch;
                    if x > 0. && x < pitch {
                        axes[k].push(x);
                    }
                }
            }
        }
    }

    pub(crate) fn slice_x(&self, g: &Grid, i: usize, z: f64, out: &mut Vec<f64>) {
        let src = self.source[i];
        let corner = super::column::corner(g, src);
        let pitch = f64::from(g.pitch);
        for &idx in self.base.overlaps.get(&src).into_iter().flatten() {
            let b = &self.base.bricks[idx];
            let local_z = (corner[1] - b.origin[2] + z) / b.pitch;
            if local_z < 0. || local_z >= b.size[2] as f64 {
                continue;
            }
            let mut add = |j: f64| {
                let x = (b.origin[0] - corner[0]) + j * b.pitch;
                if x > 0. && x < pitch {
                    out.push(x);
                }
            };
            if b.native {
                add(0.);
                add(b.size[0] as f64);
                b.tree
                    .planes(0., 0., b.side as f64, Some(local_z), &mut |x, _| add(x));
            } else {
                for &j in &b.planes[0] {
                    add(j as f64);
                }
            }
        }
    }

    pub(crate) fn crossings(
        &self,
        g: &Grid,
        i: usize,
        p: glam::DVec3,
        q: glam::DVec3,
        cuts: &mut Vec<f64>,
    ) {
        let src = self.source[i];
        let pitch = f64::from(g.pitch);
        let dx = ((src % g.width) as f64 - (i % g.width) as f64) * pitch;
        let dz = ((src / g.width) as f64 - (i / g.width) as f64) * pitch;
        for &idx in self.base.overlaps.get(&src).into_iter().flatten() {
            let b = &self.base.bricks[idx];
            let ox = b.origin[0] - dx;
            let oz = b.origin[2] - dz;
            if p.x.max(q.x) < ox
                || p.x.min(q.x) >= ox + b.pitch * b.size[0] as f64
                || p.z.max(q.z) < oz
                || p.z.min(q.z) >= oz + b.pitch * b.size[2] as f64
            {
                continue;
            }
            for (k, (a, e, o)) in [(p.x, q.x, ox), (p.z, q.z, oz)].into_iter().enumerate() {
                if a == e {
                    continue;
                }
                for &j in &b.planes[k] {
                    let t = (o + j as f64 * b.pitch - a) / (e - a);
                    if t > 0. && t < 1. {
                        cuts.push(t);
                    }
                }
            }
        }
    }
    pub(crate) fn ray(&self, g: &Grid, i: usize, x: f64, z: f64) -> Option<Ray<'_>> {
        let src = self.source[i];
        let pitch = f64::from(g.pitch);
        let px = x + ((src % g.width) as f64 - (i % g.width) as f64) * pitch;
        let pz = z + ((src / g.width) as f64 - (i / g.width) as f64) * pitch;
        if !self.base.overlaps.contains_key(&src) {
            return None;
        }
        let profile = self.base.profile(src, px, pz, false);
        let (height, voids) = self
            .base
            .projected
            .get(&src)
            .map_or((self.base.height[src], &[][..]), |(h, v)| {
                (*h, v.as_slice())
            });
        let reference_shift = if g.original.is_empty() {
            0.
        } else {
            g.original[src] - g.original[i]
        };
        Some(Ray {
            relief: profile.top() - f64::from(height),
            profile,
            reference_voids: voids,
            shift: f64::from(g.displacement[i] - reference_shift),
            strain: g.root_strain.get(&i).map(|s| (*s, g.rock_reference(i))),
        })
    }
}
