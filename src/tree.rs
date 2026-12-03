//! Persistent shoot and root meristems. Each internode has one older parent.
use crate::recipe::{hash, smooth, Form, TwigFocus};
use glam::Vec3;
use std::{collections::HashMap, f32::consts::TAU};

pub(crate) mod site;

const DEFAULT_TWIG_SCALE: f32 = 0.012;
// Fraction of the target stature an unobstructed leader can extend in one growth flush.
const LEADER_EXTENSION: f32 = 0.039;

#[derive(Clone)]
struct Joint {
    parent: usize,
    tip: Vec3,
    born: u32,
    order: i8,
    key: u32,
    extent: f32,
    stride: f32,
}

#[derive(Clone)]
struct Bud {
    at: usize,
    dir: Vec3,
    order: i8,
    stride: f32,
    extension_left: f32, // remaining extension, in fractions of target height
    until_fork: f32,     // distance along this axis
    sinker_in: f32,
    forks: u32,
    step: u32,
    key: u32,
}

fn unit(key: u32) -> f32 {
    key as f32 / u32::MAX as f32
}

impl Bud {
    fn new(at: usize, dir: Vec3, order: i8, stride: f32, extension_left: f32, key: u32) -> Self {
        let until_fork = if order == 0 {
            extension_left * (0.14 + 0.08 * unit(key))
        } else {
            stride * (1.4 + 1.6 * unit(key))
        };
        Self {
            at,
            dir: dir.normalize(),
            order,
            stride,
            extension_left,
            until_fork,
            sinker_in: stride * (4. + 3. * unit(key)),
            forks: 0,
            step: 0,
            key,
        }
    }

    fn sector(&self, tip: Vec3) -> (i8, i8, i32, i32, i32) {
        // Compare growing tips at a similar branch scale in last season's crown.
        let octave = self.stride.log2().floor() as i8;
        let cell = (tip / (4. * 2f32.powi(i32::from(octave))))
            .floor()
            .as_ivec3();
        (self.order, octave, cell.x, cell.y, cell.z)
    }

    fn lateral(&self, key: u32, space: f32, detail: f32) -> Option<Bud> {
        let phase = 2.399963 * self.forks as f32 + TAU * unit(self.key) + 0.45 * (unit(key) - 0.5);
        let radial = Vec3::new(phase.cos(), 0., phase.sin());
        let (order, dir, stride, extent) = match self.order {
            0 => (
                1,
                radial + Vec3::Y * (0.23 + 0.45 * unit(key)),
                self.stride * 1.22,
                (0.25 + 0.18 * unit(key)) * (0.65 + 0.35 * self.extension_left.sqrt()),
            ),
            -1 => (
                -2,
                self.dir * 0.25 + radial - Vec3::Y * 0.18,
                self.stride * 0.67,
                self.stride * (3.4 + 2.6 * unit(key)),
            ),
            -3 => (
                -4,
                radial * 0.95 + self.dir * 0.35 - Vec3::Y * 0.48,
                self.stride * 0.76,
                self.stride * (3.6 + 3. * unit(key)),
            ),
            n if n > 0 => {
                let stride = self.stride * (0.52 + 0.12 * unit(key));
                // The local share of growing space sets the reach of the daughter.
                let extent = (self.extension_left * 0.48 + self.stride * 1.65) * space;
                if stride < detail || extent < 1.5 * stride {
                    return None;
                }
                (
                    n + 1,
                    self.dir * 0.58 + radial * 0.78 + Vec3::Y * 0.2,
                    stride,
                    extent,
                )
            }
            _ => return None,
        };
        Some(Bud::new(self.at, dir, order, stride, extent, key))
    }
}

#[derive(Clone)]
pub struct Crown {
    joints: Vec<Joint>,
    buds: Vec<Bud>,
    season: u32,
    age: f32,
    pub(crate) target: f32,
    spread: f32,
    pub(crate) twig_length_m: f32,
    pub(crate) twig_focus: Option<TwigFocus>,
}

