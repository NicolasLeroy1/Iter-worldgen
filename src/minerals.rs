//! Sparse fracture mineralization. The seam follows the displaced host rock;
//! prisms rooted in it use the same dimensions for volume samples and survey facets.
use crate::{
    grid::Grid,
    recipe::{hash, Pass},
    voxel::column,
};
use glam::{DVec2, DVec3};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) const MINERAL: u8 = 22;

#[derive(Clone)]
pub(crate) struct Seam {
    // Elevation in the host column's undisplaced frame.
    pub(crate) level: f64,
    bearing: f64,
    key: u32,
    growth: f64,
    clearance: f64,
}

#[derive(Clone, Default)]
pub(crate) struct Deposit {
    pub(crate) seams: BTreeMap<usize, Seam>,
    fronts: BTreeMap<(i32, i32, u32), Vec<(usize, i8)>>,
}

fn unit(k: u32) -> f64 {
    f64::from(k) / f64::from(u32::MAX)
}

impl Deposit {
    pub(crate) fn advance(
        &mut self,
        g: &Grid,
        op: &Pass,
        weights: &[f32],
        cells: &[usize],
        seed: u32,
    ) -> usize {
        let [sx, sz] = g.local_point(op.x, op.z);
        let distance = |i: usize| {
            let (x, z) = g.pos(i);
            (x - sx).hypot(z - sz)
        };
        let axis = op.axis();
        let bearing = f64::from(op.bearing).to_radians();
        let source = (op.x, op.z, op.bearing);
        let created_before = self.seams.len();
        let mut tips = match self.fronts.remove(&source) {
            Some(tips) => tips,
            None => {
                let Some(&i) = cells
                    .iter()
                    .filter(|&&i| weights[i] > 0.05)
                    .min_by(|&&a, &&b| distance(a).total_cmp(&distance(b)))
                else {
                    return 0;
                };
                self.nucleate(g, i, bearing, seed, None);
                vec![(i, -1), (i, 1)]
            }
        };
        let mut next = Vec::new();
        for (i, direction) in tips.drain(..) {
            let (col, row) = ((i % g.width) as i32, (i / g.width) as i32);
            let mut candidates = Vec::new();
            for dz in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (x, z) = (col + dx, row + dz);
                    if x < 0 || z < 0 || x >= g.width as i32 || z >= g.height as i32 {
                        continue;
                    }
                    let j = z as usize * g.width + x as usize;
                    if weights[j] <= 0.05 || self.seams.contains_key(&j) {
                        continue;
                    }
                    let align = (dx as f32 * axis.0 + dz as f32 * axis.1) * f32::from(direction)
                        / (dx as f32).hypot(dz as f32);
                    if align < 0.24 {
                        continue;
                    }
                    let score = align as f64
                        + 0.30 * unit(hash(x, z, seed))
                        + 0.24 * f64::from(1. - g.cohesion[j])
                        + if g.caves[j].is_empty() { 0. } else { 0.22 };
                    candidates.push((score, j));
                }
            }
            candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
            let parent_level = self.seams[&i].level + f64::from(g.displacement[i]);
            let joins = if hash(col, row, seed).is_multiple_of(9) && next.len() < 4 {
                2
            } else {
                1
            };
            for (_, j) in candidates.into_iter().take(joins) {
                self.nucleate(g, j, bearing, seed, Some(parent_level));
                next.push((j, direction));
            }
        }
        self.fronts.insert(source, next);
        for (&i, seam) in &mut self.seams {
            if weights[i] > 0. {
                let supply = f64::from(weights[i] * op.strength.sqrt())
                    / (1. + f64::from(distance(i)) / 90.);
                seam.growth += (1. - seam.growth) * (0.075 * supply).min(1.);
            }
        }
        self.seams.len() - created_before
    }

    fn nucleate(&mut self, g: &Grid, i: usize, bearing: f64, seed: u32, previous: Option<f64>) {
        self.seams.entry(i).or_insert_with(|| {
            let key = hash((i % g.width) as i32, (i / g.width) as i32, seed);
            let roof = f64::from(g.top(i));
            let preferred = previous.unwrap_or(roof - 0.8);
            let opening = column::centre_voids(g, i).into_iter().min_by(|a, b| {
                (f64::from(a[0]) - preferred)
                    .abs()
                    .total_cmp(&(f64::from(b[0]) - preferred).abs())
            });
            let (base, clearance) = if let Some([floor, ceiling]) = opening {
                (f64::from(floor), f64::from(ceiling - floor))
            } else {
                // Veins stay in the host horizon as slopes rise, breaking daylight on cut faces.
                (
                    (preferred + (unit(key) - 0.5) * f64::from(g.pitch) * 0.14).min(roof - 0.4),
                    40.,
                )
            };
            Seam {
                level: base - f64::from(g.displacement[i]),
                clearance,
                key,
                growth: 0.,
                bearing,
            }
        });
    }

    pub(crate) fn swap_columns(&mut self, a: usize, b: usize) {
        crate::grid::swap_sparse(&mut self.seams, a, b);
        for tips in self.fronts.values_mut() {
            for (i, _) in tips {
                if *i == a {
                    *i = b;
                } else if *i == b {
                    *i = a;
                }
            }
        }
    }

    pub(crate) fn survey(&self, g: &Grid) -> Value {
        let mut triangles = Vec::new();
        let mut seams = Vec::new();
        for (&i, seam) in &self.seams {
            let section = seam.profile(g, i);
            seams.push(json!([
                i,
                section.base.y,
                section.width,
                section.slope,
                section.axis.x,
                section.axis.y
            ]));
            for prism in section.prisms {
                let material = if seam.key % 5 == 0 {
                    "quartz"
                } else {
                    "amethyst"
                };
                let poly = prism.vertices();
                for k in 0..6 {
                    let j = (k + 1) % 6;
                    for [a, b, c] in [
                        [k, 6 + k, 6 + j],
                        [k, 6 + j, j],
                        [6 + k, 12, 6 + j],
                        [0, k, j],
                    ] {
                        if a != b && a != c {
                            triangles.push(json!([
                                poly[a].to_array(),
                                poly[b].to_array(),
                                poly[c].to_array(),
                                material
                            ]));
                        }
                    }
                }
            }
        }
        json!({"seams":seams,"triangles":triangles})
    }
}

