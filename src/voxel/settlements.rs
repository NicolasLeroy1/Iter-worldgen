//! Sample architectural material at the requested voxel pitch. Buildings have
//! actual wall shells, clear interiors and doors, and decks stand on supports.
use super::{Tile, WOOD};
use crate::{
    grid::Grid,
    settlement::{ground_at, Structure},
};
use glam::{DVec2, DVec3};
use std::collections::BTreeMap;

const MASONRY: u8 = 18;
const ROOF: u8 = 19;
const PAVING: u8 = 20;
const CROPS: u8 = 21;

fn xz(p: DVec3) -> DVec2 {
    DVec2::new(p.x, p.z)
}
fn xyz(p: DVec2, y: f64) -> DVec3 {
    DVec3::new(p.x, y, p.y)
}
fn remnant(p: DVec2, damage: f64) -> bool {
    damage == 0.
        || (0.5 + 0.27 * (p.x * 0.77 + p.y * 0.31).sin() + 0.22 * (p.y * 0.91 - p.x * 0.18).cos())
            > damage
}

impl Tile {
    /// Survey the supported pavement in this window. At an at-grade crossing
    /// the first road owns each column, even when sampling a thin Y window.
    #[allow(clippy::too_many_arguments)]
    fn pavement_segment(
        &self,
        g: &Grid,
        pavements: &mut BTreeMap<usize, (usize, f64, f64)>,
        owner: usize,
        a: DVec3,
        b: DVec3,
        half: f64,
        damage: f64,
    ) {
        let origin = xz(self.origin);
        let step = xz(self.step);
        let segment = xz(b - a);
        let length2 = segment.length_squared();
        let lo = ((xz(a).min(xz(b)) - DVec2::splat(half) - origin) / step)
            .ceil()
            .max(DVec2::ZERO);
        let limit = DVec2::new(self.size[0] as f64, self.size[2] as f64);
        let hi =
            (((xz(a).max(xz(b)) + DVec2::splat(half) - origin) / step).floor() + 1.).min(limit);
        // The bed tolerance and wearing course allow 20 cm at a leaf centre.
        // At the corner, grade adds up to half the leaf diagonal.
        let support = 0.20
            + (b.y - a.y).abs() / length2.sqrt()
                * f64::from(g.pitch).min(1.)
                * std::f64::consts::FRAC_1_SQRT_2;
        for z in lo.y as usize..hi.y as usize {
            for x in lo.x as usize..hi.x as usize {
                let at = origin + DVec2::new(x as f64, z as f64) * step;
                let t = ((at - xz(a)).dot(segment) / length2).clamp(0., 1.);
                let centre = a.lerp(b, t);
                let distance = at.distance_squared(xz(centre));
                let key = z * self.size[0] + x;
                if distance > half * half
                    || pavements
                        .get(&key)
                        .is_some_and(|&(old, near, _)| old < owner || near <= distance)
                {
                    continue;
                }
                if remnant(at, damage)
                    && ground_at(g, at).is_some_and(|roof| centre.y <= roof + support)
                {
                    pavements.insert(key, (owner, distance, centre.y));
                }
            }
        }
    }

