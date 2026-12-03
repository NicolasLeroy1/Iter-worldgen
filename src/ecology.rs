//! Above-ground vegetation and nearshore sand, advanced on the same clock as terrain.
use crate::{
    grid::Grid,
    recipe::{hash, noise, smooth, Form, Kind, Pass},
};
use serde::Serialize;
use std::collections::BTreeMap;
mod succession;
pub(crate) use succession::advance as succession;

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Species {
    Tree,
    Mushroom,
}

#[derive(Clone, Serialize)]
pub struct Plant {
    pub species: Species,
    pub id: String,
    pub offset_m: [f32; 2],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cap_profile: Vec<f32>,
    #[serde(skip)]
    pub crown: Option<crate::tree::Crown>,
    #[serde(skip)]
    pub collar_ground_m: Option<f32>,
    #[serde(skip_serializing_if = "Form::natural")]
    pub form: Form,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub biome_type: Option<&'static str>,
    pub height: f32,
    pub radius: f32,
    pub bearing: u32,
    pub variant: u32,
    pub stage: u8,
}

pub(crate) fn classify_tree_biome(g: &Grid, i: usize, ground_m: f32) -> &'static str {
    let wet = g.water.get(i).copied().unwrap_or(0.) > 0.08
        || g.water_table.get(i).copied().unwrap_or(0.) > 0.45;
    let snowy = g.snow.get(i).copied().unwrap_or(0.) > 0.02;
    let cold_alt = ground_m > g.sea_level.unwrap_or(0.) + 120.;
    if wet {
        "wetland"
    } else if snowy || cold_alt {
        "conifer"
    } else if g.sediment.get(i).copied().unwrap_or(0.) < 0.25
        && g.rain.get(i).copied().unwrap_or(1.) < 0.7
    {
        "pioneer"
    } else {
        "broadleaf"
    }
}

#[derive(Clone, Default)]
pub struct Ecology {
    pub plants: BTreeMap<usize, Plant>,
    succession_year: u32,
    pub(crate) companions: BTreeMap<usize, BTreeMap<String, Plant>>,
    pub herbs: Vec<f32>,
    pub flowers: Vec<f32>,
    cover: BTreeMap<usize, std::sync::Arc<crate::voxel::surface::Cell<[f32; 2]>>>,
    pub sand: Vec<f32>,
}

impl Ecology {
    pub(crate) fn cover_at(&self, i: usize, x: f64, z: f64) -> [f32; 2] {
        self.cover.get(&i).map_or_else(
            || {
                [
                    self.herbs.get(i).copied().unwrap_or(0.),
                    self.flowers.get(i).copied().unwrap_or(0.),
                ]
            },
            |p| *p.get(x, z),
        )
    }
    pub(crate) fn at(&self, i: usize, offset: [f32; 2]) -> Option<&Plant> {
        self.plants
            .get(&i)
            .into_iter()
            .chain(self.companions.get(&i).into_iter().flat_map(|m| m.values()))
            .find(|p| p.offset_m == offset)
    }
    fn by_id_mut(&mut self, i: usize, id: &str) -> &mut Plant {
        if self.plants[&i].id == id {
            self.plants.get_mut(&i).unwrap()
        } else {
            self.companions.get_mut(&i).unwrap().get_mut(id).unwrap()
        }
    }

    pub(crate) fn stems(&self) -> impl Iterator<Item = (usize, &Plant)> {
        self.plants.iter().flat_map(|(&i, p)| {
            std::iter::once(p)
                .chain(
                    self.companions
                        .get(&i)
                        .into_iter()
                        .flat_map(|ps| ps.values()),
                )
                .map(move |p| (i, p))
        })
    }
    pub fn swap_columns(&mut self, a: usize, b: usize) {
        if !self.flowers.is_empty() {
            self.flowers.swap(a, b);
        }
        if !self.herbs.is_empty() {
            self.herbs.swap(a, b);
        }
        if !self.sand.is_empty() {
            self.sand.swap(a, b);
        }
        crate::grid::swap_sparse(&mut self.companions, a, b);
        crate::grid::swap_sparse(&mut self.plants, a, b);
        crate::grid::swap_sparse(&mut self.cover, a, b);
    }

