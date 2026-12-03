use super::{direction, site, terrain_gradient, DVec2, Grid, Structure};
use serde::Serialize;

#[derive(Clone, Serialize)]
pub struct Crop {
    pub kind: &'static str,
    /// Surviving plants in five strips across the parcel, in the lot's local X direction.
    pub health: [f64; 5],
}
impl Crop {
    pub(super) fn new(vines: bool) -> Self {
        Self {
            kind: if vines { "vine" } else { "grain" },
            health: [1.; 5],
        }
    }
    pub(crate) fn at(&self, across: f64, width: f64) -> f64 {
        self.health[((across / width + 0.5) * 5.).floor().clamp(0., 4.) as usize]
    }
}

pub(super) fn contour(g: &Grid, p: DVec2, fallback: f64) -> f64 {
    let gradient = terrain_gradient(g, p);
    if gradient.length() < 0.035 {
        return fallback;
    }
    let along = gradient.perp();
    along.x.atan2(-along.y).to_degrees()
}

pub(super) fn waterlog(g: &Grid, parcel: &mut Structure) {
    let at = parcel.position();
    let along = direction(parcel.bearing);
    let across = along.perp();
    let ready = parcel.grading.as_ref().is_none_or(|plan| plan.ready);
    let targets = parcel.grading.as_ref().map(|plan| plan.targets.clone());
    let fallback_ground = parcel.original_ground;
    let width_m = parcel.width_m;
    let length_m = parcel.length_m;
    let Some(crop) = parcel.crop.as_mut() else {
        return;
    };
    let mut damaged_strips = 0.;
    for (i, health) in crop.health.iter_mut().enumerate() {
        let across_m = (i as f64 / 5. - 0.4) * width_m;
        let centre = at + across * across_m;
        let bench_ground = targets
            .as_ref()
            .filter(|t| !t.is_empty())
            .map_or(fallback_ground, |t| {
                // Compare against the highest bench within the strip width so an internal
                // terrace riser along the strip centre is not mistaken for external burial.
                let lo = ((((across_m - 0.05 * width_m) / width_m + 0.5) * t.len() as f64)
                    .floor() as isize)
                    .clamp(0, t.len() as isize - 1) as usize;
                let hi = ((((across_m + 0.05 * width_m) / width_m + 0.5) * t.len() as f64)
                    .floor() as isize)
                    .clamp(0, t.len() as isize - 1) as usize;
                t[lo..=hi].iter().copied().fold(f64::NEG_INFINITY, f64::max)
            });
        let mut drowning = 0.;
        let mut buried_or_burned = false;
        let mut count = 0.;
        for fraction in [-0.35, 0., 0.35] {
            let Some(s) = site(g, centre + along * (fraction * length_m)) else {
                continue;
            };
            count += 1.;
            drowning += ((s.head - s.ground - 0.1) / 0.9).clamp(0., 1.);
            let lava = g.lava[s.cell] > 0.15
                && (g.top_deposit_material(s.cell) == Some(7)
                    || (g.strata[s.cell].is_empty() && g.lava[s.cell] > g.sediment[s.cell] + 0.15));
            let buried = ready && s.ground - bench_ground > 0.6;
            if lava || buried {
                buried_or_burned = true;
            }
        }
        if buried_or_burned {
            *health = 0.;
            damaged_strips += 1.;
            continue;
        }
        let drowning = if count > 0. { drowning / count } else { 0. };
        let loss = if crop.kind == "vine" { 0.17 } else { 0.25 };
        *health = (*health * (1. - drowning * loss) + 0.018 * (1. - *health) * (1. - drowning))
            .clamp(0., 1.);
        if *health <= 0.1 {
            damaged_strips += 1.;
        }
    }
    if damaged_strips > 0. && ready {
        parcel.damage = parcel.damage.max(damaged_strips / 5.);
    }
}
