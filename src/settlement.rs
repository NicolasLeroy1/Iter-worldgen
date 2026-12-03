//! Persistent settlement sites, construction and damage in world metres.
mod farm;
mod harbour;
mod refuge;
mod routes;

use crate::{
    grid::Grid,
    recipe::{hash, Form, Kind, Pass},
};
use glam::DVec2;
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Default)]
pub(crate) struct Progress {
    founded: usize,
    started: usize,
    routed: usize,
    finished: usize,
    pub(crate) damaged: BTreeSet<String>,
    first_step_done: bool,
    road_search_exhausted: bool,
}

impl Progress {
    pub(crate) fn report(&self, out: &mut serde_json::Value) {
        out["centres_founded"] = self.founded.into();
        out["structures_started"] = self.started.into();
        out["routes_started"] = self.routed.into();
        out["structures_completed"] = self.finished.into();
        out["structures_damaged"] = self.damaged.len().into();
    }
}

#[derive(Clone, Default, Serialize)]
pub struct Settlements {
    pub centres: Vec<Centre>,
    pub structures: Vec<Structure>,
    pub routes: Vec<Route>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub berths: Vec<harbour::BerthAccess>,
}

#[derive(Clone, Serialize)]
pub struct Centre {
    pub id: String,
    pub kind: &'static str,
    pub x: f64,
    pub z: f64,
    #[serde(skip)]
    attempt: u32,
    #[serde(skip)]
    credit: f64,
    #[serde(skip)]
    last_access_size: Option<usize>,
}

#[derive(Clone, Serialize)]
pub struct Structure {
    pub id: String,
    pub centre_id: String,
    pub kind: &'static str,
    pub x: f64,
    pub z: f64,
    pub base_m: f64,
    pub width_m: f64,
    pub length_m: f64,
    pub height_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop: Option<farm::Crop>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accessible: Option<bool>,
    pub bearing: f64,
    pub stage: u8,
    pub damage: f64,
    #[serde(skip)]
    work: f64,
    #[serde(skip)]
    original_ground: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) grading: Option<GradePlan>,
}

/// Fixed elevations measured on the first earthworks survey. Fields may have
/// several contour benches, while a building occupies a single working floor.
#[derive(Clone, Default, Serialize)]
pub(crate) struct GradePlan {
    pub(crate) targets: Vec<f64>,
    pub(crate) ready: bool,
}

fn is_zero_f64(v: &f64) -> bool {
    *v == 0.
}

#[derive(Clone, Serialize)]
pub struct Route {
    pub id: String,
    pub centre_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_centre_id: Option<String>,
    pub kind: &'static str,
    pub points: Vec<[f64; 3]>,
    pub width_m: f64,
    pub stage: u8,
    pub damage: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub traffic: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) grading: Option<RoadGrade>,
    #[serde(skip)]
    work: f64,
}

pub(crate) const ROAD_SURFACE_M: f64 = 0.12;

#[derive(Clone, Default, Serialize)]
pub(crate) struct RoadGrade {
    pub(crate) ready: bool,
    pub(crate) worked_length_m: f64,
    #[serde(skip)]
    pub(crate) shoulder_baseline:
        std::collections::BTreeMap<usize, std::sync::Arc<crate::voxel::surface::Cell<f64>>>,
}

impl Route {
    fn advance(&mut self, amount: f64, can_repair: bool) {
        if self.damage > 0. {
            if can_repair {
                construction(&mut self.work, &mut self.stage, &mut self.damage, amount);
            }
        } else if self.grading.as_ref().is_none_or(|bed| bed.ready) {
            construction(&mut self.work, &mut self.stage, &mut self.damage, amount);
        } else if let Some(bed) = &self.grading {
            // Crews can prepare/pave behind the moving workfront; the last
            // construction stage still needs support along the entire road.
            let length: f64 = self
                .points
                .windows(2)
                .map(|pair| ordinate(pair[0]).distance(ordinate(pair[1])))
                .sum();
            let fraction = (bed.worked_length_m / length.max(1e-8)).clamp(0., 1.);
            self.work = (self.work + amount).min(6. * fraction);
            self.stage = u8::from(self.work >= 2.);
        }
    }
}

fn direction(degrees: f64) -> DVec2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    DVec2::new(sin, -cos)
}

fn ordinate(p: [f64; 3]) -> DVec2 {
    DVec2::new(p[0], p[2])
}
fn unit(h: u32) -> f64 {
    f64::from(h) / f64::from(u32::MAX)
}

impl Centre {
    fn position(&self) -> DVec2 {
        DVec2::new(self.x, self.z)
    }
}

impl Structure {
    fn position(&self) -> DVec2 {
        DVec2::new(self.x, self.z)
    }
    pub(crate) fn record_grade(&mut self, target_base_m: f64, ready: bool, ground_delta: f64) {
        if let Some(plan) = &mut self.grading {
            plan.ready = ready;
            self.base_m = target_base_m;
            // Later landslips and burial still count against the foundation.
            self.original_ground += ground_delta;
        }
    }

    pub(crate) fn grade_bands(&self, relief_m: f64) -> usize {
        if self.kind != "field" {
            return 1;
        }
        let workable = (self.width_m / 5.).floor().max(1.) as usize;
        ((relief_m / 1.2).ceil() as usize).clamp(1, workable)
    }

    pub(crate) fn grade_band(&self, across_m: f64, bands: usize) -> usize {
        (((across_m / self.width_m + 0.5) * bands as f64) as usize).min(bands - 1)
    }