    pub(crate) fn uproot(&mut self, cell: usize, removed: impl Fn(&Plant) -> bool) {
        if self.plants.get(&cell).is_some_and(&removed) {
            self.plants.remove(&cell);
        }
        if let Some(others) = self.companions.get_mut(&cell) {
            others.retain(|_, p| !removed(p));
            if let std::collections::btree_map::Entry::Vacant(slot) = self.plants.entry(cell) {
                if let Some((_, p)) = others.pop_first() {
                    slot.insert(p);
                }
            }
            if others.is_empty() {
                self.companions.remove(&cell);
            }
        }
    }
    pub fn clear_plants(&mut self, cell: usize) {
        self.plants.remove(&cell);
        self.companions.remove(&cell);
        self.clear_cover(cell);
    }
    pub(crate) fn clear_cover(&mut self, cell: usize) {
        self.cover.remove(&cell);
        if !self.flowers.is_empty() {
            self.flowers[cell] = 0.;
        }
        if !self.herbs.is_empty() {
            self.herbs[cell] = 0.;
        }
    }
}

pub(crate) fn habitat(g: &Grid, i: usize) -> f32 {
    suitability(
        g.top(i),
        g.sea_level,
        g.water[i],
        g.lava[i],
        g.sediment[i],
        g.rain[i],
        g.cohesion[i],
    )
}

fn suitability(
    ground: f32,
    sea_level: Option<f32>,
    water: f32,
    lava: f32,
    soil: f32,
    rain: f32,
    cohesion: f32,
) -> f32 {
    if sea_level.is_some_and(|sl| ground <= sl) || water >= 1.5 || lava > soil + 0.5 {
        return 0.;
    }
    let moisture = (0.25 + 0.55 * rain + 0.2 * water).clamp(0.1, 1.);
    moisture * (1. - smooth(0.3, 1.5, water)) * (1. - 0.55 * cohesion)
}

pub(crate) fn habitat_at(g: &Grid, i: usize, offset: [f32; 2]) -> f32 {
    if !crate::voxel::column::detailed(g, i) {
        return habitat(g, i);
    }
    let [x, z] = crate::voxel::column::corner(g, i);
    let half = f64::from(g.pitch) / 2.;
    let column = crate::voxel::detail::Column::at(
        g,
        i,
        x + half + f64::from(offset[0]),
        z + half + f64::from(offset[1]),
    );
    let layers = column.layers;
    let head = crate::water::surface_head(
        g,
        i,
        half + f64::from(offset[0]),
        half + f64::from(offset[1]),
        layers.top(),
    );
    let water = (head - layers.top()).max(0.) as f32;
    let rock = column.material(g, i, layers.bed.next_down());
    let cohesion = g
        .substrate
        .as_ref()
        .filter(|_| rock > 0)
        .map_or(g.cohesion[i], |s| s.cohesion(rock));
    suitability(
        layers.top() as f32,
        g.sea_level,
        water,
        layers.lava as f32,
        layers.sediment as f32,
        g.rain[i],
        cohesion,
    )
}

fn cell_at(g: &Grid, x: f32, z: f32) -> Option<usize> {
    let col = ((x - g.origin[0]) / g.pitch).round() as isize;
    let row = ((z - g.origin[1]) / g.pitch).round() as isize;
    (col >= 0 && row >= 0 && col < g.width as isize && row < g.height as isize)
        .then(|| row as usize * g.width + col as usize)
}

fn unit(value: u32) -> f32 {
    value as f32 / u32::MAX as f32
}

