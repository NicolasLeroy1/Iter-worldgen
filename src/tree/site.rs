//! Integrate a growth segment over the terrain columns and material bands it crosses.
//! All interval parameters are local to the segment, including in georeferenced worlds.
use crate::voxel::substrate::grid_planes;
use crate::{grid::Grid, voxel::detail::Column};
use glam::{DVec3, Vec3};

pub(super) fn plane(cuts: &mut Vec<f64>, start: f64, end: f64, at: f64) {
    let t = (at - start) / (end - start);
    if t > 0. && t < 1. {
        cuts.push(t);
    }
}

fn intervals(cuts: &mut Vec<f64>) -> impl Iterator<Item = (f64, f64)> + '_ {
    cuts.sort_unstable_by(f64::total_cmp);
    cuts.dedup();
    cuts.windows(2).map(|p| (p[0], p[1]))
}

pub(crate) struct Site<'a> {
    pub grid: &'a Grid,
    pub cell: usize,
    pub offset_m: [f32; 2],
    pub ground: f32,
    pub bearing: (f32, f32),
    pub weights: &'a [f32],
}

impl Site<'_> {
    fn world(&self, tip: Vec3) -> DVec3 {
        let g = self.grid;
        let (s, c) = self.bearing;
        let [x, z] = g.world_origin(false);
        let offset = self.offset_m;
        DVec3::new(
            x + f64::from(offset[0])
                + (self.cell % g.width) as f64 * f64::from(g.pitch)
                + f64::from(c * tip.x + s * tip.z),
            f64::from(tip.y),
            z + f64::from(offset[1])
                + (self.cell / g.width) as f64 * f64::from(g.pitch)
                + f64::from(c * tip.z - s * tip.x),
        )
    }

    /// Clearance of a finite internode against the solid prisms in its swept
    /// bounding box. The collar can meet its supporting ground at the base.
    pub(super) fn wood_clearance(&self, start: Vec3, end: Vec3, radius: f32) -> f32 {
        self.clearance(start, end, radius, None)
    }

    /// Mature wood ends at its joint rings. The basal flare can straddle the
    /// supporting surface until it reaches the first above-ground stem joint.
    pub(super) fn trunk_clearance(
        &self,
        start: Vec3,
        end: Vec3,
        radius: f32,
        incoming: Vec3,
    ) -> f32 {
        let axis = end - start;
        // A bend shares its lower ring with the previous internode. Project
        // that ring onto this axis before ruling out a nearby solid.
        let projection = incoming.normalize_or_zero().cross(axis).length() * radius;
        self.clearance(start, end, radius, Some(f64::from(projection)))
    }

    fn clearance(&self, start: Vec3, end: Vec3, radius: f32, ring_projection: Option<f64>) -> f32 {
        let g = self.grid;
        let ground = self.ground;
        let offset = DVec3::Y * f64::from(ground);
        let (a, b) = (self.world(start) + offset, self.world(end) + offset);
        let axis = b - a;
        let reach = f64::from(radius);
        let lo = a.min(b) - reach;
        let hi = a.max(b) + reach;
        let [ox, oz] = g.world_origin(true);
        let pitch = f64::from(g.pitch);
        let range = |low: f64, high: f64, origin: f64, n: usize| {
            let from = ((low - origin) / pitch).floor().max(0.) as usize;
            let to = (((high - origin) / pitch).floor() + 1.).max(0.) as usize;
            from.min(n)..to.min(n)
        };
        let mut nearest = reach * reach;
        for row in range(lo.z, hi.z, oz, g.height) {
            for col in range(lo.x, hi.x, ox, g.width) {
                let i = row * g.width + col;
                let detailed = crate::voxel::column::detailed(g, i);
                if !detailed && f64::from(g.top(i)) < lo.y {
                    continue;
                }
                let (zs, rows) = crate::voxel::column::strips(g, i);
                let [cx, cz] = crate::voxel::column::corner(g, i);
                for (z, xs) in zs
                    .windows(2)
                    .zip(rows)
                    .filter(|(z, _)| cz + z[0] <= hi.z && cz + z[1] >= lo.z)
                {
                    for x in xs
                        .windows(2)
                        .filter(|x| cx + x[0] <= hi.x && cx + x[1] >= lo.x)
                    {
                        for [bottom, roof] in crate::voxel::column::spans(
                            g,
                            i,
                            (x[0] + x[1]) / 2.,
                            (z[0] + z[1]) / 2.,
                        ) {
                            let supporting_surface = start == Vec3::ZERO
                                && bottom <= a.y
                                && (roof <= a.y || (ring_projection.is_some() && roof < b.y));
                            if roof < lo.y || bottom > hi.y || supporting_surface {
                                continue;
                            }
                            let min = DVec3::new(cx + x[0], bottom.max(lo.y), cz + z[0]);
                            let max = DVec3::new(cx + x[1], roof, cz + z[1]);
                            if let Some(projection) = ring_projection {
                                // Reject solids wholly behind either flat end face. A
                                // spherical cap would constrict upright wood above soil.
                                let along = ((min + max) * 0.5 - a).dot(axis);
                                let span = ((max - min) * 0.5).dot(axis.abs());
                                if along + span < -projection
                                    || along - span > axis.length_squared().max(projection)
                                {
                                    continue;
                                }
                            }
                            nearest = nearest.min(segment_box_distance(a, b, min, max));
                        }
                    }
                }
            }
        }
        nearest.sqrt() as f32
    }

    /// Air is traversable by shoots. Roots pay a length-weighted material cost.
    pub fn trace(&self, start: Vec3, end: Vec3, root: bool) -> Option<f32> {
        let g = self.grid;
        let (a, b) = (self.world(start), self.world(end));
        let [ox, oz] = g.world_origin(true);
        let pitch = f64::from(g.pitch);
        let mut cells = vec![0., 1.];
        grid_planes(&mut cells, a.x, b.x, ox, pitch, g.width);
        grid_planes(&mut cells, a.z, b.z, oz, pitch, g.height);
        let mut cost = 0.;
        let [cx, cz] = g.world_origin(false);
        for (u, v) in intervals(&mut cells) {
            let mid = a.lerp(b, (u + v) * 0.5);
            let col = ((mid.x - ox) / pitch).floor() as isize;
            let row = ((mid.z - oz) / pitch).floor() as isize;
            if col < 0 || row < 0 || col >= g.width as isize || row >= g.height as isize {
                if root {
                    return None;
                }
                continue;
            }
            let i = row as usize * g.width + col as usize;
            if root && (!g.active[i] || self.weights[i] <= 0.) {
                return None;
            }
            let (p, q) = (a.lerp(b, u), a.lerp(b, v));
            let mut columns = vec![0., 1.];
            crate::voxel::column::crossings(g, i, p, q, &mut columns);
            let height = |pt: DVec3| {
                if root {
                    g.root_elevation(
                        g.origin[0] + (pt.x - cx) as f32,
                        g.origin[1] + (pt.z - cz) as f32,
                        pt.y as f32,
                        i,
                    )
                } else {
                    f64::from(self.ground) + pt.y
                }
            };
            for (j, k) in intervals(&mut columns) {
                let mid = p.lerp(q, (j + k) * 0.5);
                let column = Column::at(g, i, mid.x, mid.z);
                let (lo, hi) = (height(p.lerp(q, j)), height(p.lerp(q, k)));
                let mut bands = vec![0., 1.];
                column.boundaries(g, i, |y| plane(&mut bands, lo, hi, y));
                for (m, n) in intervals(&mut bands) {
                    let y = lo + (hi - lo) * (m + n) * 0.5;
                    let material = column.material(g, i, y);
                    if !root {
                        if material != 0 {
                            return None;
                        }
                        continue;
                    }
                    let resistance = if material == 0 {
                        0.05
                    } else if material == g.rock[i] + 1 {
                        g.cohesion[i]
                    } else {
                        g.substrate
                            .as_ref()
                            .map_or(crate::recipe::HARDNESS[usize::from(material - 1)], |s| {
                                s.cohesion(material)
                            })
                    };
                    cost += (v - u)
                        * (k - j)
                        * (n - m)
                        * f64::from((resistance + 0.12 * (1. - self.weights[i])).clamp(0., 1.));
                }
            }
        }
        Some(cost as f32)
    }
}

