//! Material queries in world metres. Each request allocates only its sampled window.
pub(crate) mod column;
pub(crate) mod detail;
pub(crate) mod fracture;
pub(crate) mod octree;
pub(crate) mod substrate;
pub(crate) mod surface;
mod settlements;
use crate::{
    ecology::{Plant, Species},
    grid::Grid,
    recipe::{Form, MATERIALS},
};
use glam::DVec3;
use serde::Deserialize;

pub const WATER: u8 = 12;
pub const WOOD: u8 = 13;
pub const ROOT: u8 = 14;
pub const FOLIAGE: u8 = 15;
pub const FUNGUS: u8 = 16;
pub const HERBS: u8 = 17;
pub fn material_names() -> Vec<&'static str> {
    let mut names = vec!["air"];
    names.extend(MATERIALS);
    names.extend(["water","wood","root","foliage","fungus","herbs","masonry","roof","paving","crops","crystal"]);
    names
}
// Temporary air marker protects enclosed galleries from above-ground vegetation.
const CAVITY_AIR: u8 = 254;
const LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub origin: [f64; 3],
    pub size: [usize; 3],
    pub pitch: f64,
}
impl Window {
    pub fn count(&self) -> Result<usize, String> {
        count(self.origin, self.size, [self.pitch; 3])
    }
}
fn count(origin: [f64; 3], size: [usize; 3], spacing: [f64; 3]) -> Result<usize, String> {
    for k in 0..3 {
        let p = spacing[k];
        let last = origin[k] + (size[k].saturating_sub(1) as f64) * p;
        let distinct = p > 0. && origin[k] + p > origin[k] && last + p > last;
        if size[k] == 0 || !distinct || !(last + p).is_finite() {
            return Err(
                "Voxel size and spacing must define distinct, finite sample centres".into(),
            );
        }
    }
    size.into_iter()
        .try_fold(1usize, |a, b| a.checked_mul(b).filter(|n| *n <= LIMIT))
        .ok_or_else(|| "Voxel window exceeds 64 Mi cells".into())
}

pub(crate) fn geology(g: &Grid, i: usize, y: f64, ray: Option<&substrate::Ray<'_>>) -> u8 {
    let Some(ray) = ray else {
        return g.column_voxel(i, y);
    };
    let column_y = y - ray.relief;
    if column_y > f64::from(g.bed[i]) {
        return g.column_voxel(i, column_y);
    }
    ray.rock(g, i, y)
}