    pub(crate) fn contains(&self, p: DVec2, margin: f64) -> bool {
        let delta = p - self.position();
        let forward = direction(self.bearing);
        delta.dot(forward).abs() <= self.length_m * 0.5 + margin
            && delta.dot(forward.perp()).abs() <= self.width_m * 0.5 + margin
    }

    fn overlaps(&self, other: &Self, margin: f64) -> bool {
        let delta = other.position() - self.position();
        let a = direction(self.bearing);
        let b = direction(other.bearing);
        [a, a.perp(), b, b.perp()].into_iter().all(|axis| {
            let extent = |s: &Self, f: DVec2| {
                (s.length_m * f.dot(axis).abs() + s.width_m * f.perp_dot(axis).abs()) * 0.5
            };
            delta.dot(axis).abs() < extent(self, a) + extent(other, b) + margin
        })
    }
}

#[derive(Clone, Copy)]
struct Site {
    cell: usize,
    ground: f64,
    head: f64,
}
impl Site {
    fn wet(self) -> bool {
        self.head - self.ground > 0.30
    }
}

pub(crate) fn cell(g: &Grid, p: DVec2) -> Option<usize> {
    let [ox, oz] = g.world_origin(true);
    let pitch = f64::from(g.pitch);
    let x = ((p.x - ox) / pitch).floor() as isize;
    let z = ((p.y - oz) / pitch).floor() as isize;
    (x >= 0 && z >= 0 && x < g.width as isize && z < g.height as isize)
        .then(|| z as usize * g.width + x as usize)
}

fn position(g: &Grid, i: usize) -> DVec2 {
    let [x, z] = g.world_origin(false);
    DVec2::new(
        x + (i % g.width) as f64 * f64::from(g.pitch),
        z + (i / g.width) as f64 * f64::from(g.pitch),
    )
}

fn site(g: &Grid, p: DVec2) -> Option<Site> {
    let i = cell(g, p)?;
    let offset = p - position(g, i);
    let ground = f64::from(g.local_surface(i, [offset.x as f32, offset.y as f32]));
    let half = f64::from(g.pitch) * 0.5;
    let raw_head = crate::water::surface_head(g, i, offset.x + half, offset.y + half, ground);
    let head = g.sea_head(ground, raw_head);
    Some(Site {
        cell: i,
        ground,
        head,
    })
}

pub(crate) fn ground_at(g: &Grid, p: DVec2) -> Option<f64> {
    site(g, p).map(|s| s.ground)
}

fn terrain_gradient(g: &Grid, p: DVec2) -> DVec2 {
    let span = f64::from(g.pitch).max(4.);
    let dry_height = |at| site(g, at).filter(|s| !s.wet()).map(|s| s.ground);
    let slope =
        |axis| Some((dry_height(p + axis * span)? - dry_height(p - axis * span)?) / (2. * span));
    DVec2::new(slope(DVec2::X).unwrap_or(0.), slope(DVec2::Y).unwrap_or(0.))
}

fn near_water(g: &Grid, p: DVec2) -> bool {
    [10., 24., 38.].iter().any(|r| {
        (0..8).any(|k| site(g, p + direction(45. * f64::from(k)) * *r).is_some_and(Site::wet))
    })
}

struct Domain<'a> {
    max_road_grade: f64,
    road_resolution_m: f64,
    g: &'a Grid,
    weights: &'a [f32],
    mask: Option<&'a [u8]>,
}
impl Domain<'_> {
    fn open(&self, p: DVec2) -> Option<Site> {
        let s = site(self.g, p)?;
        (self.g.active[s.cell] && self.mask.is_none_or(|m| m[s.cell] > 0)).then_some(s)
    }
    fn dry(&self, p: DVec2) -> Option<Site> {
        self.open(p).filter(|s| !s.wet() && self.g.sea_dry(s.ground))
    }
    fn weight(&self, p: DVec2) -> f64 {
        cell(self.g, p).map_or(0., |i| f64::from(self.weights[i]))
    }
}

#[derive(Clone, Copy)]
struct Berth {
    waterward: DVec2,
    length: f64,
    level: f64,
}

/// Seek an uninterrupted strip of navigable water with a usable dry approach.
fn shore(d: &Domain, land: DVec2, heading: f64, depth: f64) -> Option<Berth> {
    let pitch = f64::from(d.g.pitch);
    let step = (pitch / 2.).clamp(2., 6.);
    for turn in [0., 45., -45., 90., -90., 135., -135., 180.] {
        let axis = direction(heading + turn);
        let mut wet_length = 0.;
        let mut level = d.dry(land)?.ground;
        for n in 1..=(68. / step).ceil() as usize {
            let distance = n as f64 * step;
            let at = land + axis * distance;
            let Some(s) = d.open(at) else { break };
            if d.open(at + axis.perp() * 2.5).is_none() || d.open(at - axis.perp() * 2.5).is_none()
            {
                break;
            }
            if s.wet() {
                wet_length += step;
                level = level.max(s.head);
                if wet_length >= 12. && s.head - s.ground >= depth {
                    if level - s.head > 5. {
                        break;
                    }
                    return Some(Berth {
                        waterward: axis,
                        length: distance,
                        level,
                    });
                }
            } else if wet_length > 0. || distance > 14. {
                break;
            }
        }
    }
    None
}

fn sample_footprint(
    p: DVec2,
    bearing: f64,
    width: f64,
    length: f64,
    pitch: f32,
    mut sample: impl FnMut(DVec2, f64) -> Option<()>,
) -> Option<()> {
    let f = direction(bearing);
    let step = (f64::from(pitch) / 2.).clamp(1., 5.);
    let nx = (width / step).ceil() as usize;
    let nz = (length / step).ceil() as usize;
    for z in 0..=nz {
        for x in 0..=nx {
            let across = width * (x as f64 / nx as f64 - 0.5);
            let at = p + f * (length * (z as f64 / nz as f64 - 0.5)) + f.perp() * across;
            sample(at, across)?;
        }
    }
    Some(())
}

