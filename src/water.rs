use crate::grid::Grid;
const DIR: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
/// Closed boundaries. Each column releases at most half its water per time step.
pub fn flood(g: &mut Grid, source: &[f32], ticks: usize, backend: &str) -> Result<(), String> {
    if backend == "gpu" {
        #[cfg(feature = "gpu")]
        {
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
    let bed = g.heights();
    let mut flux = vec![[0.; 4]; source.len()];
    for _ in 0..ticks {
        for (h, s) in g.water.iter_mut().zip(source) {
            *h += s;
        }
        for i in 0..flux.len() {
            if !permeable(g, i) {
                continue;
            }
            let head = bed[i] + g.water[i];
            let mut q = [0.; 4];
            for (j, (x, z)) in DIR.into_iter().enumerate() {
                if let Some(k) = g.offset(i, x, z).filter(|&k| permeable(g, k)) {
                    q[j] = 0.18 * (head - (bed[k] + g.water[k])).max(0.);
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