impl Crown {
    pub fn new(target: f32, spread: f32, key: u32, root_axes: Option<u8>) -> Self {
        let mut buds = vec![Bud::new(0, Vec3::Y, 0, LEADER_EXTENSION, 1., key)];
        let laterals = 5 + (hash(0, 6, key) % 5) as i32;
        for i in 0..laterals {
            let k = hash(i, 1, key);
            let theta = TAU * (i as f32 + 0.5 * unit(k)) / laterals as f32;
            buds.push(Bud::new(
                0,
                Vec3::new(theta.cos(), -0.09, theta.sin()),
                -1,
                0.039 + 0.013 * unit(k),
                0.72 + 0.20 * unit(k),
                k,
            ));
        }
        let count = i32::from(root_axes.unwrap_or(4 + (hash(0, 3, key) % 4) as u8));
        let phase = TAU * unit(hash(0, 4, key));
        for n in 0..count {
            let k = hash(n, 3, key);
            let theta = phase + TAU * (n as f32 + 0.35 * unit(k)) / count as f32;
            buds.push(Bud::new(
                0,
                Vec3::new(theta.cos(), -0.65 - 0.65 * unit(k), theta.sin()),
                -3,
                0.034 + 0.014 * unit(hash(n, 5, key)),
                1. + 0.20 * unit(k),
                k,
            ));
        }
        Self {
            joints: vec![Joint {
                parent: 0,
                tip: Vec3::ZERO,
                born: 0,
                order: 0,
                key,
                extent: 0.,
                stride: LEADER_EXTENSION,
            }],
            buds,
            season: 0,
            age: 0.,
            target,
            spread,
            twig_length_m: target * DEFAULT_TWIG_SCALE,
            twig_focus: None,
        }
    }

