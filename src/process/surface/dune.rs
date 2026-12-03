use super::{Budget, Terrain};
use crate::{
    grid::Grid,
    recipe::{noise, Pass},
    voxel::surface::{overlap, Rect},
};
use glam::DVec2;

impl Terrain {
    fn site_at(&self, g: &Grid, point: DVec2) -> Option<usize> {
        let pitch = f64::from(g.pitch);
        let local =
            (point - DVec2::from_array(g.origin.map(f64::from))) / pitch + DVec2::splat(0.5);
        if local.x < 0. || local.y < 0. || local.x >= g.width as f64 || local.y >= g.height as f64 {
            return None;
        }
        let index = local.y.floor() as usize * g.width + local.x.floor() as usize;
        self.cells[index]
            .as_ref()
            .map(|c| *c.get(local.x.fract() * pitch, local.y.fract() * pitch))
    }

    /// Translate a donor's footprint in metres and apportion its load by the
    /// exact area landing on each receiving face, including finer neighbours.
    fn land(
        &self,
        g: &Grid,
        from: usize,
        shift: DVec2,
        depth: f64,
        flux: &mut Vec<(usize, usize, f64)>,
    ) {
        let s = &self.sites[from];
        let pitch = f64::from(g.pitch);
        let dx = shift.x + (s.cell % g.width) as f64 * pitch;
        let dz = shift.y + (s.cell / g.width) as f64 * pitch;
        let x = s.rect.x.map(|x| x + dx);
        let z = s.rect.z.map(|z| z + dz);
        let columns = (x[0] / pitch).floor().max(0.) as usize
            ..(x[1] / pitch).ceil().min(g.width as f64) as usize;
        for row in (z[0] / pitch).floor().max(0.) as usize
            ..(z[1] / pitch).ceil().min(g.height as f64) as usize
        {
            for col in columns.clone() {
                let clip =
                    |b: [f64; 2], c: usize| b.map(|v| (v - c as f64 * pitch).clamp(0., pitch));
                let rect = Rect {
                    x: clip(x, col),
                    z: clip(z, row),
                };
                if rect.area() <= 0. {
                    continue;
                }
                if let Some(cell_sites) = &self.cells[row * g.width + col] {
                    cell_sites.overlapping(rect, pitch, |&j| {
                        if j != from && g.active[self.sites[j].cell] {
                            let r = self.sites[j].rect;
                            let area = overlap(rect.x, r.x) * overlap(rect.z, r.z);
                            if area > 0. {
                                flux.push((from, j, area * depth));
                            }
                        }
                    });
                }
            }
        }
    }

    pub(super) fn dune(&mut self, g: &Grid, op: &Pass, seed: u32, budget: &mut Budget) {
        let (x, z) = op.axis();
        let axis = DVec2::new(f64::from(x), f64::from(z));
        let wind = f64::from(op.strength);
        let fetch = 8. + 6. * wind.sqrt();
        let mut flux = Vec::new();
        for (i, site) in self.sites.iter().enumerate() {
            let top = site.layers.top();
            if site.weight <= 0. || site.layers.sand <= 0. || g.is_below_sea(top + 0.05) {
                continue;
            }
            let [u, v] = site.rect.center();
            let water = (crate::water::surface_head(g, site.cell, u, v, top) - top).max(0.);
            if water > 0.02 {
                continue;
            }
            let upstream = self
                .site_at(g, site.pos - fetch * axis)
                .map_or(top, |j| self.sites[j].layers.top());
            let exposure = (1. + 3. * (top - upstream) / fetch).clamp(0.05, 2.);
            let cover = f64::from(g.ecology.cover_at(site.cell, u, v)[0]);
            let depth = (0.25 + 0.28 * wind)
                * exposure
                * (1. - cover).max(0.)
                * (1. - water * 50.).clamp(0., 1.);
            let load = depth.min(site.layers.sand) * site.weight;
            if load > 0. {
                let gust = f64::from(noise(
                    site.pos.x as f32 / 72.,
                    site.pos.y as f32 / 72.,
                    seed,
                ));
                let direction = axis + 0.18 * gust * axis.perp();
                let distance = fetch * exposure.sqrt() * (1. + gust * 0.28);
                self.land(g, i, distance * direction, load, &mut flux);
            }
        }
        // A slip face relaxes when the surface exceeds the dry sand angle of repose.
        for edge in &self.faces {
            let a = &self.sites[edge.a];
            let b = &self.sites[edge.b];
            let difference = a.layers.top() - b.layers.top();
            let excess = difference.abs() - edge.distance * 0.62;
            if excess <= 0. {
                continue;
            }
            let (from, to) = if difference > 0. {
                (edge.a, edge.b)
            } else {
                (edge.b, edge.a)
            };
            let w = self.sites[from].weight;
            if w <= 0. || !g.active[self.sites[to].cell] {
                continue;
            }
            let volume = 0.35 * excess * edge.width * edge.distance * w;
            flux.push((from, to, volume));
        }
        let mut demanded = vec![0.; self.sites.len()];
        for &(from, _, volume) in &flux {
            demanded[from] += volume;
        }
        let mut delta = vec![0.; self.sites.len()];
        for (from, to, requested) in flux {
            let donor = &self.sites[from];
            let available = donor.layers.sand.min(donor.layers.sediment) * donor.rect.area();
            let volume = requested * (available / demanded[from]).clamp(0., 1.);
            delta[from] -= volume;
            delta[to] += volume;
            budget.moved += volume;
            budget.travel += volume * donor.pos.distance(self.sites[to].pos);
        }
        for (site, volume) in self.sites.iter_mut().zip(delta) {
            let depth = volume / site.rect.area();
            if depth > 0. {
                site.deposit(2, depth);
            } else if depth < 0. {
                let take = (-depth).min(site.layers.sand).min(site.layers.sediment);
                if !site.strata.is_empty() {
                    let [sed, ash, sand, lava] =
                        crate::voxel::detail::strip_strata(&mut site.strata, take, None);
                    site.layers.sediment = (site.layers.sediment - sed).max(0.);
                    site.layers.ash = (site.layers.ash - ash).max(0.);
                    site.layers.sand = (site.layers.sand - sand).max(0.);
                    site.layers.lava = (site.layers.lava - lava).max(0.);
                } else {
                    site.layers.sediment = (site.layers.sediment - take).max(0.);
                    site.layers.sand = (site.layers.sand - take).max(0.);
                }
            }
        }
    }
}