/// Between successive box planes, squared distance to the box is quadratic.
fn segment_box_distance(a: DVec3, b: DVec3, lo: DVec3, hi: DVec3) -> f64 {
    let delta = b - a;
    let mut cuts = vec![0., 1.];
    for axis in 0..3 {
        plane(&mut cuts, a[axis], b[axis], lo[axis]);
        plane(&mut cuts, a[axis], b[axis], hi[axis]);
    }
    let mut best = f64::INFINITY;
    for (start, end) in intervals(&mut cuts) {
        let mid = a + delta * ((start + end) / 2.);
        let mut velocity = delta;
        for axis in 0..3 {
            if mid[axis] >= lo[axis] && mid[axis] <= hi[axis] {
                velocity[axis] = 0.;
            }
        }
        let diff = mid - mid.clamp(lo, hi);
        let rate = velocity.length_squared();
        let t = if rate == 0. {
            (start + end) / 2.
        } else {
            ((start + end) / 2. - diff.dot(velocity) / rate).clamp(start, end)
        };
        let p = a + t * delta;
        best = best.min(p.distance_squared(p.clamp(lo, hi)));
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::substrate::{Brick, Substrate};

    #[test]
    fn a_mature_collar_can_embed_in_its_bank_but_must_respect_a_suspended_ledge() {
        let mut grid = Grid::empty(17, 17, 8.);
        grid.bed.fill(20.);
        let cell = 8 * 17 + 8;
        grid.bed[cell + 1] = 21.;
        let weights = vec![1.; grid.bed.len()];
        let clearance = |grid: &Grid| {
            let site = Site {
                grid,
                cell,
                offset_m: [0.; 2],
                ground: 20.,
                bearing: (0., 1.),
                weights: &weights,
            };
            [
                site.trunk_clearance(Vec3::ZERO, Vec3::Y * 4., 7., Vec3::ZERO),
                site.trunk_clearance(Vec3::Y * 4., Vec3::Y * 8., 7., Vec3::Y),
            ]
        };
        assert_eq!(clearance(&grid), [7., 7.]);
        let ledge = Brick::Raster {
            origin: [2., 22., -0.5],
            pitch: 1.,
            size: [1; 3],
            runs: vec![(1, 7)],
        };
        Substrate::install(&mut grid, vec![ledge], &Default::default()).unwrap();
        assert_eq!(clearance(&grid), [2., 7.]);
    }

    #[test]
    fn tip_detects_a_thin_oblique_crossing_between_coarse_voxel_centres() {
        let mut grid = Grid::empty(17, 17, 8.);
        grid.bed.fill(20.);
        // This off-centre sliver occupies only 1/400 of a terrain cell in each dimension.
        let brick = Brick::Raster {
            origin: [1.21, 21.21, 1.21],
            pitch: 0.02,
            size: [1; 3],
            runs: vec![(1, 7)],
        };
        Substrate::install(&mut grid, vec![brick], &Default::default()).unwrap();
        let weights = vec![1.; 17 * 17];
        let site = Site {
            grid: &grid,
            cell: 8 * 17 + 8,
            offset_m: [0.; 2],
            ground: 20.,
            bearing: (0., 1.),
            weights: &weights,
        };
        assert!(site
            .trace(Vec3::splat(0.1), Vec3::splat(3.), false)
            .is_none());
        assert!(site
            .trace(Vec3::new(0.1, 0.1, 1.24), Vec3::new(3., 3., 1.24), false)
            .is_some());
        // A vertical proposal crossing the band must also hit when both ends are air.
        assert!(site
            .trace(Vec3::new(1.22, 0.1, 1.22), Vec3::new(1.22, 3., 1.22), false)
            .is_none());
        let a = Vec3::new(0.9, 1., 1.22);
        let b = Vec3::new(0.9, 1.5, 1.22);
        assert!(site.trace(a, b, false).is_some());
        assert!((site.wood_clearance(a, b, 0.4) - 0.31).abs() < 0.0001);
        let detour = super::super::shoot_extension(
            Vec3::ONE.normalize(),
            2.9 * f32::sqrt(3.),
            7,
            0.02,
            |dir, len| site.trace(Vec3::splat(0.1), Vec3::splat(0.1) + dir * len, false),
        )
        .unwrap();
        assert!(detour.1 < 2.9 * f32::sqrt(3.));
    }
}
