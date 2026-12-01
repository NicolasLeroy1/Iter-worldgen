//! Directional environmental forcing on terrain supplied by a host.
use crate::{
    protocol::{floats, unpack},
    recipe::smooth,
};
use glam::Vec2;
use serde::Deserialize;
use serde_json::{json, Value};
use std::f32::consts::TAU;

#[derive(Deserialize)]
pub struct Plume {
    pub source: [f32; 2],
    pub direction: [f32; 2],
    pub volume: f64,
    pub length: f32,
}
/// Normalize each airborne parcel before clipping it to the chart, accounting for matter lost across its rim.
pub fn deposit(depth: &mut [f32], width: usize, origin: [f32; 2], pitch: f32, p: &Plume) -> f64 {
    let height = depth.len() / width;
    let dir = Vec2::from(p.direction).normalize_or_zero();
    let mut load = p.volume;
    let mut exported = 0.;
    let settling = 1. - (-f64::from(pitch / p.length)).exp();
    let centre = (Vec2::from(p.source) - Vec2::from(origin)) / pitch;
    for step in 0..512 {
        if load <= p.volume * 1e-8 {
            break;
        }
        let distance = step as f32 + 0.5;
        let at = centre + dir * distance;
        let radius = 1.5 + distance * 0.26;
        let parcel = load * settling;
        load -= parcel;
        if at.x + radius < 0.
            || at.y + radius < 0.
            || at.x - radius > width as f32 - 1.
            || at.y - radius > height as f32 - 1.
        {
            exported += parcel;
            continue;
        }
        let mut cells = Vec::new();
        let mut total = 0.;
        let first = (at - Vec2::splat(radius)).floor().as_ivec2();
        let last = (at + Vec2::splat(radius)).ceil().as_ivec2();
        for z in first.y..=last.y {
            for x in first.x..=last.x {
                let d = at - Vec2::new(x as f32, z as f32);
                let w = 1. - d.length_squared() / (radius * radius);
                if w <= 0. {
                    continue;
                }
                let w = f64::from(w * w);
                total += w;
                if x >= 0 && z >= 0 && (x as usize) < width && (z as usize) < height {
                    cells.push((z as usize * width + x as usize, w));
                }
            }
        }
        let mut inside = 0.;
        for (i, w) in cells {
            let v = parcel * w / total;
            depth[i] += (v / f64::from(pitch).powi(2)) as f32;
            inside += v;
        }
        exported += parcel - inside;
    }
    exported + load
}
pub fn ash(request: Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Input {
        width: usize,
        height: usize,
        pitch: f32,
        origin: [f32; 2],
        plumes: Vec<Plume>,
    }
    let s: Input = serde_json::from_value(request).map_err(|e| e.to_string())?;
    if !(3..=513).contains(&s.width)
        || !(3..=513).contains(&s.height)
        || !(1. ..=256.).contains(&s.pitch)
        || s.plumes.len() > 64
    {
        return Err("Invalid ash domain".into());
    }
    let mut depth = vec![0.; s.width * s.height];
    let mut exported = 0.;
    let mut emitted = 0.;
    for p in &s.plumes {
        if !(1. ..=8192.).contains(&p.length)
            || !(0. ..=1e12).contains(&p.volume)
            || Vec2::from(p.direction).length() < 0.1
            || p.source.iter().any(|v| v.abs() > 65536.)
        {
            return Err("Invalid plume".into());
        }
        exported += deposit(&mut depth, s.width, s.origin, s.pitch, p);
        emitted += p.volume;
    }
    Ok(json!({"depth":floats(&depth),"exported":exported,"emitted":emitted}))
}
pub fn coast(request: Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Storm {
        heading: [f32; 2],
        force: f64,
    }
    #[derive(Deserialize)]
    struct Input {
        radii: Vec<f32>,
        resistance: Vec<f32>,
        storms: Vec<Storm>,
    }
    let s: Input = serde_json::from_value(request).map_err(|e| e.to_string())?;
    let n = s.radii.len();
    if !(8..=4096).contains(&n)
        || s.resistance.len() != n
        || s.storms.len() > 128
        || s.radii.iter().any(|v| !(0.01..=65536.).contains(v))
        || s.resistance.iter().any(|v| !(0. ..=1.).contains(v))
    {
        return Err("Invalid coastal sections".into());
    }
    let arc = std::f64::consts::TAU / n as f64;
    let mut radii = s.radii;
    let dirs: Vec<_> = (0..n)
        .map(|i| Vec2::from_angle((i as f64 * arc) as f32))
        .collect();
    let mut area: Vec<_> = radii
        .iter()
        .map(|r| 0.5 * arc * f64::from(*r).powi(2))
        .collect();
    let (mut eroded, mut settled, mut offshore) = (0., 0., 0.);
    let mut load = vec![0.; n];
    for storm in s.storms {
        if !(0. ..=1e6).contains(&storm.force) {
            return Err("Invalid storm energy".into());
        }
        let wind = Vec2::from(storm.heading).normalize_or_zero();
        let mut moving = vec![0.; n];
        for i in 0..n {
            let a = (i + n - 1) % n;
            let b = (i + 1) % n;
            let tangent = (dirs[b] * radii[b] - dirs[a] * radii[a]).normalize_or_zero();
            let fetch = f64::from((-tangent.perp()).dot(wind).max(0.));
            let removed = (area[i] * 0.018).min(
                storm.force
                    * (0.12 + 0.88 * fetch)
                    * (1.12 - f64::from(s.resistance[i]))
                    * f64::from(radii[i])
                    * arc,
            );
            let available = load[i] + removed;
            let rest = available * (0.05 + 0.41 * (1. - fetch));
            let lost = (available - rest) * (0.025 + 0.042 * fetch);
            eroded += removed;
            settled += rest;
            offshore += lost;
            area[i] += rest - removed;
            moving[if tangent.dot(wind) > 0. { a } else { b }] += available - rest - lost;
        }
        load = moving;
        for i in 0..n {
            radii[i] = (2. * area[i] / arc).sqrt() as f32;
        }
    }
    offshore += load.iter().sum::<f64>();
    Ok(json!({"radii":floats(&radii),"eroded":eroded,"settled":settled,"offshore":offshore}))
}
pub fn acoustic(request: Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Input {
        width: usize,
        height: usize,
        pitch: f32,
        wavelength: f32,
        source: [usize; 2],
        stiffness: String,
        cycles: usize,
    }
    let s: Input = serde_json::from_value(request).map_err(|e| e.to_string())?;
    let (w, h) = (s.width, s.height);
    if !(3..=513).contains(&w)
        || !(3..=513).contains(&h)
        || s.source[0] >= w - 1
        || s.source[1] >= h - 1
        || s.source.contains(&0)
        || !(1..=512).contains(&s.cycles)
        || s.pitch <= 0.
        || s.wavelength < s.pitch
    {
        return Err("Invalid acoustic tank".into());
    }
    let n = w * h;
    let stiff = unpack(&s.stiffness, n)?;
    if stiff.iter().any(|k| !(0. ..=1.18).contains(k)) {
        return Err("Invalid wave stiffness".into());
    }
    let mut fatigue = vec![0.; n];
    let mut old = vec![0.; n];
    let mut now = vec![0.; n];
    let mut next = vec![0.; n];
    let damping: Vec<_> = (0..n)
        .map(|i| {
            let (x, z) = (i % w, i / w);
            0.007 + 0.23 * (1. - smooth(1., 9., x.min(w - 1 - x).min(z.min(h - 1 - z)) as f32))
        })
        .collect();
    for tick in 0..s.cycles {
        for z in 1..h - 1 {
            for x in 1..w - 1 {
                let i = z * w + x;
                let k = stiff[i];
                if k == 0. {
                    continue;
                }
                let flux: f32 = [i - 1, i + 1, i - w, i + w]
                    .into_iter()
                    .map(|j| k.min(stiff[j]) * (now[j] - now[i]))
                    .sum();
                let v = (now[i] - old[i]) * (1. - damping[i]);
                next[i] = now[i] + v + 0.57 * 0.57 * flux;
                if tick > s.cycles / 4 {
                    fatigue[i] += v * v;
                }
            }
        }
        next[s.source[1] * w + s.source[0]] +=
            (tick as f32 * TAU * s.pitch * 0.57 / s.wavelength).sin() * smooth(0., 9., tick as f32);
        std::mem::swap(&mut old, &mut now);
        std::mem::swap(&mut now, &mut next);
    }
    for i in 0..n {
        fatigue[i] = 1. - (-fatigue[i] * (1.18 - stiff[i]) * 3.1).exp()
    }
    Ok(json!({"fatigue":floats(&fatigue)}))
}