struct Tile {
    origin: DVec3,
    size: [usize; 3],
    step: DVec3,
    data: Vec<u8>,
    cap: Option<(DVec3, f64, Vec<f32>)>,
    cavern: bool,
}
impl Tile {
    fn paint(&mut self, lo: DVec3, hi: DVec3, material: u8, contains: impl Fn(DVec3) -> bool) {
        let (lo, hi) = if let Some((at, _, _)) = &self.cap {
            (
                DVec3::new(lo.x.min(at.x), lo.y, lo.z.min(at.z)),
                DVec3::new(hi.x.max(at.x), hi.y, hi.z.max(at.z)),
            )
        } else {
            (lo, hi)
        };
        let first = ((lo - self.origin) / self.step).ceil().max(DVec3::ZERO);
        let last = ((hi - self.origin) / self.step).floor();
        if (0..3).any(|k| last[k] < first[k] || first[k] >= self.size[k] as f64) {
            return;
        }
        let end: [usize; 3] = std::array::from_fn(|k| (last[k] as usize).min(self.size[k] - 1));
        for z in first.z as usize..=end[2] {
            for y in first.y as usize..=end[1] {
                for x in first.x as usize..=end[0] {
                    let i = (z * self.size[1] + y) * self.size[0] + x;
                    let old = self.data[i];
                    if !(material == ROOT && old != WOOD
                        || self.cavern && old == CAVITY_AIR
                        || matches!(old, 0 | WATER | FOLIAGE | HERBS))
                    {
                        continue;
                    }
                    let mut point =
                        self.origin + DVec3::new(x as f64, y as f64, z as f64) * self.step;
                    if let Some((at, yaw, profile)) = &self.cap {
                        let dx = point.x - at.x;
                        let dz = point.z - at.z;
                        let sector = (dz.atan2(dx) + yaw).rem_euclid(std::f64::consts::TAU)
                            / std::f64::consts::TAU
                            * profile.len() as f64;
                        let k = sector.floor() as usize % profile.len();
                        let radius = f64::from(profile[k])
                            + sector.fract()
                                * f64::from(profile[(k + 1) % profile.len()] - profile[k]);
                        if radius <= 0. {
                            continue;
                        }
                        point.x = at.x + dx / radius;
                        point.z = at.z + dz / radius;
                    }
                    if contains(point) {
                        self.data[i] = material;
                    }
                }
            }
        }
    }
    fn limb(&mut self, a: DVec3, b: DVec3, ra: f64, rb: f64, material: u8) {
        let extent = DVec3::splat(ra.max(rb));
        let axis = b - a;
        let length = axis.length_squared();
        self.paint(a.min(b) - extent, a.max(b) + extent, material, |p| {
            let projection = if length > 0. {
                (p - a).dot(axis) / length
            } else {
                0.
            };
            if material == WOOD && projection < 0. {
                // A short, rounded shoulder closes the proximal end of a shoot.
                let radial = (p - a) - projection * axis;
                return radial.length_squared() + 6.25 * projection.powi(2) * length <= ra * ra;
            }
            let t = projection.clamp(0., 1.);
            p.distance_squared(a + t * axis) <= (ra + (rb - ra) * t).powi(2)
        });
    }
    fn ellipsoid(&mut self, centre: DVec3, r: DVec3, mat: u8) {
        if r.min_element() > 0. {
            self.paint(centre - r, centre + r, mat, |p| {
                ((p - centre) / r).length_squared() <= 1.
            });
        }
    }
    fn small_plant(&mut self, at: DVec3, p: &Plant) {
        let h = f64::from(p.height);
        let r = f64::from(p.radius);
        let (s, c) = f64::from(p.bearing).to_radians().sin_cos();
        let pos = |x: f64, y: f64, z: f64| {
            at + DVec3::new(r * (x * c + z * s), h * y, r * (z * c - x * s))
        };
        let crown = |x: f64, y: f64, z: f64| DVec3::new(x * r, y * h, z * r);
        match p.form {
            Form::Windswept => {
                self.limb(at, pos(0., 0.74, -0.46), r * 0.12, r * 0.04, WOOD);
                for i in 0..(3 + 3 * p.stage) {
                    let k = f64::from(i);
                    let x = if i % 2 == 0 { 0.29 } else { -0.29 };
                    let y = 0.28 + 0.048 * k;
                    let tip = pos(x, y + 0.24, -0.28 - k * 0.063);
                    self.limb(pos(0., y, -0.2), tip, r * 0.05, r * 0.015, WOOD);
                    self.ellipsoid(tip, crown(0.31, 0.10, 0.31), FOLIAGE);
                }
            }
            Form::Weeping => {
                self.limb(at, pos(0., 0.80, 0.), r * 0.18, r * 0.04, WOOD);
                let count = 4 + 2 * p.stage;
                for i in 0..count {
                    let a = f64::from(i) * std::f64::consts::TAU / f64::from(count);
                    let tip = pos(0.55 * a.cos(), 0.77, 0.55 * a.sin());
                    self.limb(pos(0., 0.32, 0.), tip, r * 0.07, r * 0.023, WOOD);
                    self.ellipsoid(tip, crown(0.39, 0.21, 0.39), FOLIAGE);
                    for j in -2..=2 {
                        let b = a + f64::from(j) * 0.12;
                        self.ellipsoid(
                            pos(0.82 * b.cos(), 0.60, 0.82 * b.sin()),
                            crown(0.047, 0.27, 0.047),
                            FOLIAGE,
                        );
                    }
                }
            }
            Form::Shelves => {
                self.limb(at, pos(0., 0.93, 0.), r * 0.18, r * 0.04, FUNGUS);
                let count = 3 + 2 * p.stage;
                for i in 0..count {
                    let t = f64::from(i) / f64::from(count);
                    let a = 2.40 * f64::from(i);
                    let radius = 0.60 - 0.33 * t;
                    self.ellipsoid(
                        pos(
                            0.73 * radius * a.cos(),
                            0.27 + 0.76 * t,
                            0.73 * radius * a.sin(),
                        ),
                        crown(radius, 0.07, radius * 0.87),
                        FUNGUS,
                    );
                }
            }
            Form::Bell => {
                let stalk = [
                    (0., 0., 0., 0.18),
                    (-0.11, 0.22, 0.07, 0.105),
                    (-0.18, 0.41, 0.13, 0.082),
                    (-0.10, 0.61, 0.09, 0.075),
                    (0., 0.83, 0., 0.12),
                    (0., 0.88, 0., 0.13),
                ];
                for segment in stalk.windows(2) {
                    let (x, y, z, radius) = segment[0];
                    let (nx, ny, nz, next_radius) = segment[1];
                    self.limb(pos(x, y, z), pos(nx, ny, nz), radius * r, next_radius * r, FUNGUS);
                }
                let rim = crate::ecology::bell_rim(p.stage);
                let yaw = f64::from(p.bearing).to_radians();
                self.paint(
                    pos(0., rim - 0.21, 0.) - DVec3::new(r, 0., r),
                    pos(0., 1., 0.) + DVec3::new(r, 0., r),
                    FUNGUS,
                    |p| {
                        let d = p - at;
                        let angle = d.z.atan2(d.x) + yaw;
                        let fold = 12. * angle + 0.60 * (3. * angle).sin();
                        let lobe = 0.5 + 0.5 * fold.cos();
                        let u = d.x.hypot(d.z) / (r * (0.95 + 0.05 * lobe));
                        if u > 1. {
                            return false;
                        }
                        let depth = 0.060 + 0.020 * (3. * angle + 1.).sin() + 0.014 * (5. * angle).cos();
                        let wave = 0.025 * (angle + 0.8).sin() * u.powi(2) - depth * lobe.powi(2) * u.powi(3);
                        let gill = (0.5 + 0.5 * (2. * fold + 0.55 * u).cos()).powi(3);
                        let lower = rim - 0.032 + (0.85 - rim + 0.032) * (1. - u.powf(1.4))
                            - 0.055 * gill * (6. * u).min(1.) * (0.35 + 0.65 * u);
                        let upper = rim + (1. - rim) * (1. - u * u).sqrt();
                        let y = d.y / h - wave;
                        lower <= y && y <= upper
                    },
                );
            }
            _ => {
                let tree = p.species == Species::Tree;
                let material = if tree { WOOD } else { FUNGUS };
                self.limb(at, at + DVec3::Y * h * 0.8, r * 0.14, r * 0.047, material);
                let thickness = h * if tree { 0.33 } else { 0.18 };
                self.ellipsoid(
                    at + DVec3::Y * (h - thickness),
                    DVec3::new(r, thickness, r),
                    if tree { FOLIAGE } else { FUNGUS },
                );
            }
        }
    }