pub(crate) fn grow_plants(
    g: &mut Grid,
    op: &Pass,
    weights: &[f32],
    mask: Option<&[u8]>,
    tick: usize,
    seed: u32,
) -> (usize, f64) {
    let [x, z] = g.local_point(op.x, op.z);
    let radius = op.radius as f32;
    let species = if op.kind == Kind::GiantMushroom {
        Species::Mushroom
    } else {
        Species::Tree
    };
    let structural = op.kind == Kind::GiantTree
        && (op.height_m.is_some()
            || op.root_axes.is_some()
            || op.resolution_m.is_some()
            || op.twig_length_m.is_some()
            || op.specimen_seed.is_some());
    let layout = if structural || (species == Species::Mushroom && op.specimen_seed.is_some()) {
        op.specimen_seed.unwrap_or_else(|| hash(op.x, op.z, seed))
    } else {
        hash(op.x, op.z, seed ^ op.bearing)
    };
    let mut sites = Vec::new();
    if op.kind == Kind::Forest {
        // A jittered seed lattice in metres keeps stand density stable across raster sizes.
        let spacing = (radius / 13.).max(17.) * if op.form.natural() { op.spread } else { 1. };
        let rings = (radius / spacing).ceil() as i32;
        let front = (tick as f32 + 1.) * (12. + radius * 0.045) * op.strength.sqrt();
        let angle = (op.bearing as f32).to_radians();
        let (sin, cos) = angle.sin_cos();
        for row in -rings..=rings {
            for col in -rings..=rings {
                let key = hash(col, row, layout);
                let center = row == 0 && col == 0;
                // Gaps in seed rain and staggered germination break up even-aged stands.
                let germination = hash(col, row, layout ^ 0xc974_609b);
                if !center && (unit(germination) < 0.15 || tick < (germination >> 12) as usize % 8)
                {
                    continue;
                }
                let dx = (col as f32 + (unit(key) - 0.5) * 0.7) * spacing;
                let dz = (row as f32 + (unit(hash(row, col, !layout)) - 0.5) * 0.7) * spacing;
                let (dx, dz) = if center { (0., 0.) } else { (dx, dz) };
                if dx.hypot(dz) <= front.min(radius) {
                    sites.push((
                        x + cos * dx - sin * dz,
                        z + sin * dx + cos * dz,
                        key,
                        0.45,
                        (row + 64) * 128 + col + 64,
                    ));
                }
            }
        }
    } else {
        // Fruiting starts at the planted centre. Satellites require a viable colony.
        let Some(source) = cell_at(g, x, z) else {
            return (0, 0.);
        };
        let (sx, sz) = g.pos(source);
        if weights[source] * habitat_at(g, source, [x - sx, z - sz]) <= 0.
            || g.ecology
                .at(source, [x - sx, z - sz])
                .is_some_and(|p| p.species != species)
        {
            return (0, 0.);
        }
        sites.push((
            x,
            z,
            layout,
            1.,
            if species == Species::Mushroom { -1 } else { -2 },
        ));
        if species == Species::Mushroom {
            for k in 0..5 {
                let key = hash(k, 0, layout);
                if tick < 3 + k as usize * 2 {
                    continue;
                }
                let angle =
                    (unit(layout) + (k as f32 + unit(key) * 0.45) / 5.) * std::f32::consts::TAU;
                let reach = radius * (0.18 + 0.34 * unit(key));
                sites.push((
                    x + reach * angle.cos(),
                    z + reach * angle.sin(),
                    key,
                    0.5,
                    -3 - k,
                ));
            }
        }
    }
    let [cx, cz] = [x, z];
    let mut planted = 0;
    let mut height_gain = 0.;
    for (x, z, key, scale, site) in sites {
        let id = format!("{},{}/{}/{}", op.x, op.z, layout, site);
        let Some(i) = cell_at(g, x, z) else { continue };
        let (px, pz) = g.pos(i);
        let offset_m = [x - px, z - pz];
        let suitability = op.weight_at(x - cx, z - cz)
            * habitat_at(g, i, offset_m)
            * mask.map_or(1., |m| f32::from(m[i]) / 255.);
        if suitability <= 0. || !g.active[i] {
            continue;
        }
        if op.kind == Kind::Forest {
            let [wx, wz] = g.world_origin(false);
            let world_pt = glam::DVec2::new(
                wx + f64::from(x - g.origin[0]),
                wz + f64::from(z - g.origin[1]),
            );
            let blocked_building = g
                .settlements
                .structures
                .iter()
                .any(|b| b.damage < 0.7 && b.kind != "field" && b.contains(world_pt, 1.5));
            let blocked_road = g.settlements.routes.iter().any(|r| {
                r.damage < 0.7
                    && r.points.windows(2).any(|seg| {
                        let a = glam::DVec2::new(seg[0][0], seg[0][2]);
                        let b = glam::DVec2::new(seg[1][0], seg[1][2]);
                        let ab = b - a;
                        let len2 = ab.length_squared();
                        let t = if len2 > 1e-8 {
                            ((world_pt - a).dot(ab) / len2).clamp(0., 1.)
                        } else {
                            0.
                        };
                        world_pt.distance(a + ab * t) < r.width_m * 0.5 + 1.5
                    })
            });
            if blocked_building || blocked_road {
                continue;
            }
        }
        let mut maximum = match op.kind {
            Kind::GiantTree => 34. + 24. * op.strength.sqrt(),
            Kind::GiantMushroom => 12. + 12. * op.strength.sqrt(),
            _ => 25. + 13. * op.strength.sqrt(),
        } * scale
            * (0.8 + 0.4 * unit(key));
        if species == Species::Mushroom {
            if let Some(height) = op.height_m {
                maximum = height * scale;
            }
        }
        let id = g.ecology.at(i, offset_m).map_or(id, |p| p.id.clone());
        let companion = g
            .ecology
            .plants
            .get(&i)
            .is_some_and(|p| p.offset_m != offset_m);
        let collar = g.local_surface(i, offset_m);
        let biome_type = (species == Species::Tree).then(|| classify_tree_biome(g, i, collar));
        let germinate = || {
            planted += 1;
            Plant {
                species,
                id: id.clone(),
                offset_m,
                cap_profile: Vec::new(),
                crown: None,
                collar_ground_m: Some(collar),
                form: Form::Natural,
                biome_type,
                height: 0.,
                radius: 0.,
                bearing: if structural {
                    (360 - op.bearing) % 360
                } else {
                    key % 360
                },
                variant: (key >> 12) % 2,
                stage: 0,
            }
        };
        let plant = if companion {
            g.ecology
                .companions
                .entry(i)
                .or_default()
                .entry(id.clone())
                .or_insert_with(germinate)
        } else {
            g.ecology.plants.entry(i).or_insert_with(germinate)
        };

        if plant.species != species {
            continue;
        }
        if plant.crown.is_none()
            && matches!(
                op.form,
                Form::Weeping | Form::Windswept | Form::Bell | Form::Shelves
            )
        {
            plant.form = op.form;
            plant.bearing = (360 - op.bearing) % 360;
        }
        let rate = if species == Species::Tree { 0.15 } else { 0.26 };
        let establishment = 0.18 + 0.82 * smooth(0., maximum * 0.22, plant.height);
        let previous = plant.height;
        if op.kind == Kind::GiantTree {
            if let Some(target) = plant
                .crown
                .as_ref()
                .map(|b| b.target)
                .or(op.height_m)
                .or(structural.then_some(maximum))
            {
                let bearing = (plant.bearing as f32).to_radians().sin_cos();
                let previous_crown = plant.crown.take();
                let rebuild = previous_crown.is_none() && previous > 0.;
                let target = if previous_crown.is_some() {
                    target
                } else {
                    target.max(previous)
                };
                let mut crown = previous_crown.unwrap_or_else(|| {
                    crate::tree::Crown::new(target, op.spread, key, op.root_axes)
                });
                if let Some(twig_length) = op.twig_length_m.or(op.resolution_m) {
                    crown.twig_length_m = twig_length;
                    crown.twig_focus = op.twig_focus;
                }
                let site = crate::tree::site::Site {
                    grid: g,
                    cell: i,
                    offset_m,
                    ground: g.local_surface(i, offset_m),
                    bearing,
                    weights,
                };
                let (x, z) = op.axis();
                let (s, c) = bearing;
                let wind = glam::Vec3::new(c * x - s * z, 0., s * x + c * z);
                crown.advance(
                    suitability * (0.65 + 0.88 * op.strength.sqrt()),
                    op.form,
                    wind,
                    &site,
                );
                while rebuild && !crown.mature() && crown.height() < previous {
                    crown.advance(1., op.form, wind, &site);
                }
                let joints = crown.joints();
                let plant = g.ecology.by_id_mut(i, &id);
                plant.form = op.form;
                plant.crown = Some(crown);
                plant.height = joints.iter().map(|j| j[2] + j[5]).fold(0., f32::max);
                plant.radius = joints
                    .iter()
                    .filter(|j| j[6] >= 0.)
                    .map(|j| j[1].hypot(j[3]) + j[4].max(j[5]))
                    .fold(0., f32::max);
                plant.stage = u8::from(plant.height >= target * 0.18)
                    + u8::from(plant.height >= target * 0.58);
                height_gain += f64::from(plant.height - previous);
                continue;
            }
        }
        if plant.crown.is_some() {
            continue;
        }
        plant.height += (maximum - plant.height).max(0.) * rate * suitability * establishment;
        height_gain += f64::from(plant.height - previous);
        let fraction = plant.height / maximum;
        plant.stage = plant
            .stage
            .max(u8::from(fraction >= 0.18) + u8::from(fraction >= 0.58));
        // Saplings first extend the stem, then broaden their crown or fruiting cap.
        let breadth = match plant.form {
            Form::Windswept => 0.92,
            Form::Weeping => 0.68,
            _ if species == Species::Tree => 0.33,
            _ => 0.65,
        } * if op.kind == Kind::Forest {
            1.
        } else {
            op.spread
        };
        let old_radius = plant.radius;
        plant.radius = plant
            .radius
            .max(plant.height * breadth * (0.4 + 0.6 * smooth(0., maximum * 0.55, plant.height)));
        if species == Species::Mushroom && plant.radius > 0. {
            let offset = plant.offset_m;
            let cx = crate::voxel::column::corner(g, i);
            let half = f64::from(g.pitch) / 2.;
            let px = cx[0] + half + f64::from(offset[0]);
            let pz = cx[1] + half + f64::from(offset[1]);
            let ground = crate::voxel::detail::Column::at(g, i, px, pz).layers.top();
            let plant = &g.ecology.plants[&i];
            let plant = if plant.id == id {
                plant
            } else {
                &g.ecology.companions[&i][&id]
            };
            let profile =
                fruit_margin(g, [px, ground, pz], plant, old_radius, key, op.resolution_m);
            let plant = g.ecology.by_id_mut(i, &id);
            plant.cap_profile = profile;
        }
    }
    (planted, height_gain)
}