    pub(crate) fn advance(
        &mut self,
        seasons: f32,
        form: Form,
        wind_axis: Vec3,
        site: &site::Site<'_>,
    ) {
        self.age += seasons;
        let scale = Vec3::new(self.spread, 1., self.spread) * self.target;
        while self.season < self.age.ceil() as u32 && !self.buds.is_empty() {
            self.season += 1;
            let mut occupied = HashMap::<_, usize>::new();
            for bud in self.buds.iter().filter(|b| b.order >= 0) {
                *occupied
                    .entry(bud.sector(self.joints[bud.at].tip))
                    .or_default() += 1;
            }
            for mut bud in std::mem::take(&mut self.buds) {
                let start = self.joints[bud.at].tip;
                let detail_at = |tip: Vec3| {
                    let fine = self.twig_length_m / self.target;
                    self.twig_focus.map_or(fine, |focus| {
                        let distance = (tip * scale).distance(Vec3::from(focus.center_m));
                        let edge = smooth(0.75 * focus.radius_m, focus.radius_m, distance);
                        if edge == 1. {
                            DEFAULT_TWIG_SCALE
                        } else {
                            fine * (DEFAULT_TWIG_SCALE / fine).powf(edge)
                        }
                    })
                };
                let key = hash(bud.step as i32, i32::from(bud.order), bud.key);
                let angle = TAU * unit(key);
                let wander = Vec3::new(angle.cos(), 0., angle.sin());
                let up = match bud.order {
                    i if i <= -3 => -0.21,
                    i if i < 0 => -0.03,
                    i if form == Form::Weeping && i >= 2 => -0.38,
                    _ => 0.11,
                };
                let wind = if form == Form::Windswept && bud.order >= 0 {
                    wind_axis * 0.16
                } else {
                    Vec3::ZERO
                };
                let bend = if bud.order == 0 { 0.10 } else { 0.24 };
                let preferred = (bud.dir + wander * bend + Vec3::Y * up + wind).normalize();
                let stride = bud.stride.min(bud.extension_left);
                let root = bud.order < 0;
                let trace = |dir: Vec3, distance: f32| {
                    let a = start * scale;
                    let b = (start + dir * distance) * scale;
                    let cost = site.trace(a, b, root)?;
                    let girth = self.target * 0.0012 * (bud.stride / LEADER_EXTENSION).min(1.);
                    (root || site.wood_clearance(a, b, girth) >= girth).then_some(cost)
                };
                let extension = if root {
                    let side = Vec3::new(-preferred.z, 0., preferred.x) * 0.46;
                    [
                        preferred,
                        (preferred + side).normalize(),
                        (preferred - side).normalize(),
                    ]
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, dir)| {
                        let resistance = trace(dir, stride)?;
                        Some((
                            resistance + if i == 0 { 0. } else { 0.085 },
                            dir,
                            stride * (1. - 0.32 * resistance),
                        ))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, dir, length)| (dir, length))
                } else {
                    shoot_extension(preferred, stride, key, detail_at(start), trace)
                };
                let Some((dir, length)) = extension else {
                    continue;
                };
                let tip = start + dir * length;
                self.joints.push(Joint {
                    parent: bud.at,
                    tip,
                    born: self.season,
                    order: bud.order,
                    key,
                    extent: length,
                    stride: bud.stride,
                });
                bud.at = self.joints.len() - 1;
                bud.dir = dir;
                bud.extension_left -= if root { stride } else { length };
                bud.step += 1;
                bud.until_fork -= length;
                if bud.until_fork <= 0. {
                    let rivals = occupied.get(&bud.sector(start)).copied().unwrap_or(1);
                    let space = if root {
                        1.
                    } else {
                        1. / (1. + 0.38 * (rivals - 1) as f32)
                    };
                    if let Some(child) = bud.lateral(key, space, detail_at(tip)) {
                        self.buds.push(child);
                    }
                    bud.forks += 1;
                    let interval = match bud.order {
                        0 => 1.15,
                        -3 => 4.,
                        -1 => 2.8,
                        _ => 1.95,
                    };
                    bud.until_fork = bud.stride * interval * (0.77 + 0.46 * unit(key)) / space;
                }
                if bud.order == -1 {
                    bud.sinker_in -= length;
                    if bud.sinker_in <= 0. {
                        self.buds.push(Bud::new(
                            bud.at,
                            bud.dir * 0.6 - Vec3::Y * 0.93,
                            -4,
                            bud.stride * 0.73,
                            bud.stride * (7. + 4. * unit(key)),
                            !key,
                        ));
                        bud.sinker_in = bud.stride * (4. + 3. * unit(key));
                    }
                }
                if bud.extension_left > 0.15 * bud.stride {
                    self.buds.push(bud);
                }
            }
        }
    }

    pub(crate) fn height(&self) -> f32 {
        self.joints().iter().map(|j| j[2] + j[5]).fold(0., f32::max)
    }
    pub(crate) fn mature(&self) -> bool {
        self.buds.is_empty()
    }

    /// Rows are parent, local XYZ metres, wood radius, foliage radius, branch order.
    /// Root orders are negative. Partially expanded internodes end at the live growth front.
    pub fn joints(&self) -> Vec<[f32; 7]> {
        let mut rows = vec![[0.; 7]; self.joints.len()];
        let mut load: Vec<_> = self
            .joints
            .iter()
            .map(|j| j.extent * j.stride / LEADER_EXTENSION.powi(2))
            .collect();
        let mut children = vec![0_u16; rows.len()];
        for (i, j) in self.joints.iter().enumerate().skip(1).rev() {
            load[j.parent] += load[i];
            children[j.parent] += 1;
        }
        let mature = (self.age * LEADER_EXTENSION).clamp(0.001, 1.);
        for (i, j) in self.joints.iter().enumerate() {
            let expansion = (self.age - j.born as f32 + 1.).clamp(0., 1.);
            let mut p = self.joints[j.parent].tip.lerp(j.tip, expansion) * self.target;
            p.x *= self.spread;
            p.z *= self.spread;
            let order = j.order;
            let secondary = ((self.age - j.born as f32 + 1.) * LEADER_EXTENSION).clamp(0., 1.);
            let radius = self.target
                * (0.0012 * (j.stride / LEADER_EXTENSION).min(1.) + 0.0028 * load[i].sqrt())
                * (0.22 + 0.78 * secondary.sqrt())
                * expansion;
            let leaves =
                if i > 0 && order >= 0 && (children[i] == 0 || (order >= 2 && j.key % 3 == 0)) {
                    self.target
                        * (0.017 + 0.043 * mature)
                        * expansion
                        * (j.stride / LEADER_EXTENSION).min(1.)
                } else {
                    0.
                };
            // The first woody internode forms the raised shoulder of each buttress.
            let attachment = if j.order == -1 && j.parent == 0 && i > 1 && self.joints[1].order == 0
            {
                1
            } else {
                j.parent
            };
            rows[i] = [
                attachment as f32,
                p.x,
                p.y,
                p.z,
                radius,
                leaves,
                f32::from(order),
            ];
        }
        rows
    }
}

