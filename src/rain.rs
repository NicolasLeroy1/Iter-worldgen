//! Advect marine vapour across a DEM, redirect local rainfall and route streams over the incised bed.
use crate::{
    grid::Grid,
    process::drain,
    protocol::{floats, unpack},
    recipe::smooth,
};
use serde::Deserialize;
use serde_json::{json, Value};
#[derive(Deserialize)]
struct Input {
    width: usize,
    height: usize,
    pitch: f32,
    heights: String,
    bias: f32,
    origin: [f32; 2],
    shelter: Option<[f32; 2]>,
    fall_band: Option<[f32; 2]>,
}
pub fn simulate(request: Value) -> Result<Value, String> {
    let s: Input = serde_json::from_value(request).map_err(|e| e.to_string())?;
    if !(3..=513).contains(&s.width)
        || !(3..=513).contains(&s.height)
        || !(0.1..=256.).contains(&s.pitch)
        || !(-1. ..=2.).contains(&s.bias)
    {
        return Err("Invalid rainfall domain".into());
    }
    let mut g = Grid::empty(s.width, s.height, s.pitch);
    g.origin = s.origin;
    let n = g.bed.len();
    let mut heights = unpack(&s.heights, n)?;
    let sea = 0.79 + 0.7 * s.bias;
    let (mut wet, mut rain, mut cut, mut land) =
        (vec![0.; n], vec![0.; n], vec![0.; n], vec![0.; n]);
    let mut diverted = 0.;
    // Distances are calibrated to the original 8 m weather sampling interval.
    let stride = s.pitch / 8.;
    let marine_decay = 0.76_f32.powf(stride);
    let land_decay = 0.66_f32.powf(stride);
    let diversion_cells = (56. / s.pitch).round().max(1.) as usize;
    for z in 0..s.height {
        let (mut vapour, mut shower) = (sea, 0.);
        for x in (0..s.width).rev() {
            let i = z * s.width + x;
            let h = heights[i];
            if h <= 0. {
                vapour += (sea - vapour).clamp(-0.026 * stride, 0.026 * stride);
                shower *= marine_decay;
                wet[i] = sea;
                g.rain[i] = 0.;
                continue;
            }
            land[i] = 1.;
            let capacity = sea * (-h / 95.).exp();
            let deposit = (vapour - capacity).max(0.);
            vapour -= deposit;
            shower = shower * land_decay + deposit;
            rain[i] = shower;
            let fog = smooth(0.57, 1., vapour / capacity.max(1e-20));
            wet[i] =
                (0.14 + 0.29 * vapour + 0.33 * fog + 2. * shower + s.bias * 0.50).clamp(0.04, 0.94);
            g.rain[i] = 0.045 * vapour + deposit + 0.28 * shower;
        }
    }
    if let Some([sx, sz]) = s.shelter {
        for i in 0..n {
            if land[i] == 0.
                || i % s.width + diversion_cells >= s.width
                || heights[i + diversion_cells] <= 0.
            {
                continue;
            }
            let (x, z) = g.pos(i);
            let d = ((x - sx) / 23.).hypot((z - sz) / 51.);
            if d >= 1. {
                continue;
            }
            let shelter = 0.92 * (1. - smooth(0., 1., d));
            let precipitation = rain[i] * shelter;
            let water = g.rain[i] * shelter;
            rain[i] -= precipitation;
            rain[i + diversion_cells] += precipitation;
            g.rain[i] -= water;
            g.rain[i + diversion_cells] += water;
            diverted += water;
            wet[i] += (0.13 - wet[i]) * shelter;
            wet[i + diversion_cells] = (wet[i + diversion_cells] + water * 1.6).min(1.);
        }
    }
    let first = drain(&g, &heights, &land);
    for i in 0..n {
        let j = first.to[i];
        if j != usize::MAX {
            cut[i] = (heights[i] * 0.22).min(
                8.5 * smooth(0.15 * 64., 1.6 * 64., first.flow[i])
                    * smooth(0.015, 0.68, (heights[i] - heights[j]) / g.pitch),
            )
        }
    }
    for i in 0..n {
        heights[i] -= cut[i]
    }
    let d = drain(&g, &heights, &land);
    let band = s.fall_band.unwrap_or([f32::NEG_INFINITY, f32::INFINITY]);
    let mut falls = vec![];
    for i in 0..n {
        if land[i] == 0. {
            continue;
        }
        wet[i] = (wet[i] + 0.14 * smooth(0.12 * 64., 1.15 * 64., d.flow[i])).min(1.);
        let z = g.pos(i).1;
        let j = d.to[i];
        if z >= band[0]
            && z <= band[1]
            && heights[i] >= 15.
            && j != usize::MAX
            && heights[i] - heights[j] > 4.
            && d.flow[i] > 0.12 * 64.
        {
            falls.push(i)
        }
    }
    falls.sort_by(|&a, &b| d.flow[b].total_cmp(&d.flow[a]));
    let mut claimed = vec![false; n];
    let mut streams: Vec<Vec<[f32; 2]>> = vec![];
    for mut i in falls {
        let (x, z) = g.pos(i);
        if claimed[i]
            || streams
                .iter()
                .any(|s| (s[0][0] - x).hypot(s[0][1] - z) < 21.)
        {
            continue;
        }
        let mut path = vec![];
        while i != usize::MAX {
            let (x, z) = g.pos(i);
            path.push([x, z]);
            if claimed[i] || heights[i] <= 0. {
                break;
            }
            claimed[i] = true;
            i = d.to[i];
        }
        if path.len() >= 2 {
            streams.push(path)
        }
        if streams.len() == 5 {
            break;
        }
    }
    Ok(
        json!({"precipitation":floats(&rain),"moisture":floats(&wet),"incision":floats(&cut),"diverted":diverted,"streams":streams}),
    )
}