/// Sample a persistent, expanding fruit margin around its own stalk. Each
/// sector can stop at an overhang and resume growth once the opening clears.
fn fruit_margin(
    g: &Grid,
    at: [f64; 3],
    plant: &Plant,
    old_radius: f32,
    key: u32,
    resolution: Option<f32>,
) -> Vec<f32> {
    let (radius, height) = (plant.radius, plant.height);
    let previous = &plant.cap_profile;
    // Bound the deviation of a polygonal rim from its smooth circle in metres.
    let tolerance = f64::from(resolution.unwrap_or(0.06)).min(0.06);
    let angle_step = (1. - (tolerance / f64::from(radius)).min(1.)).acos();
    let count = ((std::f64::consts::PI / angle_step).ceil() as usize)
        .max(8)
        .next_power_of_two();
    let phase = f64::from(unit(key)) * std::f64::consts::TAU;
    let yaw = f64::from(plant.bearing).to_radians();
    let rim = bell_rim(plant.stage);
    let bell_layers = [rim - 0.20, rim - 0.09, rim, (1. + rim) / 2., 0.94];
    let layers: &[f64] = match plant.form {
        Form::Shelves => &[0.30, 0.51, 0.73, 0.90],
        Form::Bell => &bell_layers,
        _ => &[0.65, 0.76, 0.90],
    };
    (0..count)
        .map(|k| {
            let angle = std::f64::consts::TAU * k as f64 / count as f64;
            let potential =
                0.93 + 0.045 * (3. * angle + phase).sin() + 0.025 * (5. * angle - phase).cos();
            let delta = glam::DVec3::new((angle - yaw).cos(), 0., (angle - yaw).sin())
                * f64::from(radius)
                * potential;
            let mut clear = 1_f64;
            for &level in layers {
                let origin =
                    glam::DVec3::from_array(at) + glam::DVec3::Y * (f64::from(height) * level);
                clear = clear.min(crate::voxel::column::horizontal_reach(
                    g,
                    origin,
                    origin + delta,
                ));
            }
            let reachable = (potential * clear) as f32;
            let grown = previous.first().map_or(reachable, |_| {
                let u = k as f32 * previous.len() as f32 / count as f32;
                let index = u.floor() as usize % previous.len();
                let r = previous[index]
                    + u.fract() * (previous[(index + 1) % previous.len()] - previous[index]);
                (r * old_radius + (radius - old_radius).max(0.) + radius * 0.04) / radius
            });
            reachable.min(grown).max(0.)
        })
        .collect()
}