// A tip in open air takes one long step. Near a wall it can turn in three
// dimensions and spend additional flushes negotiating the same distance.
fn shoot_extension(
    preferred: Vec3,
    stride: f32,
    key: u32,
    detail: f32,
    trace: impl Fn(Vec3, f32) -> Option<f32>,
) -> Option<(Vec3, f32)> {
    if trace(preferred, stride).is_some() {
        return Some((preferred, stride));
    }
    let tangent = preferred.any_orthonormal_vector();
    let bitangent = preferred.cross(tangent);
    let mut length = stride * 0.5;
    loop {
        for slope in [0., 0.55, 1.3, 3.] {
            let rays = if slope == 0. { 1 } else { 8 };
            for i in 0..rays {
                let angle = TAU * (unit(key) + i as f32 / rays as f32);
                let dir = (preferred + slope * (tangent * angle.cos() + bitangent * angle.sin()))
                    .normalize();
                if trace(dir, length).is_some() {
                    return Some((dir, length));
                }
            }
        }
        if length <= detail.min(stride * 0.5) {
            return None;
        }
        length *= 0.5;
    }
}

impl crate::grid::Grid {
    fn terrain_height(&self, x: f32, z: f32) -> f32 {
        let px = ((x - self.origin[0]) / self.pitch).clamp(0., (self.width - 1) as f32);
        let pz = ((z - self.origin[1]) / self.pitch).clamp(0., (self.height - 1) as f32);
        let col = px as usize;
        let row = pz as usize;
        let east = (col + 1).min(self.width - 1);
        let south = (row + 1).min(self.height - 1);
        let h = |z, x| self.top(z * self.width + x);
        let north = h(row, col) + (h(row, east) - h(row, col)) * px.fract();
        let lower = h(south, col) + (h(south, east) - h(south, col)) * px.fract();
        north + (lower - north) * pz.fract()
    }

    pub(crate) fn local_surface(&self, cell: usize, offset: [f32; 2]) -> f32 {
        if !crate::voxel::column::detailed(self, cell) {
            return self.top(cell);
        }
        let [x, z] = crate::voxel::column::corner(self, cell);
        let half = f64::from(self.pitch) / 2.;
        crate::voxel::detail::Column::at(
            self,
            cell,
            x + half + f64::from(offset[0]),
            z + half + f64::from(offset[1]),
        )
        .layers
        .top() as f32
    }

    fn root_elevation(&self, x: f32, z: f32, depth: f32, i: usize) -> f64 {
        let ground = if crate::voxel::column::detailed(self, i) {
            let (cx, cz) = self.pos(i);
            self.local_surface(i, [x - cx, z - cz])
        } else {
            self.terrain_height(x, z)
        };
        let y = f64::from(ground + depth);
        self.root_strain
            .get(&i)
            .map_or(y, |s| s.map(y, self.rock_reference(i), false))
    }

    /// Local metres about the collar. Subterranean tips follow their host terrain.
    pub fn tree_joints(&self, cell: usize) -> Option<Vec<[f32; 7]>> {
        self.joints_for(cell, self.ecology.plants.get(&cell)?)
    }

