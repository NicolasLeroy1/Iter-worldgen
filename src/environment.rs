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
    let length = f64::from(p.length);
    let cell = f64::from(pitch);
    let stride = (cell / 2.).clamp(length / 64., length / 12.);
    let settling = 1. - (-stride / length).exp();
    let centre = (glam::DVec2::from(p.source.map(f64::from))
        - glam::DVec2::from(origin.map(f64::from)))
        / cell;
    let direction = dir.as_dvec2();
    let mut distance = 0.5 * stride;
    while load > p.volume * 1e-8 {
        let at = centre + direction * (distance / cell);
        let radius = (0.06 * length + 0.26 * distance) / cell;
        distance += stride;
        let parcel = load * settling;
        load -= parcel;
        let lower = (at - radius - 0.5).ceil();
        let upper = (at + radius + 0.5).floor();
        if upper.x < 0. || upper.y < 0. || lower.x >= width as f64 || lower.y >= height as f64 {
            exported += parcel;
            continue;
        }
        let mut weights = Vec::new();
        let mut inside = 0.;
        for z in lower.y.max(0.) as usize..=(upper.y as usize).min(height - 1) {
            for x in lower.x.max(0.) as usize..=(upper.x as usize).min(width - 1) {
                let centre = glam::DVec2::new(x as f64, z as f64) - at;
                let lo = (centre - 0.5).max(glam::DVec2::splat(-radius));
                let hi = (centre + 0.5).min(glam::DVec2::splat(radius));
                let extent = hi - lo;
                if extent.min_element() <= 0. {
                    continue;
                }
                let samples = (extent / (0.20 * radius))
                    .ceil()
                    .max(glam::DVec2::ONE)
                    .as_uvec2();
                let mut weight = 0.;
                for j in 0..samples.y {
                    for k in 0..samples.x {
                        let pos = lo
                            + (glam::DVec2::new(f64::from(k), f64::from(j)) + 0.5) * extent
                                / samples.as_dvec2();
                        weight += (1. - pos.length_squared() / radius.powi(2)).max(0.).powi(2);
                    }
                }
                weight *= extent.x * extent.y / f64::from(samples.x * samples.y);
                if weight > 0. {
                    inside += weight;
                    weights.push((z * width + x, weight));
                }
            }
        }
        // Integral of (1-r²/R²)² over its disk. On a clipped footprint, the
        // missing share of the kernel leaves the chart with its ash.
        let clipped = at.x - radius < -0.5
            || at.y - radius < -0.5
            || at.x + radius > width as f64 - 0.5
            || at.y + radius > height as f64 - 0.5;
        let total = if clipped {
            inside.max(std::f64::consts::PI * radius * radius / 3.)
        } else {
            inside
        };
        if total > 0. {
            for (i, w) in weights {
                depth[i] += (parcel * w / (total * cell * cell)) as f32;
            }
            exported += parcel * (1. - inside / total);
        } else {
            exported += parcel;
        }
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
            || !p.direction.iter().all(|v| v.is_finite())
            || Vec2::from(p.direction).length() < 0.1
            || p.source
                .iter()
                .any(|v| !v.is_finite() || v.abs() > crate::recipe::WORLD_LIMIT as f32)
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
        || !s.pitch.is_finite()
        || !s.wavelength.is_finite()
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