pub(crate) fn bell_rim(stage: u8) -> f64 {
    0.40 + 0.12 * f64::from(stage)
}

pub(crate) fn canopy_shade(g: &Grid, cx: f32, cz: f32, radius: f32) -> Vec<f32> {
    if g.ecology.plants.is_empty() {
        return Vec::new();
    }
    let mut shade = vec![0_f32; g.bed.len()];
    for (cell, plant) in g.ecology.stems() {
        let (x, z) = g.pos(cell);
        if (x + plant.offset_m[0] - cx).hypot(z + plant.offset_m[1] - cz) > radius + plant.radius {
            continue;
        }
        let reach = (plant.radius / g.pitch + 0.5).ceil() as isize;
        let (sin, cos) = (plant.bearing as f32).to_radians().sin_cos();
        for dz in -reach..=reach {
            for dx in -reach..=reach {
                let Some(i) = g.offset(cell, dx, dz) else {
                    continue;
                };
                let dx = dx as f32 * g.pitch - plant.offset_m[0];
                let dz = dz as f32 * g.pitch - plant.offset_m[1];
                let distance = if plant.form == Form::Windswept {
                    let dx = dx / plant.radius;
                    let dz = dz / plant.radius;
                    ((-sin * dx - cos * dz - 0.42) / 0.58).hypot((cos * dx - sin * dz) / 0.52)
                } else {
                    dx.hypot(dz) / plant.radius
                };
                shade[i] = shade[i].max(0.65 * (1. - smooth(0.4, 1., distance)));
            }
        }
    }
    shade
}