    pub(crate) fn joints_for(
        &self,
        cell: usize,
        plant: &crate::ecology::Plant,
    ) -> Option<Vec<[f32; 7]>> {
        let mut rows = plant.crown.as_ref()?.joints();
        let (s, c) = (plant.bearing as f32).to_radians().sin_cos();
        let (cx, cz) = self.pos(cell);
        let (cx, cz) = (cx + plant.offset_m[0], cz + plant.offset_m[1]);
        let site = site::Site {
            grid: self,
            cell,
            offset_m: plant.offset_m,
            ground: self.local_surface(cell, plant.offset_m),
            bearing: (s, c),
            weights: &[],
        };
        for i in 1..rows.len() {
            let j = rows[i];
            if j[6] < 0. {
                continue;
            }
            let parent = rows[j[0] as usize];
            let trunk = j[6] == 0.;
            let base_radius = if trunk {
                parent[4]
            } else {
                parent[4].min(j[4] * 1.65)
            };
            let widest = j[4].max(base_radius);
            let start = Vec3::new(parent[1], parent[2], parent[3]);
            let end = Vec3::new(j[1], j[2], j[3]);
            let clearance = if trunk {
                let ancestor = rows[parent[0] as usize];
                let incoming = start - Vec3::new(ancestor[1], ancestor[2], ancestor[3]);
                site.trunk_clearance(start, end, widest, incoming)
            } else {
                site.wood_clearance(start, end, widest)
            };
            if clearance < widest {
                if trunk {
                    rows[j[0] as usize][4] = parent[4].min(clearance);
                    rows[i][4] = j[4].min(clearance);
                } else {
                    rows[i][4] = j[4].min(clearance / 1.65);
                }
            }
        }
        for j in rows.iter_mut().filter(|j| j[6] < 0.) {
            let x = cx + c * j[1] + s * j[3];
            let z = cz + c * j[3] - s * j[1];
            let col = ((x - self.origin[0]) / self.pitch)
                .round()
                .clamp(0., (self.width - 1) as f32) as usize;
            let row = ((z - self.origin[1]) / self.pitch)
                .round()
                .clamp(0., (self.height - 1) as f32) as usize;
            j[2] = self.root_elevation(x, z, j[2], row * self.width + col) as f32
                - self.local_surface(cell, plant.offset_m);
        }
        Some(rows)
    }
}

/// Piecewise-linear vertical strain, relative to a horizon travelling with the
/// column. Shallow ground arches, deeper strata are pushed down near the growing
/// fronts, and rock below their reach keeps its pre-growth elevation.
#[derive(Clone, Copy, Default)]
pub(crate) struct RockStrain {
    datum: f64,
    heave: f64,
    reach: f64,
    thrust: f64,
}
impl RockStrain {
    fn map(self, y: f64, reference: f64, inverse: bool) -> f64 {
        if self.reach <= 0. {
            return y;
        }
        let anchor = self.datum + reference;
        let z = anchor - y;
        if z <= 0. {
            return y;
        }
        let r = self.reach;
        let rest = [0., 0.30 * r, 0.72 * r, 1.35 * r];
        let strained = [
            0.,
            rest[1] + self.heave,
            rest[2] + self.heave + self.thrust,
            rest[3] + self.heave,
        ];
        let (from, to) = if inverse {
            (strained, rest)
        } else {
            (rest, strained)
        };
        for k in 1..4 {
            if z <= from[k] {
                return anchor
                    - to[k - 1]
                    - (z - from[k - 1]) * (to[k] - to[k - 1]) / (from[k] - from[k - 1]);
            }
        }
        y + (from[3] - to[3])
    }
    pub(crate) fn warp(self, y: f64, reference: f64) -> f64 {
        self.map(y, reference, false)
    }
    pub(crate) fn unwarp(self, y: f64, reference: f64) -> f64 {
        self.map(y, reference, true)
    }
}

impl crate::grid::Grid {
    pub(crate) fn rock_reference(&self, i: usize) -> f64 {
        f64::from(self.original.get(i).copied().unwrap_or(0.)) + f64::from(self.displacement[i])
    }
}

#[derive(Clone, Copy, Default)]
struct Pressure {
    shallow: f32,
    reach: f32,
    thrust: f32,
}

struct Opening {
    cell: usize,
    low: glam::DVec3,
    high: glam::DVec3,
    spacing: f64,
}