fn footprint(
    d: &Domain,
    p: DVec2,
    bearing: f64,
    width: f64,
    length: f64,
    land: bool,
) -> Option<f64> {
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    sample_footprint(p, bearing, width, length, d.g.pitch, |at, _| {
        let s = if land { d.dry(at)? } else { d.open(at)? };
        low = low.min(s.ground);
        high = high.max(s.ground);
        Some(())
    })?;
    (!land || high - low <= 2. + 0.6 * width.min(length)).then_some(high)
}

/// Estimate the excavation a crew needs before reserving a street frontage.
/// The adaptive survey subsequently fixes the exact volume-balanced elevations.
fn working_floor(d: &Domain, b: &Structure) -> Option<f64> {
    use crate::voxel::column;

    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut samples = Vec::new();
    sample_footprint(
        b.position(),
        b.bearing,
        b.width_m,
        b.length_m,
        d.g.pitch,
        |at, across| {
            let s = d.dry(at)?;
            if d.weights[s.cell] <= 0. {
                return None;
            }
            let mut bottom = f64::from(d.g.floor);
            if column::detailed(d.g, s.cell) || !d.g.caves[s.cell].is_empty() {
                let [x, z] = column::corner(d.g, s.cell);
                let solid = column::spans(d.g, s.cell, at.x - x, at.y - z);
                bottom = bottom.max(solid.last()?[0] + 0.3);
            }
            low = low.min(s.ground);
            high = high.max(s.ground);
            samples.push((across, s.ground, bottom));
            Some(())
        },
    )?;
    let bands = b.grade_bands(high - low);
    let mut floors = vec![(0., 0); bands];
    for &(across, height, _) in &samples {
        let floor = &mut floors[b.grade_band(across, bands)];
        floor.0 += height;
        floor.1 += 1;
    }
    let reach = 1.2 + 0.22 * b.width_m.min(b.length_m);
    let mut highest = f64::NEG_INFINITY;
    for (across, ground, bottom) in samples {
        let (sum, n) = floors[b.grade_band(across, bands)];
        let target = sum / f64::from(n);
        if target < bottom || (target - ground).abs() > reach {
            return None;
        }
        highest = highest.max(target);
    }
    Some(highest)
}

fn build(
    id: String,
    owner: &str,
    role: &'static str,
    p: DVec2,
    base: f64,
    dims: [f64; 3],
    bearing: f64,
) -> Structure {
    Structure {
        id,
        centre_id: owner.to_owned(),
        kind: role,
        x: p.x,
        z: p.y,
        base_m: base,
        width_m: dims[0],
        length_m: dims[1],
        height_m: dims[2],
        crop: None,
        accessible: None,
        bearing: bearing.rem_euclid(360.),
        stage: 0,
        damage: 0.,
        work: 0.,
        original_ground: base,
        grading: None,
    }
}

fn construction(work: &mut f64, stage: &mut u8, damage: &mut f64, amount: f64) {
    if *damage > 0. {
        *damage = (*damage - amount / 22.).max(0.);
    } else {
        *work += amount;
        *stage = u8::from(*work >= 2.) + u8::from(*work >= 6.);
    }
}

impl Settlements {
    fn role(
        &self,
        centre: &Centre,
        number: usize,
        sample: u32,
        near_water: bool,
    ) -> (&'static str, [f64; 3]) {
        let has = |role| {
            self.structures
                .iter()
                .any(|s| s.centre_id == centre.id && s.kind == role)
        };
        if centre.kind == "farm" {
            if number == 0 {
                return ("farm", [8., 12., 6.]);
            }
            if number > 3 && !has("storehouse") {
                return ("storehouse", [9., 15., 6.]);
            }
            return (
                "field",
                [
                    15. + f64::from(sample % 9),
                    23. + f64::from(sample % 12),
                    0.7,
                ],
            );
        }
        if centre.kind == "port" {
            if !has("fishery") {
                return ("fishery", [8., 12., 5.]);
            }
            if !has("storehouse") {
                return ("storehouse", [10., 17., 7.]);
            }
        }
        if number >= 3 && !has("market") {
            return ("market", [10., 14., 6.]);
        }
        if number >= 5 && near_water && !has("mill") {
            return ("mill", [8., 10., 10.]);
        }
        if number >= 6 && !has("workshop") {
            return ("workshop", [7., 11., 6.]);
        }
        if number >= 9 && !has("tower") {
            return ("tower", [7., 7., 15.]);
        }
        if centre.kind == "town" && number >= 12 {
            if number.is_multiple_of(29) {
                return ("market", [12., 16., 7.]);
            }
            if number.is_multiple_of(11) {
                return ("workshop", [8., 13., 7.]);
            }
            if !sample.is_multiple_of(4) {
                return (
                    "townhouse",
                    [
                        6. + f64::from(sample % 3),
                        9. + f64::from(sample % 4),
                        9. + f64::from(sample % 5),
                    ],
                );
            }
        }
        if number > 2 && sample.is_multiple_of(5) {
            return ("farm", [8., 13., 6.]);
        }
        (
            "cottage",
            [
                5.5 + f64::from(sample % 3),
                7.5 + f64::from(sample % 4),
                5. + f64::from(sample % 3),
            ],
        )
    }