pub(crate) fn grow_herbs(
    g: &mut Grid,
    op: &Pass,
    cells: &[usize],
    weights: &[f32],
    tick: usize,
    seed: u32,
) -> f64 {
    g.ecology.herbs.resize(g.bed.len(), 0.);
    if op.flowering {
        g.ecology.flowers.resize(g.bed.len(), 0.);
    }
    let [cx, cz] = g.local_point(op.x, op.z);
    let radius = op.radius as f32;
    let front = (tick as f32 + 1.) * (8. + 0.09 * radius) * op.strength.sqrt();
    let (ax, az) = op.axis();
    let shade = canopy_shade(g, cx, cz, radius);
    let mut gain = 0.;
    for &i in cells {
        let (x, z) = g.pos(i);
        let (dx, dz) = (x - cx, z - cz);
        if dx.hypot(dz) > front + 0.71 * g.pitch {
            continue;
        }
        let patch_scale = if op.form.natural() { op.spread } else { 1. };
        let mut totals = [0_f64; 2];
        let canopy = 1. - shade.get(i).copied().unwrap_or(0.);
        let half = f64::from(g.pitch) * 0.5;
        let weight = crate::voxel::surface::brush_weight(g, i, op, weights[i], [cx, cz]);
        let refined = crate::voxel::surface::Cell::new(g, i, |rect| {
            let [u, v] = rect.center();
            let offset = [(u - half) as f32, (v - half) as f32];
            let (dx, dz) = (dx + offset[0], dz + offset[1]);
            let size = rect.size();
            let influence = weight(rect);
            let coverage = crate::recipe::rectangle_average(size, 8. * patch_scale, |u, v| {
                f32::from((dx + u).hypot(dz + v) <= front)
            });
            let patch = crate::recipe::rectangle_average(size, 8. * patch_scale, |u, v| {
                let (x, z) = (dx + u, dz + v);
                noise(
                    (x * ax + z * az) / (35. * patch_scale),
                    (z * ax - x * az) / (16. * patch_scale),
                    seed,
                )
            });
            let site = habitat_at(g, i, offset) * canopy;
            let [cover, flowers] = g.ecology.cover_at(i, u, v);
            let capacity = coverage * (0.65 + 0.42 * patch).clamp(0., 1.) * influence;
            let increase = (capacity - cover).max(0.) * 0.16 * op.strength.sqrt() * site;
            let cover = cover + increase;
            let flowers = if op.flowering {
                flowers
                    + ((cover * influence * (0.76 + 0.24 * patch)) - flowers).max(0.) * 0.36 * site
            } else {
                flowers
            };
            let fraction = rect.area() / f64::from(g.pitch).powi(2);
            gain += fraction * f64::from(increase);
            totals[0] += fraction * f64::from(cover);
            totals[1] += fraction * f64::from(flowers);
            [cover, flowers]
        });
        if matches!(refined, crate::voxel::surface::Cell::Detailed(_)) {
            g.ecology.cover.insert(i, refined.into());
        }
        g.ecology.herbs[i] = totals[0] as f32;
        if let Some(v) = g.ecology.flowers.get_mut(i) {
            *v = totals[1] as f32;
        }
    }
    gain
}