/// A root wedges a thin septum at its shoulder. The submerged wood and the
/// fracture are spatially distinct, and the opening travels with the rock.
fn fracture_at(
    g: &crate::grid::Grid,
    i: usize,
    shoulder: glam::Vec2,
    depth: [f32; 2],
    radius: f32,
    influence: f32,
) -> Option<Opening> {
    let pitch = g.pitch;
    let centre = glam::Vec2::from(g.pos(i));
    let local = shoulder - centre + pitch * 0.5;
    if local.min_element() < 0. || local.max_element() >= pitch {
        return None;
    }
    let [x, z] = crate::voxel::column::corner(g, i);
    let column =
        crate::voxel::detail::Column::at(g, i, x + f64::from(local.x), z + f64::from(local.y));
    let bands = crate::voxel::column::solid(g, i, &column);
    let [za, zb] = depth.map(|d| g.root_elevation(shoulder.x, shoulder.y, d, i));
    for &[lo, hi] in bands.iter().skip(1).take(bands.len().saturating_sub(2)) {
        let material = column.material(g, i, (lo + hi) * 0.5);
        let cohesion = g
            .substrate
            .as_ref()
            .filter(|_| material > 0)
            .map_or(g.cohesion[i], |s| s.cohesion(material));
        let wedge = f64::from(radius * (1. - cohesion).clamp(0., 1.) * influence);
        if hi - lo > wedge || za.min(zb) > lo + wedge * 0.25 || za.max(zb) < hi - wedge * 0.25 {
            continue;
        }
        let reference = g.rock_reference(i);
        let rest = |y| {
            let y = y - column.layers.shift;
            g.root_strain.get(&i).map_or(y, |s| s.unwarp(y, reference)) - reference
        };
        let width = (0.35 * wedge).min(f64::from(pitch) * 0.5);
        let centre = glam::DVec3::new(local.x.into(), 0., local.y.into());
        let half = glam::DVec3::new(width, 0., width) * 0.5;
        return Some(Opening {
            cell: i,
            low: centre - half + glam::DVec3::Y * rest(lo),
            high: centre + half + glam::DVec3::Y * rest(hi),
            spacing: width * 0.25,
        });
    }
    None
}