    fn found(&mut self, d: &Domain, op: &Pass, id: &str, kind: &'static str) -> Option<usize> {
        if kind == "port"
            && d.g.detail.is_empty()
            && d.g.substrate.is_none()
            && d.g.fractures.is_empty()
            && d.g.dissolution.is_empty()
            && !d.g.pools.active
            && d.g.bed.iter().all(|&bed| bed >= 0.)
            && d.g.water.iter().all(|&water| water < 0.3)
        {
            return None;
        }
        let origin = DVec2::new(f64::from(op.x), f64::from(op.z));
        let mut best = None;
        let mut score = f64::INFINITY;
        let step = (f64::from(op.radius) / 24.).clamp(4., 14.);
        for ring in 0..=(f64::from(op.radius) * 0.82 / step).ceil() as usize {
            let n = (ring * 7).max(1);
            for k in 0..n {
                let p = origin
                    + direction(f64::from(op.bearing) + 360. * k as f64 / n as f64)
                        * (step * ring as f64);
                let Some(s) = d.dry(p) else { continue };
                if d.weight(p) < 0.04 || self.structures.iter().any(|b| b.contains(p, 3.)) {
                    continue;
                }
                let Some(base) = footprint(d, p, 0., 6., 6., true) else {
                    continue;
                };
                if matches!(op.form, Form::Mill | Form::Fishery) && !near_water(d.g, p) {
                    continue;
                }
                let berth = if kind == "port" {
                    let Some(b) = shore(d, p, f64::from(op.bearing), 1.35) else {
                        continue;
                    };
                    let heading = b.waterward.x.atan2(-b.waterward.y).to_degrees();
                    if footprint(d, p, heading + 90., 5., 15., false).is_none()
                        || footprint(
                            d,
                            p + b.waterward * (b.length / 2.),
                            heading,
                            4.5,
                            b.length,
                            false,
                        )
                        .is_none()
                    {
                        continue;
                    }
                    Some(b)
                } else {
                    None
                };
                let cost = origin.distance(p) + 5. * (base - s.ground) + (1. - d.weight(p)) * 15.;
                if cost < score {
                    score = cost;
                    best = Some((p, berth));
                }
            }
            if score < (ring + 1) as f64 * step {
                break;
            }
        }
        let (p, berth) = best?;
        let index = self.centres.len();
        self.centres.push(Centre {
            id: id.to_owned(),
            kind,
            x: p.x,
            z: p.y,
            attempt: 0,
            credit: 4.,
            last_access_size: None,
        });
        if let Some(b) = berth {
            let heading = b.waterward.x.atan2(-b.waterward.y).to_degrees();
            self.structures.push(build(
                format!("{id}/quay"),
                id,
                "quay",
                p,
                b.level + 0.45,
                [5., 15., 0.65],
                heading + 90.,
            ));
            self.structures.push(build(
                format!("{id}/pier"),
                id,
                "pier",
                p + b.waterward * (b.length / 2.),
                b.level + 0.45,
                [4.5, b.length, 0.65],
                heading,
            ));
        }
        Some(index)
    }

    fn lot(&mut self, d: &Domain, op: &Pass, index: usize, seed: u32) {
        let centre = self.centres[index].clone();
        let completed = self
            .structures
            .iter()
            .filter(|s| s.centre_id == centre.id && s.id.contains("/lot-"))
            .count();
        if centre.kind == "building" && completed > 0 {
            return;
        }
        let anchor = centre.position();
        let id = centre.id.clone();
        let streets: Vec<_> = self
            .routes
            .iter()
            .filter(|r| {
                r.centre_id == id && r.kind == "road" && r.damage < 0.7 && r.points.len() >= 2
            })
            .collect();
        for _ in 0..24 {
            let attempt = self.centres[index].attempt;
            self.centres[index].attempt += 1;
            let key = hash(attempt as i32, op.x, seed ^ (op.z as u32));
            let mut start = anchor;
            let mut angle = f64::from(op.bearing) + f64::from((key >> 8) % 4) * 90.;
            let mut width = if completed < 3 { 4.5 } else { 3.6 };
            let mut infill = false;
            if let Some(street) = streets.get((key as usize) % streets.len().max(1)) {
                let i = (key.rotate_left(7) as usize) % (street.points.len() - 1);
                let a = ordinate(street.points[i]);
                let b = ordinate(street.points[i + 1]);
                let tangent = b - a;
                let heading = tangent.x.atan2(-tangent.y).to_degrees();
                infill = centre.kind == "town" && !key.rotate_left(17).is_multiple_of(3);
                if infill {
                    start = a.lerp(b, unit(key.rotate_left(16)));
                    angle = heading;
                    width = street.width_m;
                } else if !key.is_multiple_of(7) {
                    start = if key.is_multiple_of(3) {
                        b
                    } else {
                        ordinate(*street.points.last().unwrap())
                    };
                    angle = heading + 90. * f64::from((key >> 12) % 4);
                }
            }
            if !infill {
                angle += (unit(key.rotate_left(11)) - 0.5) * 32.;
                if centre.kind != "building" {
                    angle = routes::street_bearing(d, start, angle);
                }
            }
            let axis = direction(angle);
            let distance = if infill {
                0.
            } else if centre.kind == "building" {
                3.
            } else {
                15. + unit(key.rotate_left(6)) * 22.
            };
            let end = start + axis * distance;
            let waterside = near_water(d.g, end);
            let (role, dims) = match op.form {
                Form::Tower => ("tower", [7., 7., 15.]),
                Form::Mill if waterside => ("mill", [8., 10., 10.]),
                Form::Fishery if waterside => ("fishery", [8., 12., 5.]),
                Form::Mill | Form::Fishery => continue,
                Form::Market => ("market", [10., 14., 6.]),
                Form::Storehouse => ("storehouse", [10., 17., 7.]),
                Form::Workshop => ("workshop", [7., 11., 6.]),
                Form::Farmstead => ("farm", [8., 13., 6.]),
                _ => self.role(&self.centres[index], completed, key, waterside),
            };
            let side = if key & 256 == 0 { -1. } else { 1. };
            let normal = axis.perp() * side;
            let mut p = end + normal * ((dims[0] + width) / 2. + 1.);
            let bearing = if role == "field" {
                let heading = farm::contour(d.g, p, angle);
                // A rotated parcel still needs frontage clear of its own lane.
                let forward = direction(heading);
                let frontage = dims[0] * forward.perp().dot(normal).abs()
                    + dims[1] * forward.dot(normal).abs();
                p = end + normal * ((frontage + width) / 2. + 1.);
                heading
            } else {
                angle
            };
            let w = d.weight(p);
            if w <= 0. || unit(key.rotate_right(5)) * 0.85 > w {
                continue;
            }
            let sid = format!("{id}/lot-{completed}");
            let mut building = build(sid.clone(), &id, role, p, 0., dims, bearing);
            building.grading = Some(GradePlan::default());
            if role == "field" {
                let vines = op.form == Form::Vineyard;
                building.crop = Some(farm::Crop::new(vines));
                if vines {
                    building.height_m = 1.65;
                }
            }
            if self.structures.iter().any(|s| building.overlaps(s, 1.)) {
                continue;
            }
            if d.g.ecology.stems().any(|(i, stem)| {
                let at = position(d.g, i)
                    + DVec2::new(f64::from(stem.offset_m[0]), f64::from(stem.offset_m[1]));
                building.contains(at, 0.5 + f64::from(stem.radius) * 0.12)
            }) {
                continue;
            }
            if self.routes.iter().any(|road| {
                road.points
                    .iter()
                    .any(|&v| building.contains(ordinate(v), road.width_m / 2. + 0.5))
            }) {
                continue;
            }
            let Some(base) = working_floor(d, &building) else {
                continue;
            };
            building.base_m = base;
            if !infill {
                let Some(span) =
                    routes::street(d, &self.structures, &self.routes, start, end, width)
                else {
                    continue;
                };
                self.add_path(vec![span], &id, &sid, width);
            }
            self.structures.push(building);
            return;
        }
    }

