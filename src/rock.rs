//! Sparse vertical distance samples for a finite geological body; only the interval near each contact is stored.
use crate::{
    protocol::{floats, unpack},
    recipe::smooth,
};
use serde::Deserialize;
use serde_json::{json, Value};
#[derive(Deserialize)]
struct Body {
    width: usize,
    height: usize,
    pitch: f32,
    columns: String,
    origin: [f32; 2],
    sea_level: f32,
    material: u8,
}
fn dims(w: usize, h: usize, p: f32) -> Result<usize, String> {
    if !(3..=1025).contains(&w) || !(3..=1025).contains(&h) || !(0.125..=256.).contains(&p) {
        return Err("Invalid rock domain".into());
    }
    Ok(w * h)
}
pub fn density(request: Value) -> Result<Value, String> {
    let s: Body = serde_json::from_value(request).map_err(|e| e.to_string())?;
    let n = dims(s.width, s.height, s.pitch)?;
    if !s.origin.iter().all(|v| v.is_finite()) || !s.sea_level.is_finite() {
        return Err("Invalid rock origin or sea level".into());
    }
    let mut cols = unpack(&s.columns, n * 3)?;
    let mut spans = Vec::with_capacity(n);
    let mut values = Vec::new();
    for (i, col) in cols.chunks_exact_mut(3).enumerate() {
        let (x, z) = (i % s.width, i / s.width);
        let edge = x.min(z).min(s.width - 1 - x).min(s.height - 1 - z);
        col[2] = col[2].min((edge as f32 - 1.) * s.pitch);
        let mut span = [0i32, values.len() as i32, 0];
        if col[2] >= -s.pitch * 2. && col[1] > col[0] {
            if col[0].abs() > 1e6 || col[1].abs() > 1e6 {
                return Err("Rock contacts exceed vertical bounds".into());
            }
            let bottom = (col[0] / s.pitch).floor() as i32 - 1;
            let count = (col[1] / s.pitch).ceil() as i32 - bottom + 2;
            if values.len() + count as usize > 4_194_304 {
                return Err("Rock exceeds sparse sample budget".into());
            }
            span[0] = bottom;
            span[2] = count;
            let px = s.origin[0] + x as f32 * s.pitch;
            let pz = s.origin[1] + z as f32 * s.pitch;
            let dip = -0.19 * px + 0.11 * pz;
            let fracture = 1.
                - smooth(
                    0.06,
                    0.65,
                    (px * 0.153 + pz * 0.081 + 0.62 * (pz * 0.12).sin())
                        .sin()
                        .abs(),
                );
            let bedding = if s.material == 5 { 0.34 } else { 0.56 };
            for k in 0..count {
                let y = (bottom + k) as f32 * s.pitch;
                let soft = smooth(
                    -0.49,
                    0.68,
                    ((y + dip) * bedding + 0.83 * (dip * 0.41).sin()).sin(),
                );
                let salt = (-((y - s.sea_level - 1.6) / 4.3).powi(2)).exp();
                let side = col[2] - soft * (1.4 + 3.1 * fracture) - fracture * 1.6 - salt * 4.4;
                values.push(side.min(y - col[0]).min(col[1] - y));
            }
        }
        spans.push(span);
    }
    use base64::{engine::general_purpose::STANDARD, Engine};
    Ok(
        json!({"columns":floats(&cols),"values":floats(&values),"spans":STANDARD.encode(spans.iter().flatten().flat_map(|v|v.to_le_bytes()).collect::<Vec<_>>())}),
    )
}
pub fn support(request: Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Input {
        width: usize,
        height: usize,
        pitch: f32,
        max_span: f32,
        contacts: String,
    }
    let s: Input = serde_json::from_value(request).map_err(|e| e.to_string())?;
    if !s.max_span.is_finite() || s.max_span < 0. {
        return Err("Invalid rock support max span".into());
    }
    let n = dims(s.width, s.height, s.pitch)?;
    let c = unpack(&s.contacts, n * 3)?;
    let mut distance = vec![usize::MAX; n];
    let mut queue = vec![];
    for i in 0..n {
        let a = &c[3 * i..3 * i + 3];
        if a[1] >= a[0] && a[0] <= a[2] + s.pitch {
            distance[i] = 0;
            queue.push(i);
        }
    }
    let mut at = 0;
    while at < queue.len() {
        let i = queue[at];
        at += 1;
        if (distance[i] + 1) as f32 * s.pitch > s.max_span {
            continue;
        }
        let (x, z) = (i % s.width, i / s.width);
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let (Some(x), Some(z)) = (x.checked_add_signed(dx), z.checked_add_signed(dz)) else {
                continue;
            };
            if x >= s.width || z >= s.height {
                continue;
            }
            let k = z * s.width + x;
            if distance[k] == usize::MAX && c[3 * i].max(c[3 * k]) <= c[3 * i + 1].min(c[3 * k + 1])
            {
                distance[k] = distance[i] + 1;
                queue.push(k)
            }
        }
    }
    let drop: Vec<_> = (0..n)
        .map(|i| {
            if distance[i] == usize::MAX && c[3 * i + 1] >= c[3 * i] {
                ((c[3 * i] - c[3 * i + 2]) / s.pitch).ceil().max(0.)
            } else {
                0.
            }
        })
        .collect();
    Ok(json!({"drop":floats(&drop)}))
}
