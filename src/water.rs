pub(crate) mod compartments;
use crate::grid::Grid;
pub(super) const DIFFUSIVITY: f64 = 11.52;

/// Diffusivity in square metres per authored cycle, calibrated at an 8 m pitch.
pub(crate) fn timestep(pitch: f32) -> (usize, f32) {
    let relative = (8. / pitch).powi(2);
    let steps = relative.ceil().max(1.) as usize;
    (steps, (DIFFUSIVITY as f32 / 64.) * relative / steps as f32)
}

const DIR: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
/// Closed boundaries. Each column releases at most half its water per time step.
pub fn flood(g: &mut Grid, source: &[f32], ticks: usize, backend: &str) -> Result<(), String> {
    g.pools.active |= ticks > 0 && source.iter().any(|v| *v > 0.);
    if backend == "gpu" {
        #[cfg(feature = "gpu")]
        {
            if resolved(g) {
                flood_cpu(g, source, ticks, |grid, i| grid.active[i]);
                return Ok(());
            }
            let bed = g.heights();
            return crate::gpu::flood(g, &bed, source, ticks);
        }
        #[cfg(not(feature = "gpu"))]
        {
            return Err("Rebuild iter-worldgen with --features gpu for GPU flood".into());
        }
    }
    flood_cpu(g, source, ticks, |grid, i| grid.active[i]);
    Ok(())
}

/// Artist protection keeps the solid relief fixed while water crosses its surface.
pub(crate) fn flood_project(g: &mut Grid, source: &[f32], ticks: usize) {
    flood_cpu(g, source, ticks, Grid::inside_rim);
}

fn flood_cpu(g: &mut Grid, source: &[f32], ticks: usize, permeable: impl Fn(&Grid, usize) -> bool) {
    g.pools.active |= ticks > 0 && source.iter().any(|v| *v > 0.);
    if resolved(g) {
        compartments::advance(g, source, ticks, permeable);
        return;
    }
    let n = g.bed.len();
    let bed = g.heights();
    let mut flux = vec![[0.; 4]; n];
    let (steps, factor) = timestep(g.pitch);
    let mut heads = vec![0.; n];
    for _ in 0..ticks * steps {
        if !source.is_empty() {
            for (h, s) in g.water.iter_mut().zip(source) {
                *h += s / steps as f32;
            }
        }
        for (i, head) in heads.iter_mut().enumerate() {
            *head = bed[i] + g.water[i];
        }
        for i in 0..flux.len() {
            if !permeable(g, i) || g.water[i] <= 0. {
                flux[i] = [0.; 4];
                continue;
            }
            let head = heads[i];
            let mut q = [0.; 4];
            for (j, (x, z)) in DIR.into_iter().enumerate() {
                if let Some(k) = g.offset(i, x, z).filter(|&k| permeable(g, k)) {
                    let low = heads[k];
                    if low >= head {
                        continue;
                    }
                    q[j] = factor * (head - low);
                }
            }
            let total: f32 = q.iter().sum();
            let scale = if total > 0. {
                (0.5 * g.water[i] / total).min(1.)
            } else {
                0.
            };
            flux[i] = q.map(|v| v * scale);
        }
        for i in 0..flux.len() {
            for (j, (x, z)) in DIR.into_iter().enumerate() {
                if let Some(k) = g.offset(i, x, z) {
                    g.water[i] += flux[k][j ^ 1] - flux[i][j];
                }
            }
        }
    }
}

fn resolved(g: &Grid) -> bool {
    !g.refinement.is_empty()
        || g.substrate.is_some()
        || !g.detail.is_empty()
        || !g.fractures.is_empty()
        || g.pools.contains_water()
        || g.caves.iter().any(|v| !v.is_empty())
}

pub(crate) fn volume(g: &Grid) -> f64 {
    g.water.iter().map(|v| f64::from(*v)).sum::<f64>() * f64::from(g.pitch).powi(2)
        + g.pools.cave_volume()
}

pub(crate) fn surface_head(g: &Grid, i: usize, x: f64, z: f64, ground: f64) -> f64 {
    g.pools.at(i, x, z).map_or_else(
        || ground + f64::from(g.water[i]),
        |mut pools| pools.find(|p| p.2).map_or(ground, |p| p.1),
    )
}

/// Continue gravity drainage during a dated sculpt or growth pass so coarse
/// and locally refined terrain advance water under the same clock.
pub(crate) fn after_edit(g: &mut Grid, project: bool) {
    if g.pools.active {
        let permeable = |g: &Grid, i: usize| {
            if project {
                g.inside_rim(i)
            } else {
                g.active[i]
            }
        };
        if resolved(g) {
            compartments::advance(g, &[], 1, permeable);
        } else {
            flood_cpu(g, &[], 1, permeable);
        }
    }
}