    fn add_path(&mut self, path: Vec<routes::Span>, owner: &str, prefix: &str, width: f64) {
        for (n, span) in path.into_iter().enumerate() {
            self.routes.push(Route {
                id: format!("{prefix}/link-{n}"),
                centre_id: owner.to_owned(),
                target_centre_id: None,
                kind: if span.bridge { "bridge" } else { "road" },
                grading: (!span.bridge).then(RoadGrade::default),
                points: span.points,
                width_m: width,
                stage: 0,
                damage: 0.,
                traffic: 0.,
                work: 0.,
            });
        }
    }

    /// Entry points are actual lane samples already connected to this centre.
    fn entrances(&self, centre: &Centre, towards: DVec2) -> Vec<DVec2> {
        let mut points: Vec<_> = self
            .routes
            .iter()
            .filter(|r| r.centre_id == centre.id && r.kind == "road" && r.damage < 0.6)
            .flat_map(|r| r.points.iter().map(|&p| ordinate(p)))
            .collect();
        points.sort_by(|a, b| {
            a.distance_squared(towards)
                .total_cmp(&b.distance_squared(towards))
        });
        let mut entries = vec![centre.position()];
        for p in points {
            if entries
                .iter()
                .all(|q| p.distance_squared(*q) > 8.0_f64.powi(2))
            {
                entries.push(p);
                if entries.len() == 6 {
                    break;
                }
            }
        }
        entries
    }

    fn connect_ward(&mut self, d: &Domain, index: usize, radius: u32) {
        if index == 0 {
            return;
        }
        let own = &self.centres[index];
        let has_viable_route = self.routes.iter().any(|r| {
            r.centre_id == own.id && r.target_centre_id.is_some() && r.damage < 0.65
        });
        if has_viable_route {
            return;
        }
        // A newly built street or damaged crossing can warrant an alternate detour.
        // Re-running the same search on every unchanged construction tick adds no access.
        if own.last_access_size == Some(self.routes.len()) {
            return;
        }
        self.centres[index].last_access_size = Some(self.routes.len());
        let own = &self.centres[index];
        let mut peers: Vec<_> = self.centres[..index]
            .iter()
            .filter(|c| {
                c.kind != "refuge" && c.position().distance(own.position()) <= f64::from(radius)
            })
            .collect();
        peers.sort_by(|a, b| {
            a.position()
                .distance_squared(own.position())
                .total_cmp(&b.position().distance_squared(own.position()))
        });
        for peer in peers {
            let sources = self.entrances(own, peer.position());
            let targets = self.entrances(peer, own.position());
            let mut candidates: Vec<_> = sources
                .iter()
                .flat_map(|a| targets.iter().map(move |b| (*a, *b)))
                .filter(|(a, b)| a.distance(*b) > 2. && a.distance(*b) <= f64::from(radius))
                .collect();
            candidates.sort_by(|(a, b), (c, e)| {
                a.distance_squared(*b).total_cmp(&c.distance_squared(*e))
            });
            let direct = candidates.iter().find_map(|&(a, b)| {
                let span = routes::street(d, &self.structures, &self.routes, a, b, 4.5)?;
                let path = vec![span];
                (routes::path_cost(&path, d.preferred_grade()) <= a.distance(b) * 1.12)
                    .then_some(path)
            });
            let path = direct.or_else(|| {
                candidates
                    .into_iter()
                    .take(9)
                    .filter_map(|(a, b)| {
                        let path =
                            routes::connect(d, &self.structures, &self.routes, a, b, radius)?;
                        // Compare journeys between the same two centres: an
                        // outlying lane still costs its users the walk into town.
                        let access = a.distance(own.position()) + b.distance(peer.position());
                        Some((routes::path_cost(&path, d.preferred_grade()) + access, path))
                    })
                    .min_by(|(a, _), (b, _)| a.total_cmp(b))
                    .map(|(_, path)| path)
            });
            if let Some(path) = path {
                let id = own.id.clone();
                let target = peer.id.clone();
                let first = self.routes.len();
                self.add_path(path, &id, &format!("{id}/approach"), 4.5);
                for r in &mut self.routes[first..] {
                    r.target_centre_id = Some(target.clone());
                }
                return;
            }
        }
    }