    fn plants(&mut self, g: &Grid) {
        let [ox, oz] = g.world_origin(false);
        for (i, p) in g.ecology.stems() {
            let at = DVec3::new(
                ox + (i % g.width) as f64 * f64::from(g.pitch) + f64::from(p.offset_m[0]),
                g.local_surface(i, p.offset_m).into(),
                oz + (i / g.width) as f64 * f64::from(g.pitch) + f64::from(p.offset_m[1]),
            );
            if let Some(rows) = g.joints_for(i, p) {
                let (s, c) = f64::from(p.bearing).to_radians().sin_cos();
                let point = |j: &[f32; 7]| {
                    at + DVec3::new(
                        c * f64::from(j[1]) + s * f64::from(j[3]),
                        j[2].into(),
                        c * f64::from(j[3]) - s * f64::from(j[1]),
                    )
                };
                for j in rows.iter().skip(1) {
                    let parent = &rows[j[0] as usize];
                    let r0 = if j[0] == 0. {
                        parent[4]
                    } else {
                        parent[4].min(j[4] * 1.65)
                    };
                    self.limb(
                        point(parent),
                        point(j),
                        r0.into(),
                        j[4].into(),
                        if j[6] < 0. { ROOT } else { WOOD },
                    );
                    self.ellipsoid(
                        point(j),
                        DVec3::new(1., 0.78, 1.) * f64::from(j[5]),
                        FOLIAGE,
                    );
                }
            } else {
                if !p.cap_profile.is_empty() {
                    self.cap = Some((at, f64::from(p.bearing).to_radians(), p.cap_profile.clone()));
                }
                self.small_plant(at, p);
                self.cap = None;
            }
        }
    }
}