fn lava_covered(g: &Grid, i: usize) -> bool {
    if g.lava[i] <= 0.25 {
        return false;
    }
    g.top_deposit_material(i) == Some(7)
        || (g.strata[i].is_empty() && g.lava[i] > g.sediment[i] + 0.35)
}

/// Apply physical mortality and clearance across existing plants and ground cover
/// when terrain floods, burns under lava, gets buried, or is built over.
pub(crate) fn assess(g: &mut Grid) {
    let cells: Vec<usize> = g
        .ecology
        .plants
        .keys()
        .copied()
        .chain(g.ecology.companions.keys().copied())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let half = f64::from(g.pitch) * 0.5;
    for i in cells {
        let lava = lava_covered(g, i);
        let mut dead = Vec::new();
        let mut inspect = |p: &Plant| {
            let ground = g.local_surface(i, p.offset_m);
            let head = crate::water::surface_head(
                g,
                i,
                half + f64::from(p.offset_m[0]),
                half + f64::from(p.offset_m[1]),
                f64::from(ground),
            );
            let water = (head - f64::from(ground)).max(0.);
            let drowned = g.is_below_sea(f64::from(ground)) || water >= 1.5;
            let buried = p
                .collar_ground_m
                .is_some_and(|c| ground - c > 1.5 + 0.15 * p.height);
            if drowned || lava || buried {
                dead.push(p.id.clone());
            }
        };
        if let Some(p) = g.ecology.plants.get(&i) {
            inspect(p);
        }
        if let Some(cs) = g.ecology.companions.get(&i) {
            for p in cs.values() {
                inspect(p);
            }
        }
        if !dead.is_empty() {
            g.ecology.uproot(i, |p| dead.iter().any(|id| id == &p.id));
        }
    }
    if !g.ecology.herbs.is_empty() {
        let [wx, wz] = g.world_origin(false);
        for i in 0..g.bed.len() {
            if g.ecology.herbs[i] <= 0. {
                continue;
            }
            let top = g.top(i);
            let water = (crate::water::surface_head(g, i, half, half, f64::from(top))
                - f64::from(top))
            .max(0.);
            let submerged = g.is_below_sea(f64::from(top)) || water > 0.25;
            let lava = lava_covered(g, i);
            let mut built = false;
            if !(g.settlements.structures.is_empty() || submerged || lava) {
                let (px, pz) = g.pos(i);
                let world_pt = glam::DVec2::new(
                    wx + f64::from(px - g.origin[0]),
                    wz + f64::from(pz - g.origin[1]),
                );
                built = g
                    .settlements
                    .structures
                    .iter()
                    .any(|b| b.damage < 0.7 && b.kind != "field" && b.contains(world_pt, 0.25));
            }
            if submerged || lava || built {
                g.ecology.clear_cover(i);
            }
        }
    }
}