    pub(crate) fn advance(
        &mut self,
        g: &mut Grid,
        op: &Pass,
        weights: &[f32],
        mask: Option<&[u8]>,
        seed: u32,
        progress: &mut Progress,
    ) {
        if !progress.first_step_done {
            // Terrain, masked areas or a neighbouring ward may have changed between authored passes.
            for c in &mut self.centres {
                c.last_access_size = None;
            }
            progress.first_step_done = true;
        }
        let before = (
            self.centres.len(),
            self.structures.len(),
            self.routes.len(),
            self.structures.iter().filter(|s| s.stage == 2).count(),
        );
        self.step(g, op, weights, mask, seed, progress);
        for s in &mut self.structures[before.1..] {
            if let Some(at) = site(g, s.position()) {
                s.original_ground = at.ground;
            }
        }
        progress.founded += self.centres.len() - before.0;
        progress.started += self.structures.len() - before.1;
        progress.routed += self.routes.len() - before.2;
        progress.finished += self.structures.iter().filter(|s| s.stage == 2).count() - before.3;
    }

    fn step(
        &mut self,
        g: &mut Grid,
        op: &Pass,
        weights: &[f32],
        mask: Option<&[u8]>,
        seed: u32,
        progress: &mut Progress,
    ) {
        let d = Domain {
            g,
            weights,
            mask,
            road_resolution_m: f64::from(op.resolution_m.unwrap_or(1.).min(1.)),
            max_road_grade: op
                .max_road_grade_pct
                .map_or(routes::DEFAULT_MAX_GRADE, |v| f64::from(v) / 100.),
        };
        let origin = DVec2::new(f64::from(op.x), f64::from(op.z));
        let rate = f64::from(op.strength).sqrt();
        if op.form == Form::Refuge {
            refuge::advance(self, &d, op, rate);
            return;
        }
        if op.kind == Kind::Ruin {
            let mut rubble = Vec::new();
            for s in &mut self.structures {
                let w = d.weight(s.position());
                let damage = (s.damage + w * rate * 0.055).min(1.);
                if damage > s.damage {
                    progress.damaged.insert(s.id.clone());
                    if !matches!(s.kind, "field" | "fishing_boat" | "cargo_boat" | "pier" | "refuge")
                        && s.stage > 0
                    {
                        if let Some(c) = cell(g, s.position()) {
                            rubble.push((c, (damage - s.damage) as f32 * 0.18));
                        }
                    }
                }
                s.damage = damage;
            }
            for r in &mut self.routes {
                let impact = r.points.iter().map(|&v| d.weight(ordinate(v))).sum::<f64>()
                    / r.points.len() as f64;
                r.damage = (r.damage + impact * rate * 0.055).min(1.);
            }
            for (c, amount) in rubble {
                if g.active[c] {
                    g.deposit_layer(c, 5, amount);
                }
            }
            return;
        }
        let route_repairable = |r: &Route| {
            let mut hit = 0usize;
            let mut valid = 0usize;
            for &pt in &r.points {
                let p = ordinate(pt);
                if d.weight(p) > 0. {
                    hit += 1;
                    if let Some(s) = d.open(p) {
                        let buried = s.ground - pt[1] > 1.0;
                        if !s.wet() && !buried && (r.kind == "bridge" || d.g.sea_dry(s.ground)) {
                            valid += 1;
                        }
                    }
                }
            }
            hit > 0 && valid * 2 >= hit
        };
        if op.kind == Kind::Road {
            if progress.road_search_exhausted {
                return;
            }
            let prefix = format!("road/{}/{}/", op.x, op.z);
            let mut existing = false;
            for r in self.routes.iter_mut().filter(|r| r.id.starts_with(&prefix)) {
                let ok = route_repairable(r);
                r.advance(rate, ok);
                existing = true;
            }
            if existing || d.dry(origin).is_none() {
                return;
            }
            let mut candidates: Vec<_> = self
                .centres
                .iter()
                .filter(|c| c.kind != "refuge")
                .map(|c| (c, c.position().distance(origin)))
                .filter(|(_, r)| *r <= f64::from(op.radius) && *r > 3.)
                .collect();
            candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
            for (c, _) in candidates {
                let owner = c.id.clone();
                let entries = self.entrances(c, origin);
                if let Some(path) = entries.into_iter().find_map(|a| {
                    routes::connect(&d, &self.structures, &self.routes, a, origin, op.radius)
                }) {
                    self.add_path(path, &owner, prefix.trim_end_matches('/'), 4.5);
                    return;
                }
            }
            // Only moving water can open a different route in the remainder
            // of this road gesture. An interleaved edit starts a new runtime.
            progress.road_search_exhausted = !g.pools.active;
            return;
        }
        let kind = match op.kind {
            Kind::Building => "building",
            Kind::Town => "town",
            Kind::Port => "port",
            Kind::Farm => "farm",
            _ => return,
        };
        let id = format!("{kind}/{}/{}", op.x, op.z);
        let index = self.centres.iter().position(|c| c.id == id);
        let Some(index) = index.or_else(|| self.found(&d, op, &id, kind)) else {
            return;
        };
        let centre = self.centres[index].position();
        self.connect_ward(&d, index, op.radius * 2);
        for s in self.structures.iter_mut().filter(|s| s.centre_id == id) {
            if s.damage == 0. && s.grading.as_ref().is_some_and(|plan| !plan.ready) {
                continue;
            }
            let p = s.position();
            if d.weight(p) > 0. && (matches!(s.kind, "quay" | "pier") || d.dry(p).is_some()) {
                construction(&mut s.work, &mut s.stage, &mut s.damage, rate * d.weight(p));
            }
        }
        for r in self
            .routes
            .iter_mut()
            .filter(|r| r.centre_id == id && !r.id.starts_with("road/"))
        {
            let ok = route_repairable(r);
            r.advance(rate, ok);
        }
        let crews = if kind == "town" {
            let homes = self
                .structures
                .iter()
                .filter(|s| {
                    s.centre_id == id
                        && s.stage == 2
                        && s.damage < 0.4
                        && matches!(s.kind, "cottage" | "townhouse" | "farm")
                })
                .count();
            let mut partners = std::collections::BTreeMap::new();
            for r in self.routes.iter().filter(|r| r.target_centre_id.is_some()) {
                let target = r.target_centre_id.as_deref().unwrap();
                let peer = if r.centre_id == id {
                    target
                } else if target == id {
                    &r.centre_id
                } else {
                    continue;
                };
                *partners.entry(peer).or_insert(true) &= r.stage == 2 && r.damage < 0.4;
            }
            1. + ((homes.saturating_sub(2) as f64).sqrt() * 0.95).min(8.)
                + partners.values().filter(|&&open| open).count() as f64 * 0.8
        } else {
            1.
        };
        if kind == "port" {
            harbour::advance(self, &d, &id);
        }
        self.centres[index].credit += rate * d.weight(centre) * crews;
        while self.centres[index].credit >= 4. {
            self.centres[index].credit -= 4.;
            self.lot(&d, op, index, seed);
        }
    }
}

