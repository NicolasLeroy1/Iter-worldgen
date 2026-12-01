//! Coarse marker-and-cell tank in local tangent, vertical and inward coordinates.
//! Freeze the highest sustained contact with a spherical impermeable boundary.
use crate::{
    protocol::{floats, unpack},
    recipe::{hash, smooth},
};
use glam::Vec3;
use serde::Deserialize;
use serde_json::{json, Value};

const H: f32 = 7.;
const DT: f32 = 0.125;
const NX: usize = 63;
const NY: usize = 24;
const NZ: usize = 29;
const SLAB: usize = NX * NY;
const COUNT: usize = SLAB * NZ;
const AXES: [usize; 3] = [1, NX, SLAB];
const ORIGIN: Vec3 = Vec3::new(-217., -35., -147.);
const AIR: u8 = 0;
const WATER: u8 = 1;
const SOLID: u8 = 2;
fn front(radius: f32, p: Vec3) -> f32 {
    let rr = p.x * p.x + p.y * p.y;
    rr / (radius + (radius * radius - rr).max(0.).sqrt())
}
fn floor(bed: &[f32], p: Vec3) -> f32 {
    let q = (p - ORIGIN) / H;
    bed[(q.z.floor() as isize).clamp(0, NZ as isize - 1) as usize * NX
        + (q.x.floor() as isize).clamp(0, NX as isize - 1) as usize]
}
fn index(q: Vec3) -> usize {
    q.x.floor() as usize + NX * q.y.floor() as usize + SLAB * q.z.floor() as usize
}
fn corner(c: usize, f: Vec3) -> (usize, f32) {
    let (x, y, z) = (c & 1, (c >> 1) & 1, c >> 2);
    (
        x + y * NX + z * SLAB,
        (if x == 1 { f.x } else { 1. - f.x })
            * (if y == 1 { f.y } else { 1. - f.y })
            * (if z == 1 { f.z } else { 1. - f.z }),
    )
}
fn bound(p: Vec3) -> Vec3 {
    p.clamp(
        ORIGIN + Vec3::splat(H + 0.3),
        ORIGIN + Vec3::new((NX - 1) as f32, (NY - 1) as f32, (NZ - 1) as f32) * H
            - Vec3::splat(0.3),
    )
}
#[derive(Deserialize)]
struct Input {
    radius: f32,
    incident: [f32; 2],
    bed: String,
    variation: i64,
    relief: f32,
    strength: f32,
}
struct Tank {
    state: Vec<u8>,
    mass: Vec<u32>,
    momentum: Vec<Vec3>,
    face: Vec<Vec3>,
    velocity: Vec<Vec3>,
    delta: Vec<Vec3>,
    fluid: Vec<usize>,
    p: Vec<Vec3>,
    v: Vec<Vec3>,
}
impl Tank {
    fn step(&mut self, bed: &[f32], radius: f32) -> [f32; 2] {
        for i in self.fluid.drain(..) {
            self.state[i] = AIR;
            self.mass[i] = 0;
            self.momentum[i] = Vec3::ZERO
        }
        let gravity = Vec3::new(0., -9.81 * DT, 0.);
        for (k, p) in self.p.iter().enumerate() {
            let i = index((*p - ORIGIN) / H);
            if self.state[i] == SOLID {
                continue;
            }
            if self.state[i] == AIR {
                self.state[i] = WATER;
                self.fluid.push(i)
            }
            self.mass[i] += 1;
            self.momentum[i] += self.v[k] + gravity;
        }
        for &i in &self.fluid {
            self.momentum[i] /= self.mass[i] as f32;
        }
        self.face.fill(Vec3::ZERO);
        for &i in &self.fluid {
            for (axis, &d) in AXES.iter().enumerate() {
                let v = self.momentum[i][axis];
                if self.state[i + d] != SOLID {
                    self.face[i][axis] = if self.state[i + d] == WATER {
                        0.5 * (v + self.momentum[i + d][axis])
                    } else {
                        v
                    }
                }
                if self.state[i - d] == AIR {
                    self.face[i - d][axis] = v;
                }
            }
        }
        let mut pressure = [0., 0.];
        for it in 0..15 {
            for j in 0..self.fluid.len() {
                let i = self.fluid[if it % 2 == 0 {
                    j
                } else {
                    self.fluid.len() - 1 - j
                }];
                let mut div = 0.;
                let mut faces = 0;
                for (a, &d) in AXES.iter().enumerate() {
                    div += self.face[i][a] - self.face[i - d][a];
                    faces +=
                        (self.state[i + d] != SOLID) as i32 + (self.state[i - d] != SOLID) as i32;
                }
                if it == 0 {
                    pressure[0] += div.abs()
                }
                if it == 14 {
                    pressure[1] += div.abs()
                }
                if faces == 0 {
                    continue;
                }
                let dp = -1.45 * div / faces as f32;
                for (a, &d) in AXES.iter().enumerate() {
                    if self.state[i - d] != SOLID {
                        self.face[i - d][a] -= dp
                    }
                    if self.state[i + d] != SOLID {
                        self.face[i][a] += dp
                    }
                }
            }
        }
        for &i in &self.fluid {
            let v = 0.5
                * (self.face[i]
                    + Vec3::new(
                        self.face[i - 1].x,
                        self.face[i - NX].y,
                        self.face[i - SLAB].z,
                    ));
            self.velocity[i] = v;
            self.delta[i] = v - self.momentum[i];
        }
        for k in 0..self.p.len() {
            let q = (self.p[k] - ORIGIN) / H - Vec3::splat(0.5);
            let base = index(q);
            let f = q - q.floor();
            let (mut w, mut pic, mut delta) = (0., Vec3::ZERO, Vec3::ZERO);
            for c in 0..8 {
                let (off, weight) = corner(c, f);
                let i = base + off;
                if self.state[i] == WATER {
                    w += weight;
                    pic += self.velocity[i] * weight;
                    delta += self.delta[i] * weight;
                }
            }
            let mut v = self.v[k] + gravity;
            if w > 0.001 {
                v = (v + delta / w).lerp(pic / w, 0.12)
            }
            let mut p = self.p[k] + v * DT;
            let limit = front(radius, p) - 0.25;
            if p.z > limit {
                let n = Vec3::new(p.x, p.y, p.z - radius).normalize();
                p += n * ((p.z - limit) / (-n.z).max(0.8));
                v -= n * v.dot(n).min(0.);
            }
            let bottom = floor(bed, p) + 0.3;
            if p.y < bottom {
                p.y = bottom;
                v.y = v.y.max(0.)
            }
            let bounded = bound(p);
            for a in 0..3 {
                if p[a] != bounded[a] {
                    v[a] = 0.;
                }
            }
            self.p[k] = bounded;
            self.v[k] = v;
        }
        pressure
    }
}
pub fn simulate(request: Value) -> Result<Value, String> {
    let s: Input = serde_json::from_value(request).map_err(|e| e.to_string())?;
    if !(240. ..=100000.).contains(&s.radius)
        || !(0.1..=4.).contains(&s.relief)
        || !(0.1..=3.).contains(&s.strength)
    {
        return Err("Invalid sphere, relief or incident strength".into());
    }
    let length = s.incident[0].hypot(s.incident[1]);
    if !(0.95..=1.05).contains(&length) {
        return Err("Supply a unit incident direction".into());
    }
    let bed = unpack(&s.bed, NX * NZ)?;
    if bed.iter().any(|&v| !(-27. ..=10000.).contains(&v)) {
        return Err("Invalid tank bed".into());
    }
    let mut t = Tank {
        state: vec![AIR; COUNT],
        mass: vec![0; COUNT],
        momentum: vec![Vec3::ZERO; COUNT],
        face: vec![Vec3::ZERO; COUNT],
        velocity: vec![Vec3::ZERO; COUNT],
        delta: vec![Vec3::ZERO; COUNT],
        fluid: vec![],
        p: vec![],
        v: vec![],
    };
    for z in 0..NZ {
        for y in 0..NY {
            for x in 0..NX {
                let p = ORIGIN + (Vec3::new(x as f32, y as f32, z as f32) + Vec3::splat(0.5)) * H;
                if x == 0
                    || x == NX - 1
                    || y == 0
                    || y == NY - 1
                    || z == 0
                    || z == NZ - 1
                    || p.y < bed[z * NX + x]
                    || p.z > front(s.radius, p)
                {
                    t.state[x + y * NX + z * SLAB] = SOLID
                }
            }
        }
    }
    let mut state = hash(0, 0, s.variation as u32);
    let mut random = || {
        state = 1664525u32.wrapping_mul(state).wrapping_add(1013904223);
        state as f32 / u32::MAX as f32 * 2. - 1.
    };
    let phase = random() * 10.;
    let spacing = H * 0.56;
    let mut origins = vec![];
    let [east, inward] = s.incident;
    for iz in 0..(142. / spacing).ceil() as usize {
        for ix in 0..(406. / spacing).ceil() as usize {
            let x = -203. + (ix as f32 + 0.5) * spacing;
            let z = -134. + (iz as f32 + 0.5) * spacing;
            let base = Vec3::new(x, 0., z);
            if z > front(s.radius, base) {
                continue;
            }
            let along = x * east + z * inward;
            let across = x * inward - z * east;
            let beam = (-((across + 32. + phase) / 68.).powi(2)).exp()
                + 0.55 * (-((across - 78.) / 29.).powi(2)).exp();
            let energy = beam
                * (-((along + 59. + 8. * (across * 0.028 + phase).sin()) / 23.).powi(2)).exp()
                * s.relief.powf(0.2)
                * s.strength;
            let bottom = floor(&bed, base);
            let top = (39. * energy).min(ORIGIN.y + (NY - 1) as f32 * H);
            for iy in 0..((top - bottom) / spacing).ceil() as usize {
                let y = bottom + (iy as f32 + 0.5) * spacing;
                if y > top {
                    continue;
                }
                let p = bound(
                    Vec3::new(x, y, z)
                        + Vec3::new(random() * 0.15, random() * 0.12, random() * 0.15) * spacing,
                );
                let v = (7. * beam + 46. * energy)
                    * smooth(-117., -69., along)
                    * (1. - smooth(-37., -6., along));
                t.p.push(p);
                t.v.push(Vec3::new(east * v, 0., inward * v));
                origins.push(p.x);
            }
        }
    }
    let (mut best, mut peak, mut steps, mut pressure) = (-1., 0, 0, [0.; 2]);
    let mut frozen = (vec![], vec![]);
    for tick in 0..46 {
        let residual = t.step(&bed, s.radius);
        steps += 1;
        if tick < 12 || tick % 2 != 0 {
            continue;
        }
        let score: f64 =
            t.p.iter()
                .filter(|p| p.y > 5. && front(s.radius, **p) - p.z < 1.6 * H)
                .map(|p| (p.y * p.y) as f64)
                .sum();
        if score > best {
            peak = tick;
            best = score;
            frozen.0.clone_from(&t.p);
            frozen.1.clone_from(&t.v);
            pressure = residual;
        } else if tick - peak >= 8 {
            break;
        }
    }
    let (mut occupancy, mut load, mut tracer, mut ceiling) = (
        vec![0.; COUNT],
        vec![0.; SLAB],
        vec![Vec3::ZERO; SLAB],
        vec![0.; NX],
    );
    let parcel = spacing.powi(3);
    for (k, p) in frozen.0.iter().enumerate() {
        let q = (*p - ORIGIN) / H;
        let i = index(q);
        let f = q - q.floor();
        for c in 0..8 {
            let (off, w) = corner(c, f);
            occupancy[i + off] += w * parcel / H.powi(3);
        }
        if front(s.radius, *p) - p.z < 2. * H {
            for c in 0..4 {
                let (off, w) = corner(c, Vec3::new(f.x, f.y, 0.));
                let j = i % SLAB + off;
                let m = w * parcel / H.powi(2);
                load[j] += m;
                tracer[j] += Vec3::new(origins[k], frozen.1[k].x, frozen.1[k].y) * m;
            }
        }
    }
    let mut highest = 0f32;
    for x in 0..NX {
        for y in 5..NY - 1 {
            if load[x + y * NX] >= 1.4 {
                ceiling[x] = ORIGIN.y + y as f32 * H;
                highest = highest.max(ceiling[x]);
            }
        }
    }
    Ok(
        json!({"size":[NX,NY,NZ],"pitch":H,"origin":ORIGIN.to_array(),"marker_count":origins.len(),"steps":steps,"frozen_at":(peak+1)as f32*DT,
        "highest":highest,"pressure_before":pressure[0],"pressure_after":pressure[1],"occupancy":floats(&occupancy),"wall_load":floats(&load),
        "wall_tracers":floats(&tracer.iter().flat_map(|v|v.to_array()).collect::<Vec<_>>()),"ceiling":floats(&ceiling)}),
    )
}