    pub(super) fn settlements(&mut self, g: &Grid) {
        let mut pavements = BTreeMap::new();
        for (index, r) in g.settlements.routes.iter().enumerate() {
            self.cavern = r.kind == "cave_path";
            if let Some(plan) = r.grading.as_ref().filter(|plan| !plan.ready) {
                let mut reach = plan.worked_length_m;
                for pair in r.points.windows(2) {
                    if reach <= 0. {
                        break;
                    }
                    let a = xz(DVec3::from_array(pair[0]));
                    let segment = xz(DVec3::from_array(pair[1])) - a;
                    let length = segment.length();
                    if length > 0. && reach <= length + 1e-8 {
                        let forward = segment / length;
                        let at = a + forward * reach.min(length);
                        let side = forward.perp() * (r.width_m / 2.);
                        for foot in [at - side, at + side] {
                            if let Some(y) = ground_at(g, foot) {
                                self.limb(xyz(foot, y), xyz(foot, y + 0.80), 0.07, 0.07, WOOD);
                            }
                        }
                        break;
                    }
                    reach -= length;
                }
                continue;
            }
            for pair in r.points.windows(2) {
                let a = DVec3::from_array(pair[0]);
                let b = DVec3::from_array(pair[1]);
                let segment = xz(b - a);
                let length2 = segment.length_squared();
                if length2 < 0.0001 {
                    continue;
                }
                let half = r.width_m / 2.;
                if r.grading.is_some() {
                    self.pavement_segment(g, &mut pavements, index, a, b, half, r.damage);
                    continue;
                }
                let bridge = r.kind == "bridge";
                let thickness = if bridge { 0.6 } else { 0.20 };
                let pad = DVec3::new(half, thickness, half);
                self.paint(
                    a.min(b) - pad,
                    b.max(a) + pad,
                    if bridge { WOOD } else { PAVING },
                    |p| {
                        let t = ((xz(p) - xz(a)).dot(segment) / length2).clamp(0., 1.);
                        let center = a.lerp(b, t);
                        (xz(p) - xz(center)).length_squared() <= half * half
                            && p.y <= center.y + 0.05
                            && p.y >= center.y - thickness
                            && remnant(xz(p), r.damage)
                            && (r.stage > 0 || !bridge)
                    },
                );
                if bridge {
                    let intervals = (segment.length() / 10.).ceil().max(1.) as usize;
                    let normal = segment.normalize().perp() * half * 0.68;
                    for i in 0..=intervals {
                        let point = a.lerp(b, i as f64 / intervals as f64);
                        for offset in [-normal, normal] {
                            let foot = xz(point) + offset;
                            if let Some(bottom) = ground_at(g, foot) {
                                self.limb(xyz(foot, bottom), xyz(foot, point.y), 0.32, 0.28, WOOD);
                            }
                        }
                    }
                }
            }
        }
        self.cavern = false;
        let step = xz(self.step);
        for (key, (_, _, height)) in pavements {
            let at = xz(self.origin)
                + DVec2::new((key % self.size[0]) as f64, (key / self.size[0]) as f64) * step;
            self.paint(
                xyz(at - 0.25 * step, height - 0.20),
                xyz(at + 0.25 * step, height),
                PAVING,
                |_| true,
            );
        }
        for b in &g.settlements.structures {
            self.cavern = b.kind == "refuge";
            self.building(g, b);
        }
        self.cavern = false;
    }