/// Damage remembers the worst exposure so a drained street or buried building
/// can be identified and repaired in a later growth pass.
pub(crate) fn assess(g: &mut Grid) {
    if g.settlements.centres.is_empty() {
        return;
    }
    let mut state = std::mem::take(&mut g.settlements);
    refuge::inspect(g, &mut state);
    for b in &mut state.structures {
        if b.kind == "refuge" {
            continue;
        }
        let Some(s) = site(g, b.position()) else {
            continue;
        };
        if !g.active[s.cell] {
            continue;
        }
        if matches!(b.kind, "cargo_boat" | "fishing_boat") {
            let draft = harbour::draft(b.kind);
            b.base_m = s.head.max(s.ground + draft);
            let lava = g.lava[s.cell] > 0.1
                && (g.top_deposit_material(s.cell) == Some(7)
                    || (g.strata[s.cell].is_empty() && g.lava[s.cell] > g.sediment[s.cell] + 0.1));
            if lava {
                b.damage = 1.;
            } else if s.head <= s.ground + 0.15 {
                let stranding = ((draft - (s.head - s.ground)).max(0.) / draft).clamp(0.2, 0.8);
                b.damage = b.damage.max(stranding);
            }
            continue;
        }
        if b.kind == "field" {
            farm::waterlog(g, b);
            continue;
        }
        let forward = direction(b.bearing);
        let right = forward.perp();
        let graded = b.grading.is_some();
        let ref_ground = if graded && b.stage >= 1 {
            b.base_m
        } else {
            b.original_ground
        };
        let samples = if b.stage == 0 || matches!(b.kind, "quay" | "pier") {
            vec![(b.position(), true)]
        } else {
            vec![
                (b.position(), true),
                (b.position() + forward * (b.length_m * 0.28) + right * (b.width_m * 0.28), false),
                (b.position() + forward * (b.length_m * 0.28) - right * (b.width_m * 0.28), false),
                (b.position() - forward * (b.length_m * 0.28) + right * (b.width_m * 0.28), false),
                (b.position() - forward * (b.length_m * 0.28) - right * (b.width_m * 0.28), false),
            ]
        };
        let mut worst: f64 = 0.;
        for (pt, is_center) in samples {
            let Some(sample) = site(g, pt) else {
                continue;
            };
            if !g.active[sample.cell] {
                continue;
            }
            let flooded = if sample.wet() {
                (sample.head - b.base_m - 0.8) / 3.
            } else {
                0.
            };
            let shift_tol = if is_center { 1.5 } else { 2.0 };
            let shifted = if is_center || b.stage >= 2 {
                ((sample.ground - ref_ground).abs() - shift_tol) / 4.
            } else {
                0.
            };
            let lava = if g.lava[sample.cell] > 0.25
                && (g.top_deposit_material(sample.cell) == Some(7)
                    || (g.strata[sample.cell].is_empty()
                        && g.lava[sample.cell] > g.sediment[sample.cell] + 0.25))
            {
                1.
            } else {
                0.
            };
            worst = worst.max(flooded).max(shifted).max(lava);
        }
        b.damage = b.damage.max(worst.clamp(0., 1.));
    }
    for road in &mut state.routes {
        if road.kind == "cave_path" {
            continue;
        }
        let mut worst: f64 = 0.;
        for &p in &road.points {
            let Some(s) = site(g, ordinate(p)) else {
                continue;
            };
            if !g.active[s.cell] {
                continue;
            }
            let supported = road.grading.as_ref().is_none_or(|bed| bed.ready);
            let buried = if supported { s.ground - p[1] } else { 0. };
            let washed_out = if supported && road.kind == "road" {
                p[1] - s.ground - 1.6
            } else {
                0.
            };
            worst = worst
                .max(if s.wet() {
                    (s.head - p[1] - 0.8) / 3.
                } else {
                    0.
                })
                .max((buried - 1.) / 3.)
                .max(washed_out / 3.);
        }
        road.damage = road.damage.max(worst.min(1.));
        if road.stage >= 2 && road.damage < 0.35 {
            road.traffic = (road.traffic + 0.1).min(10.0);
        } else if road.damage >= 0.55 {
            road.traffic = (road.traffic * 0.5).max(0.0);
        }
    }
    harbour::sound(g, &mut state);
    g.settlements = state;
}