pub(crate) struct Profile {
    base: DVec3,
    width: f64,
    slope: f64,
    axis: DVec2,
    prisms: Vec<Prism>,
}

impl Profile {
    pub(crate) fn material(&self, point: DVec3, host: u8) -> Option<u8> {
        let p = point - self.base;
        let across = p.x * self.axis.x + p.z * self.axis.y;
        let in_host = host > 0 && host <= 11 && (p.y - self.slope * across).abs() <= self.width;
        (in_host || self.prisms.iter().any(|c| c.contains(point))).then_some(MINERAL)
    }
}

impl Seam {
    pub(crate) fn profile(&self, g: &Grid, i: usize) -> Profile {
        let [cx, cz] = column::corner(g, i);
        let pitch = f64::from(g.pitch);
        let base = DVec3::new(
            cx + pitch * 0.5,
            self.level + f64::from(g.displacement[i]),
            cz + pitch * 0.5,
        );
        let width = (0.45 + 1.6 * self.growth).min(pitch * 0.35);
        let axis = DVec2::new(self.bearing.cos(), self.bearing.sin());
        let slope = 0.25;
        let is_solid = |p: DVec3| -> bool {
            let mat = crate::voxel::detail::Column::at(g, i, p.x, p.z).material(g, i, p.y);
            mat > 0 && mat <= 11
        };
        let probe = (pitch * 0.35).clamp(0.4, 2.5);
        let mut cavity_normal = DVec3::ZERO;
        for dir in [
            DVec3::Y,
            -DVec3::Y,
            DVec3::X,
            -DVec3::X,
            DVec3::Z,
            -DVec3::Z,
        ] {
            if !is_solid(base + dir * probe) {
                cavity_normal += dir;
            }
        }
        let default_dir = if cavity_normal.length_squared() > 0.01 {
            cavity_normal.normalize()
        } else {
            DVec3::Y
        };
        let mut prisms = Vec::new();
        for k in 0..(1 + self.key % 3) {
            let key = hash(k as i32, 1, self.key);
            let angle = unit(key) * std::f64::consts::TAU;
            let spread = 0.21 * pitch * unit(key.rotate_left(11));
            let x = spread * angle.cos();
            let z = spread * angle.sin();
            let h = ((6. + 24. * unit(key.rotate_left(13))) * self.growth).min(self.clearance);
            if h <= 0.01 {
                continue;
            }
            let r = (h * (0.13 + 0.12 * unit(key))).min(0.16 * pitch);
            let splay = 0.35 * unit(key.rotate_left(7));
            let prism_dir = (default_dir
                + DVec3::new(angle.cos() * splay, 0., angle.sin() * splay))
            .normalize();
            let p_base = base + DVec3::new(x, slope * (x * axis.x + z * axis.y) - 0.15, z);
            // Require supporting host rock at the prism's root so eroded rock never leaves floating crystals.
            if !is_solid(p_base - prism_dir * 0.25) && !is_solid(p_base) {
                continue;
            }
            let ref_axis = if prism_dir.y.abs() < 0.9 {
                DVec3::Y
            } else {
                DVec3::X
            };
            let u = prism_dir.cross(ref_axis).normalize();
            let v = prism_dir.cross(u).normalize();
            prisms.push(Prism {
                base: p_base,
                dir: prism_dir,
                u,
                v,
                height: h,
                radius: r,
                angle,
            });
        }
        Profile {
            base,
            width,
            slope,
            axis,
            prisms,
        }
    }
}

struct Prism {
    base: DVec3,
    dir: DVec3,
    u: DVec3,
    v: DVec3,
    height: f64,
    radius: f64,
    angle: f64,
}
impl Prism {
    fn ring(&self, t: f64, k: usize) -> DVec3 {
        let size = self.radius * ((1. - t) / 0.28).clamp(0., 1.);
        let a = self.angle + k as f64 * std::f64::consts::TAU / 6.;
        self.base + self.dir * (self.height * t) + (self.u * a.cos() + self.v * a.sin()) * size
    }
    fn vertices(&self) -> [DVec3; 13] {
        std::array::from_fn(|k| match k {
            0..=5 => self.ring(0., k),
            6..=11 => self.ring(0.72, k - 6),
            _ => self.ring(1., 0),
        })
    }
    fn contains(&self, point: DVec3) -> bool {
        let p = point - self.base;
        let t = p.dot(self.dir) / self.height;
        if !(0. ..=1.).contains(&t) {
            return false;
        }
        let q = DVec2::new(p.dot(self.u), p.dot(self.v));
        let sector = std::f64::consts::TAU / 6.;
        let a = (q.y.atan2(q.x) - self.angle).rem_euclid(sector) - sector / 2.;
        q.length() * a.cos() <= self.radius * (sector / 2.).cos() * ((1. - t) / 0.28).min(1.)
    }
}