/// Accumulate the strongest local reach and radial pressure of each internode.
/// Overlapping roots share their host rock. The deformation remains after excavation.
pub(crate) fn deform(
    g: &mut crate::grid::Grid,
    cell: usize,
    offset: [f32; 2],
    weights: &[f32],
) -> (f64, f64) {
    let plant = g.ecology.at(cell, offset).unwrap();
    let rows = plant.crown.as_ref().unwrap().joints();
    let (s, c) = (plant.bearing as f32).to_radians().sin_cos();
    let (cx, cz) = g.pos(cell);
    let (cx, cz) = (cx + plant.offset_m[0], cz + plant.offset_m[1]);
    let point = |j: &[f32; 7]| glam::Vec2::new(cx + c * j[1] + s * j[3], cz + c * j[3] - s * j[1]);
    let mut pressure = vec![Pressure::default(); g.bed.len()];
    let pitch = g.pitch;
    let mut fractures = Vec::new();
    for j in rows.iter().filter(|j| j[6] < 0.) {
        let parent = &rows[j[0] as usize];
        let a = point(parent);
        let b = point(j);
        let r0 = parent[4].min(j[4] * 1.65);
        let r1 = j[4];
        let support = r0.max(r1) * 3.2;
        let margin = support + pitch / 2.;
        let axis = b - a;
        let sq = axis.length_squared().max(f32::MIN_POSITIVE);
        let lower = (a.min(b) - margin - glam::Vec2::from(g.origin)) / pitch;
        let upper = (a.max(b) + margin - glam::Vec2::from(g.origin)) / pitch;
        for z in lower.y.ceil().max(0.) as usize..=(upper.y.floor() as usize).min(g.height - 1) {
            for x in lower.x.ceil().max(0.) as usize..=(upper.x.floor() as usize).min(g.width - 1) {
                let i = z * g.width + x;
                if weights[i] <= 0. || !g.active[i] {
                    continue;
                }
                let (x, z) = g.pos(i);
                let delta = glam::Vec2::new(x, z) - a;
                let t = (delta.dot(axis) / sq).clamp(0., 1.);
                let r = r0 + (r1 - r0) * t;
                // Integrate over the intersection with the pressure footprint. A
                // fine root in a coarse column only loads the area it occupies.
                let centre = glam::Vec2::new(x, z);
                let lo = (centre - pitch / 2.).max(a.min(b) - support);
                let hi = (centre + pitch / 2.).min(a.max(b) + support);
                let size = hi - lo;
                if size.min_element() <= 0. {
                    continue;
                }
                let spacing = r0.max(r1) * 1.2;
                let bins = (size / spacing.max(f32::MIN_POSITIVE))
                    .ceil()
                    .max(glam::Vec2::ONE)
                    .as_uvec2();
                let mut sum = 0.;
                for iz in 0..bins.y {
                    for ix in 0..bins.x {
                        let pos = lo
                            + size * (glam::Vec2::new(ix as f32, iz as f32) + 0.5) / bins.as_vec2()
                            - a;
                        let u = (pos.dot(axis) / sq).clamp(0., 1.);
                        let width = (r0 + (r1 - r0) * u) * 3.2;
                        sum += 1. - crate::recipe::smooth(0., width, (pos - axis * u).length());
                    }
                }
                let profile = sum * (size.x * size.y)
                    / (bins.x as f32 * bins.y as f32 * pitch * pitch)
                    * weights[i];
                if profile <= 0. {
                    continue;
                }
                let depth = (-(parent[2] + (j[2] - parent[2]) * t)).max(0.);
                if g.caves[i].len() >= 2
                    || g.dissolution.contains_key(&i)
                    || g.substrate.as_ref().is_some_and(|s| s.touches(i))
                {
                    let orientation = axis.try_normalize().unwrap_or(glam::Vec2::X);
                    let shoulder =
                        a + t * axis + glam::Vec2::new(-orientation.y, orientation.x) * (1.25 * r);
                    if let Some(crack) =
                        fracture_at(g, i, shoulder, [parent[2], j[2]], r, weights[i])
                    {
                        fractures.push(crack);
                    }
                }
                let load = &mut pressure[i];
                load.shallow = load
                    .shallow
                    .max(profile * r * 1.35 / (1. + depth / (3. * r).max(0.01)));
                load.reach = load.reach.max((depth + 2.5 * r) * profile.sqrt());
                load.thrust = load
                    .thrust
                    .max(profile * r * 0.88 * (depth / (2. * r).max(0.01)).min(1.));
            }
        }
    }
    for crack in fractures {
        std::sync::Arc::make_mut(g.fractures.entry(crack.cell).or_default()).carve(
            crack.low,
            crack.high,
            crack.spacing,
            pitch.into(),
        );
    }
    let mut uplift = 0.;
    let mut void_change = 0.;
    for (i, p) in pressure.into_iter().enumerate() {
        if p.reach <= 0. {
            continue;
        }
        let old_bed = g.bed[i];
        let old_reference = g.rock_reference(i);
        let old = g.root_strain.get(&i).copied().unwrap_or(RockStrain {
            datum: f64::from(old_bed) - old_reference,
            ..Default::default()
        });
        let compliance = 0.18 + 0.20 * (1. - g.cohesion[i]);
        g.bed[i] += (p.shallow - g.roots[i]).max(0.) * compliance;
        let delta = g.bed[i] - old_bed;
        g.roots[i] += delta;
        g.displacement[i] += delta;
        uplift += f64::from(delta);
        let reach = old.reach.max(f64::from(p.reach));
        // Limit the strain gradient so the forward and inverse maps stay monotone.
        let target = f64::from(p.thrust).min(0.20 * reach);
        let next = RockStrain {
            datum: old.datum,
            reach,
            heave: old.heave + f64::from(delta),
            thrust: old.thrust + (target - old.thrust).max(0.) * f64::from(compliance),
        };
        let reference = g.rock_reference(i);
        for contact in &mut g.caves[i] {
            let previous = f64::from(contact[1] - contact[0]);
            for y in contact.iter_mut() {
                let rigid = old.unwarp(f64::from(*y), old_reference) + (reference - old_reference);
                *y = next.map(rigid, reference, false) as f32;
            }
            void_change += f64::from(contact[1] - contact[0]) - previous;
        }
        if let Some(first) = g.caves[i].first() {
            g.floor = g.floor.min(first[0]);
        }
        g.root_strain.insert(i, next);
    }
    (uplift, void_change)
}