/// Return coastal/erosion armor `[0..1]` provided by intact structures or paved routes on cell `i`.
pub(crate) fn cell_armor(g: &Grid, i: usize) -> f32 {
    if g.settlements.structures.is_empty() && g.settlements.routes.is_empty() {
        return 0.;
    }
    let [wx, wz] = g.world_origin(false);
    let (px, pz) = g.pos(i);
    let pt = DVec2::new(
        f64::from(px) + (wx - f64::from(g.origin[0])),
        f64::from(pz) + (wz - f64::from(g.origin[1])),
    );
    let pad = f64::from(g.pitch) * 0.5;
    if g.settlements.structures.iter().any(|b| {
        b.damage < 0.7 && b.kind == "wall" && b.contains(pt, pad)
    }) {
        return 0.96;
    }
    if g.settlements.structures.iter().any(|b| {
        b.damage < 0.7 && !matches!(b.kind, "field" | "fishing_boat" | "cargo_boat") && b.contains(pt, pad)
    }) {
        return 0.92;
    }
    if g.settlements.routes.iter().any(|r| {
        r.damage < 0.7
            && r.stage >= 1
            && r.points.windows(2).any(|seg| {
                let a = DVec2::new(seg[0][0], seg[0][2]);
                let b = DVec2::new(seg[1][0], seg[1][2]);
                let ab = b - a;
                let len2 = ab.length_squared();
                let t = if len2 > 1e-8 { ((pt - a).dot(ab) / len2).clamp(0., 1.) } else { 0. };
                pt.distance(a + ab * t) < r.width_m * 0.5 + pad
            })
    }) {
        return 0.65;
    }
    0.
}

pub(crate) fn add_wall_segment(
    g: &mut Grid,
    centre_id: &str,
    id: &str,
    origin: [f64; 3],
    dims: [f64; 3],
    bearing: f64,
) {
    let [x, base_m, z] = origin;
    let [width_m, length_m, height_m] = dims;
    if !g.settlements.centres.iter().any(|c| c.id == centre_id) {
        g.settlements.centres.push(Centre {
            id: centre_id.to_owned(),
            kind: "wall",
            x,
            z,
            attempt: 0,
            credit: 0.,
            last_access_size: None,
        });
    }
    if g.settlements.structures.iter().any(|s| s.id == id) {
        return;
    }
    g.settlements.structures.push(Structure {
        id: id.to_owned(),
        centre_id: centre_id.to_owned(),
        kind: "wall",
        x,
        z,
        base_m,
        width_m,
        length_m,
        height_m,
        crop: None,
        accessible: None,
        bearing,
        stage: 2,
        damage: 0.,
        work: 1.,
        original_ground: base_m,
        grading: None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_road_cut_can_cross_a_deep_gallery_but_preserves_a_thin_roof() {
        let mut g = Grid::empty(17, 17, 1.);
        let weights = vec![1.; g.bed.len()];
        for i in 0..g.bed.len() {
            let ridge = g.pos(i).0.abs() < 1.1;
            g.bed[i] = if ridge { 10.6 } else { 10. };
            if ridge {
                g.caves[i] = vec![[5., 8.]];
            }
        }
        let survey = |g: &Grid| {
            routes::street(
                &Domain {
                    road_resolution_m: 1.,
                    max_road_grade: 0.16,
                    g,
                    weights: &weights,
                    mask: None,
                },
                &[],
                &[],
                DVec2::new(-6., 0.),
                DVec2::new(6., 0.),
                4.5,
            )
        };
        assert!(survey(&g).is_some());
        for cave in g.caves.iter_mut().filter(|v| !v.is_empty()) {
            cave[0][1] = 10.5;
        }
        assert!(survey(&g).is_none());
    }

    #[test]
    fn a_cuttable_slope_rejects_the_same_foundation_above_a_thin_cave_roof() {
        let mut g = Grid::empty(17, 17, 1.);
        for i in 0..g.bed.len() {
            g.bed[i] = if g.pos(i).0 > 0. { 12. } else { 10. };
        }
        let weights = vec![1.; g.bed.len()];
        let b = build(
            "house".into(),
            "town",
            "cottage",
            DVec2::ZERO,
            10.,
            [6., 8., 5.],
            0.,
        );
        let floor = |g: &Grid| {
            working_floor(
                &Domain {
                    road_resolution_m: 1.,
                    max_road_grade: routes::DEFAULT_MAX_GRADE,
                    g,
                    weights: &weights,
                    mask: None,
                },
                &b,
            )
        };
        assert!(floor(&g).is_some_and(|h| (10. ..12.).contains(&h)));
        for i in 0..g.bed.len() {
            if g.bed[i] == 12. {
                g.caves[i] = vec![[6., 11.6]];
            }
        }
        assert_eq!(floor(&g), None);
    }
}