pub fn sample(g: &Grid, window: Window) -> Result<Vec<u8>, String> {
    raster(g, window.origin, window.size, [window.pitch; 3], true)
}
pub(crate) fn raster(
    g: &Grid,
    origin: [f64; 3],
    size: [usize; 3],
    spacing: [f64; 3],
    living: bool,
) -> Result<Vec<u8>, String> {
    let n = count(origin, size, spacing)?;
    let [ox, oz] = g.world_origin(true);
    let pitch = f64::from(g.pitch);
    let mut data = vec![0u8; n];
    let slice_stride = size[0] * size[1];
    let workers = if size[2] >= 8 && n >= 8192 {
        std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .clamp(1, 8)
            .min(size[2])
    } else {
        1
    };
    let rows_per_chunk = size[2].div_ceil(workers).max(1);
    let chunk_bytes = rows_per_chunk * slice_stride;
    let mut has_cavities = false;

    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for (chunk_idx, out_chunk) in data.chunks_mut(chunk_bytes).enumerate() {
            let z_start = chunk_idx * rows_per_chunk;
            let z_len = out_chunk.len() / slice_stride;
            handles.push(scope.spawn(move || {
                let mut local_cavities = false;
                for dz in 0..z_len {
                    let z = z_start + dz;
                    let pz = origin[2] + z as f64 * spacing[2];
                    let row = ((pz - oz) / pitch).floor();
                    if row < 0. || row >= g.height as f64 {
                        continue;
                    }
                    for x in 0..size[0] {
                        let px = origin[0] + x as f64 * spacing[0];
                        let col = ((px - ox) / pitch).floor();
                        if col < 0. || col >= g.width as f64 {
                            continue;
                        }
                        let i = row as usize * g.width + col as usize;
                        let column = detail::Column::at(g, i, px, pz);
                        let surface = column.layers.top();
                        let [cx, cz] = column::corner(g, i);
                        let pools = if living {
                            g.pools
                                .at(i, px - cx, pz - cz)
                                .map(|p| p.collect::<Vec<_>>())
                        } else {
                            None
                        };
                        let head = g.top(i) as f64 + f64::from(g.water[i]);
                        let grass = g.ecology.cover_at(i, px - cx, pz - cz)[0];
                        let seam = g.minerals.seams.get(&i).map(|s| s.profile(g, i));
                        for j in 0..size[1] {
                            let y = origin[1] + j as f64 * spacing[1];
                            let mut m = column.material(g, i, y);
                            if let Some(material) =
                                seam.as_ref().and_then(|s| s.material(DVec3::new(px, y, pz), m))
                            {
                                m = material;
                            }
                            let wet = |y| {
                                pools.as_ref().map_or_else(
                                    || g.water[i] > 0. && y > surface && y <= head,
                                    |p| p.iter().any(|&(bottom, head, _)| bottom <= y && y < head),
                                )
                            };
                            if living && m == 0 && wet(y) {
                                m = WATER;
                            } else if living && m == 0 && y < surface {
                                m = CAVITY_AIR;
                                local_cavities = true;
                            } else if living && m == 0 && y > surface {
                                if g.is_below_sea(y) {
                                    m = WATER;
                                } else if y <= surface + 0.65 * f64::from(grass) {
                                    m = HERBS;
                                }
                            }
                            out_chunk[(dz * size[1] + j) * size[0] + x] = m;
                        }
                    }
                }
                local_cavities
            }));
        }
        for handle in handles {
            if let Ok(found) = handle.join() {
                has_cavities |= found;
            }
        }
    });

    let mut tile = Tile {
        origin: origin.into(),
        size,
        step: spacing.into(),
        data,
        cap: None,
        cavern: false,
    };
    if living {
        tile.plants(g);
        tile.settlements(g);
        if has_cavities {
            for m in &mut tile.data {
                if *m == CAVITY_AIR {
                    *m = 0;
                }
            }
        }
    }
    Ok(tile.data)
}
pub(crate) fn nrrd(
    g: &Grid,
    origin: [f64; 3],
    size: [usize; 3],
    spacing: [f64; 3],
    living: bool,
) -> Result<Vec<u8>, String> {
    let mut payload = raster(g, origin, size, spacing, living)?;
    let [x, y, z] = size;
    let [ox, oy, oz] = origin;
    let [dx, dy, dz] = spacing;
    let names = material_names();
    let palette = if living || !g.minerals.seams.is_empty() {
        names.join(" ")
    } else {
        names[..=MATERIALS.len()].join(" ")
    };
    let mut out=format!("NRRD0005\ntype: uint8\ndimension: 3\nspace dimension: 3\nsizes: {x} {y} {z}\nspace directions: ({dx},0,0) (0,{dy},0) (0,0,{dz})\nspace origin: ({ox},{oy},{oz})\nencoding: raw\nmaterials:={palette}\n\n").into_bytes();
    out.append(&mut payload);
    Ok(out)
}