    fn building(&mut self, g: &Grid, b: &Structure) {
        if b.grading.as_ref().is_some_and(|plan| !plan.ready) {
            return;
        }
        let center = DVec2::new(b.x, b.z);
        let (s, c) = b.bearing.to_radians().sin_cos();
        let forward = DVec2::new(s, -c);
        let across = forward.perp();
        let local = |p: DVec3| {
            let d = xz(p) - center;
            DVec2::new(d.dot(across), d.dot(forward))
        };
        let hw = b.width_m / 2.;
        let hl = b.length_m / 2.;
        let h = b.height_m;
        let bounds = across.abs() * hw + forward.abs() * hl;
        let lo = xyz(center - bounds, b.base_m - 8.);
        let hi = xyz(center + bounds, b.base_m + h);
        let on_plan = |v: DVec2| v.x.abs() <= hw && v.y.abs() <= hl;
        if b.kind == "refuge" {
            // Shored subterranean refuge: masonry floor plinth and side buttress walls framing
            // an interior timber lean-to bench, windbreak, and plank roof.
            self.paint(lo, xyz(center + bounds, b.base_m + 0.38), MASONRY, |p| {
                on_plan(local(p)) && p.y >= b.base_m
            });
            let beam = (0.095 * hw).min(0.16);
            let rb = (beam * 0.6).max(0.05);
            let front = -hl * 0.90;
            let back = hl * 0.90;
            let walls = h * 0.67;
            let world_pt = |lx: f64, ly: f64, lz: f64| {
                xyz(center + across * lx + forward * lz, b.base_m + ly)
            };
            let roof_y = |z_rel: f64| h * (0.94 - 0.16 * (z_rel - front) / (back - front));
            if b.stage > 0 {
                self.paint(
                    xyz(center - bounds, b.base_m + 0.38),
                    xyz(center + bounds, b.base_m + walls),
                    MASONRY,
                    |p| {
                        let v = local(p);
                        let y = p.y - b.base_m;
                        on_plan(v) && v.x.abs() > hw - 0.42 && (y <= 0.8 || remnant(v, b.damage))
                    },
                );
                for (idx, z_rel) in [front, 0., back].into_iter().enumerate() {
                    if !remnant(DVec2::new(idx as f64, z_rel), b.damage * 0.80) {
                        continue;
                    }
                    let ry = roof_y(z_rel);
                    for side in [-1., 1.] {
                        let sx = side * hw * 0.85;
                        self.limb(world_pt(sx, beam, z_rel), world_pt(sx, ry, z_rel), rb, rb, WOOD);
                    }
                    self.limb(world_pt(-hw * 0.90, ry, z_rel), world_pt(hw * 0.90, ry, z_rel), rb, rb, WOOD);
                }
            } else {
                for side in [-1., 1.] {
                    self.limb(world_pt(side * hw * 0.85, beam, front), world_pt(side * hw * 0.85, beam, back), rb, rb, WOOD);
                }
                return;
            }
            if b.stage < 2 {
                return;
            }
            self.paint(xyz(center - bounds, b.base_m), hi, WOOD, |p| {
                let v = local(p);
                let y = p.y - b.base_m;
                if !on_plan(v) || v.x.abs() > hw - 0.42 || !remnant(v, b.damage) {
                    return false;
                }
                if (v.y - back).abs() <= beam.max(0.12) && v.x.abs() <= hw * 0.82 {
                    for s_i in 0..4 {
                        let y0 = h * (0.12 + s_i as f64 * 0.115);
                        if y >= y0 && y <= y0 + h * 0.09 {
                            return true;
                        }
                    }
                }
                v.x >= -hw * 0.82
                    && v.x <= -hw * 0.10
                    && v.y >= -hl * 0.66
                    && v.y <= hl * 0.70
                    && y >= h * 0.17
                    && y <= h * 0.22
            });
            self.paint(xyz(center - bounds, b.base_m + walls - 0.32), hi, ROOF, |p| {
                let v = local(p);
                if !on_plan(v) || !remnant(v, b.damage) {
                    return false;
                }
                let top = b.base_m + walls + (h - walls) * (1. - v.x.abs() / hw);
                p.y <= top && p.y >= top - 0.32
            });
            return;
        }
        if matches!(b.kind, "fishing_boat" | "cargo_boat") {
            let draft = if b.kind == "cargo_boat" { 1.15 } else { 0.65 };
            let rail = draft * 0.85;
            let bottom = xyz(center - bounds, b.base_m - draft);
            let top = xyz(center + bounds, b.base_m + rail + 0.3);
            let hull = |p| {
                let v = local(p);
                let tip = (v.y / hl).abs();
                let y = p.y - b.base_m;
                let deck = rail + 0.3 * tip.powi(3);
                let fraction = ((y + draft) / (deck + draft)).clamp(0., 1.);
                let beam = hw * (1. - tip.powf(1.7)).max(0.) * (0.18 + 0.82 * fraction.sqrt());
                (tip <= 1. && v.x.abs() <= beam && y <= deck && y >= -draft)
                    .then(|| y < -draft + 0.18 || v.x.abs() >= beam - 0.16 || y >= deck - 0.26)
            };
            self.paint(bottom, top, WOOD, |p| {
                hull(p) == Some(true) && remnant(local(p), b.damage)
            });
            if b.damage < 0.25 {
                self.paint(bottom, top, 0, |p| hull(p) == Some(false));
            }
            if b.stage > 0 && b.damage < 0.65 {
                let mast = center + forward * hl * 0.18;
                self.limb(
                    xyz(mast, b.base_m + rail),
                    xyz(mast, b.base_m + h),
                    0.16,
                    0.08,
                    WOOD,
                );
            }
            return;
        }
        if matches!(b.kind, "quay" | "pier") {
            let spans = (b.length_m / 6.).ceil() as usize;
            for n in 0..=spans {
                for side in [-1., 1.] {
                    let foot = center
                        + across * hw * side * 0.77
                        + forward * b.length_m * (n as f64 / spans as f64 - 0.5);
                    if let Some(y) = ground_at(g, foot) {
                        self.limb(
                            xyz(foot, y.min(b.base_m)),
                            xyz(foot, b.base_m + h),
                            0.29,
                            0.24,
                            WOOD,
                        );
                    }
                }
            }
            if b.stage > 0 {
                self.paint(xyz(center - bounds, b.base_m), hi, WOOD, |p| {
                    on_plan(local(p)) && remnant(xz(p), b.damage)
                });
            }
            return;
        }
        if b.kind == "field" {
            // Each crop column follows its own bench, including after a later
            // terrain edit has moved it far above or below the surveyed floor.
            let origin = xz(self.origin);
            let pitch = xz(self.step);
            let min = ((center - bounds - origin) / pitch).ceil().max(DVec2::ZERO);
            let last = DVec2::new((self.size[0] - 1) as f64, (self.size[2] - 1) as f64);
            let max = ((center + bounds - origin) / pitch).floor().min(last);
            let spacing = if b.crop.as_ref().is_some_and(|c| c.kind == "vine") {
                3.2
            } else {
                1.7
            };
            for z in min.y as isize..=max.y as isize {
                for x in min.x as isize..=max.x as isize {
                    let at = origin + DVec2::new(x as f64, z as f64) * pitch;
                    let v = local(xyz(at, 0.));
                    let health = b.crop.as_ref().map_or(1., |crop| crop.at(v.x, b.width_m));
                    if !on_plan(v)
                        || health <= 0.08
                        || !remnant(v, b.damage)
                        || (b.stage > 0 && v.x.rem_euclid(spacing) >= 0.95 * health)
                    {
                        continue;
                    }
                    if let Some(ground) = ground_at(g, at) {
                        let top = ground + 0.10 + b.height_m * f64::from(b.stage) * 0.45 * health;
                        self.paint(
                            xyz(at - pitch * 0.25, ground),
                            xyz(at + pitch * 0.25, top),
                            CROPS,
                            |_| true,
                        );
                    }
                }
            }
            return;
        }
        self.paint(lo, xyz(center + bounds, b.base_m + 0.38), MASONRY, |p| {
            let v = local(p);
            on_plan(v)
                && (p.y >= b.base_m || v.x.abs() >= hw - 0.60 || v.y.abs() >= hl - 0.60)
                && (if b.kind == "refuge" {
                    p.y >= b.base_m
                } else {
                    ground_at(g, xz(p)).is_some_and(|ground| p.y >= ground)
                })
        });
        if b.stage == 0 {
            return;
        }
        let tower = b.kind == "tower";
        let walls = h * if tower {
            0.92
        } else if b.kind == "townhouse" {
            0.76
        } else {
            0.67
        };
        self.paint(
            xyz(center - bounds, b.base_m),
            xyz(center + bounds, b.base_m + walls),
            if b.stage == 1 { WOOD } else { MASONRY },
            |p| {
                let v = local(p);
                let y = p.y - b.base_m;
                if !on_plan(v) || (y > 0.8 && !remnant(v, b.damage)) {
                    return false;
                }
                let sides = v.x.abs() > hw - 0.42;
                let ends = v.y.abs() > hl - 0.42;
                if b.stage == 1 || b.kind == "market" {
                    return sides && ends;
                }
                if b.kind == "townhouse" {
                    if y > 2.7 && (y - 2.7).rem_euclid(3.1) < 0.22 {
                        return true;
                    }
                    let window_y = (y - 1.0).rem_euclid(3.1) < 1.3;
                    let window_x =
                        (sides && v.y.rem_euclid(3.2) < 1.1) || (ends && v.x.rem_euclid(3.2) < 1.1);
                    if window_x && window_y {
                        return false;
                    }
                }
                (sides || ends) && !(v.x.abs() < 1. && v.y < -hl + 0.5 && y < 2.6)
            },
        );
        if b.stage == 2 {
            self.paint(
                xyz(center - bounds, b.base_m + walls - 0.32),
                hi,
                if tower { MASONRY } else { ROOF },
                |p| {
                    let v = local(p);
                    if !on_plan(v) || !remnant(v, b.damage) {
                        return false;
                    }
                    let top = b.base_m
                        + if tower {
                            walls
                        } else {
                            walls + (h - walls) * (1. - v.x.abs() / hw)
                        };
                    p.y <= top && p.y >= top - 0.32
                },
            );
        }
    }
}
