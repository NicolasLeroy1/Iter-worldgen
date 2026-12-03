//! Transport across faces of the exposed rock and deposit layers. The donor
//! pays once in cubic metres. The receiver uses its own area to recover depth.
mod deposition;
mod dune;
mod grading;
mod roads;
mod tissue;
mod terraces;
use crate::{
    grid::Grid,
    recipe::{Kind, Pass},
    voxel::{
        column,
        detail::{push_stratum, strip_strata, Column, Layers, Patch, Strata},
        surface::{self, Cell, Rect},
    },
};
use glam::DVec2;
use std::sync::Arc;

struct Site {
    cell: usize,
    rect: Rect,
    pos: DVec2,
    layers: Layers,
    initial: Layers,
    strata: Strata,
    hardness: f64,
    weather: f64,
    weight: f64,
    rain: f64,
    armor: f64,
    rock_removed: f64,
}

impl Site {
    pub(super) fn deposit(&mut self, mat: u8, thickness: f64) {
        if thickness <= 0. {
            return;
        }
        push_stratum(&mut self.strata, mat, thickness);
        match mat {
            11 => {
                self.layers.sediment += thickness;
                self.layers.ash += thickness;
            }
            2 => {
                self.layers.sediment += thickness;
                self.layers.sand += thickness;
            }
            5 => self.layers.sediment += thickness,
            7 => self.layers.lava += thickness,
            _ => {}
        }
    }
}
struct Edge {
    a: usize,
    b: usize,
    width: f64,
    distance: f64,
    normal: DVec2,
}

#[derive(Default)]
pub(crate) struct Budget {
    pub moved: f64,
    pub travel: f64,
    pub projection: f64,
    pub added: f64,
    pub heave: f64,
}

pub(super) fn grade_settlement(
    g: &mut Grid,
    op: &Pass,
    weights: &[f32],
) -> Result<(Budget, Option<f32>), String> {
    let kind = match op.kind {
        Kind::Building => "building",
        Kind::Farm => "farm",
        Kind::Town => "town",
        Kind::Port => "port",
        Kind::Road => "road",
        _ => unreachable!(),
    };
    let owner = format!("{kind}/{}/{}", op.x, op.z);
    let (mut budget, lot_pitch) = if op.kind == Kind::Road {
        (Budget::default(), None)
    } else {
        terraces::grade_lots(g, op, weights, &owner)?
    };
    let (roads, road_pitch) = roads::grade_roads(g, op, weights, &owner)?;
    budget.moved += roads.moved;
    budget.travel += roads.travel;
    budget.projection += roads.projection;
    let pitch = lot_pitch.into_iter().chain(road_pitch).min_by(f32::total_cmp);
    Ok((budget, pitch))
}

struct Terrain {
    cells: Vec<Option<Cell<usize>>>,
    active_cells: Vec<usize>,
    sites: Vec<Site>,
    faces: Vec<Edge>,
}

fn order_bits(v: f64) -> u64 {
    let bits = v.to_bits();
    if (bits >> 63) != 0 {
        !bits
    } else {
        bits ^ (1u64 << 63)
    }
}

fn from_order_bits(bits: u64) -> f64 {
    let raw = if (bits >> 63) != 0 {
        bits ^ (1u64 << 63)
    } else {
        !bits
    };
    f64::from_bits(raw)
}

impl Terrain {
    fn read_cell(
        g: &Grid,
        op: &Pass,
        weights: &[f32],
        centre: [f32; 2],
        i: usize,
        sites: &mut Vec<Site>,
    ) -> Cell<usize> {
        let pitch = f64::from(g.pitch);
        let [cx, cz] = column::corner(g, i);
        let (px, pz) = g.pos(i);
        let weight = surface::brush_weight(g, i, op, weights[i], centre);
        let [wx, wz] = g.world_origin(false);
        let cell_world = DVec2::new(
            wx + f64::from(px - g.origin[0]),
            wz + f64::from(pz - g.origin[1]),
        );
        let mut cell_building = false;
        let mut cell_road = false;
        if !g.settlements.structures.is_empty() || !g.settlements.routes.is_empty() {
            let reach = pitch * 0.75;
            cell_building = g.settlements.structures.iter().any(|b| {
                b.damage < 0.7
                    && !matches!(b.kind, "field" | "pier" | "fishing_boat" | "cargo_boat")
                    && b.contains(cell_world, reach)
            });
            cell_road = g.settlements.routes.iter().any(|r| {
                r.damage < 0.7
                    && r.stage >= 1
                    && r.points.windows(2).any(|seg| {
                        let a = DVec2::new(seg[0][0], seg[0][2]);
                        let b = DVec2::new(seg[1][0], seg[1][2]);
                        let ab = b - a;
                        let len2 = ab.length_squared();
                        let t = if len2 > 1e-8 {
                            ((cell_world - a).dot(ab) / len2).clamp(0., 1.)
                        } else {
                            0.
                        };
                        cell_world.distance(a + ab * t) < r.width_m * 0.5 + reach
                    })
            });
        }
        Cell::new(g, i, |rect| {
            let [x, z] = rect.center();
            let c = Column::at(g, i, cx + x, cz + z);
            let m = c.material(g, i, c.layers.bed.next_down());
            let (mut hardness, weather) = g
                .substrate
                .as_ref()
                .filter(|_| m > 0 && m != g.rock[i] + 1)
                .map_or((g.cohesion[i], g.weathering[i]), |s| {
                    (s.cohesion(m), s.weathering(m))
                });
            if let Some(&(top_mat, _)) = c.strata.last() {
                if let Some(&h) = crate::recipe::HARDNESS.get(usize::from(top_mat.saturating_sub(1)))
                {
                    hardness = 0.8 * hardness + 0.2 * h;
                }
            }
            let herb = f64::from(g.ecology.cover_at(i, x, z)[0]);
            let tissue = (c.layers.roots + c.layers.mycelium).min(1.0);
            let mut eff_hardness = (f64::from(hardness) + 0.30 * herb + 0.40 * tissue).clamp(0., 1.);
            let site_world = DVec2::new(
                f64::from(px) + x - pitch * 0.5 + (wx - f64::from(g.origin[0])),
                f64::from(pz) + z - pitch * 0.5 + (wz - f64::from(g.origin[1])),
            );
            let mut armor = 1.0;
            if cell_building
                && g.settlements.structures.iter().any(|b| {
                    b.damage < 0.7
                        && !matches!(b.kind, "field" | "pier" | "fishing_boat" | "cargo_boat")
                        && b.contains(site_world, 0.)
                })
            {
                armor = 0.08;
                eff_hardness = eff_hardness.max(0.95);
            } else if cell_road
                && g.settlements.routes.iter().any(|r| {
                    r.damage < 0.7
                        && r.stage >= 1
                        && r.points.windows(2).any(|seg| {
                            let a = DVec2::new(seg[0][0], seg[0][2]);
                            let b = DVec2::new(seg[1][0], seg[1][2]);
                            let ab = b - a;
                            let len2 = ab.length_squared();
                            let t = if len2 > 1e-8 {
                                ((site_world - a).dot(ab) / len2).clamp(0., 1.)
                            } else {
                                0.
                            };
                            site_world.distance(a + ab * t) < r.width_m * 0.5
                        })
                })
            {
                armor = 0.35;
                eff_hardness = (eff_hardness + 0.35).min(0.98);
            }
            let id = sites.len();
            sites.push(Site {
                cell: i,
                rect,
                pos: DVec2::new(
                    f64::from(px) + x - pitch * 0.5,
                    f64::from(pz) + z - pitch * 0.5,
                ),
                initial: c.layers,
                layers: c.layers,
                strata: c.strata,
                weight: f64::from(weight(rect)),
                hardness: eff_hardness,
                weather: f64::from(weather),
                rain: f64::from(g.rain[i]),
                armor,
                rock_removed: 0.,
            });
            id
        })
    }

    fn new(g: &Grid, op: &Pass, weights: &[f32]) -> Self {
        let mut sites = Vec::new();
        let centre = g.local_point(op.x, op.z);
        let n = g.bed.len();
        let mut cells = vec![None; n];
        let active_cells: Vec<usize> = if op.radius == 0 {
            (0..n).collect()
        } else {
            let pad = match op.kind {
                Kind::Dune => op.radius as f32 + 80. + 2. * g.pitch,
                Kind::Vent | Kind::Beach => op.radius as f32 + 4. * g.pitch,
                _ => op.radius as f32 + 4. * g.pitch,
            };
            let col0 = ((centre[0] - pad - g.origin[0]) / g.pitch).floor().max(0.) as usize;
            let col1 = (((centre[0] + pad - g.origin[0]) / g.pitch).ceil() as usize + 1).min(g.width);
            let row0 = ((centre[1] - pad - g.origin[1]) / g.pitch).floor().max(0.) as usize;
            let row1 = (((centre[1] + pad - g.origin[1]) / g.pitch).ceil() as usize + 1).min(g.height);
            let mut list = Vec::with_capacity((row1.saturating_sub(row0)) * (col1.saturating_sub(col0)));
            for r in row0..row1 {
                for c in col0..col1 {
                    list.push(r * g.width + c);
                }
            }
            list
        };
        for &i in &active_cells {
            cells[i] = Some(Self::read_cell(g, op, weights, centre, i, &mut sites));
        }
        let mut faces = Vec::new();
        surface::faces_subset(
            g,
            &cells,
            &active_cells,
            |i| g.active[i],
            |&a, &b, axis, width| {
                let normal = if axis == 0 { DVec2::X } else { DVec2::Y };
                let length = |r: Rect| {
                    if axis == 0 {
                        r.x[1] - r.x[0]
                    } else {
                        r.z[1] - r.z[0]
                    }
                };
                let distance = (length(sites[a].rect) + length(sites[b].rect)) * 0.5;
                faces.push(Edge {
                    a,
                    b,
                    width,
                    distance,
                    normal,
                });
            },
        );
        Self {
            cells,
            active_cells,
            sites,
            faces,
        }
    }

    fn harvest(g: &Grid, s: &mut Site, volume: f64, weather: f64) -> [f64; 3] {
        if volume <= 0. {
            return [0.; 3];
        }
        let a = s.rect.area();
        let demand = volume / a;
        let l = &mut s.layers;
        let (loose, ash, sand, lava) = if !s.strata.is_empty() {
            let [sed, ash, sand, lava] = strip_strata(&mut s.strata, demand, Some(weather));
            l.sediment = (l.sediment - sed).max(0.);
            l.ash = (l.ash - ash).max(0.);
            l.sand = (l.sand - sand).max(0.);
            l.lava = (l.lava - lava).max(0.);
            (sed, ash, sand, lava)
        } else {
            let loose = l.sediment.min(demand);
            let fraction = if l.sediment > 0. {
                loose / l.sediment
            } else {
                0.
            };
            let ash = l.ash * fraction;
            let sand = l.sand * fraction;
            l.sediment -= loose;
            l.ash -= ash;
            l.sand -= sand;
            let crust = (demand - loose).min(weather);
            let lava = crust.min(l.lava);
            l.lava -= lava;
            (loose, ash, sand, lava)
        };
        let mut left = (demand - loose - lava).min((weather - lava).max(0.));
        let mut rock = 0.;
        if left > 0. {
            let [x, z] = s.rect.center();
            for [lo, hi] in column::spans(g, s.cell, x, z).into_iter().rev() {
                let hi = hi.min(l.bed);
                let lo = lo.max(f64::from(g.floor));
                if hi <= lo {
                    continue;
                }
                let take = left.min(hi - lo);
                l.bed = hi - take;
                rock += take;
                left -= take;
                if l.bed > lo || lo <= f64::from(g.floor) {
                    break;
                }
            }
        }
        l.detach_tissue(rock);
        s.rock_removed += rock;
        [(loose + lava + rock) * a, ash * a, sand * a]
    }

    fn commit(mut self, g: &mut Grid, budget: &mut Budget) {
        let cells = self
            .active_cells
            .into_iter()
            .filter_map(|i| self.cells[i].take().map(|c| (i, c)));
        Self::commit_cells(cells, &self.sites, g, budget);
    }

    fn commit_cells(
        cells: impl IntoIterator<Item = (usize, Cell<usize>)>,
        sites: &[Site],
        g: &mut Grid,
        budget: &mut Budget,
    ) {
        let half = f64::from(g.pitch) * 0.5;
        let area = (2. * half).powi(2);
        for (i, c) in cells {
            if !c
                .values()
                .iter()
                .any(|&v| sites[v].initial != sites[v].layers)
            {
                continue;
            }
            let s = &sites[*c.get(half, half)];
            let before = g.top(i) - g.void_thickness(i);
            let old_caves = g.caves[i].clone();
            let translation = s.layers.shift - s.initial.shift;
            let applied = g.translate_rock(i, translation as f32);
            g.detach_bed(i, s.rock_removed as f32);
            g.roots[i] = s.layers.roots as f32;
            g.mycelium[i] = s.layers.mycelium as f32;
            g.bed[i] = s.layers.bed as f32;
            g.sediment[i] = s.layers.sediment as f32;
            g.lava[i] = s.layers.lava as f32;
            g.ash[i] = s.layers.ash as f32;
            g.strata[i] = s
                .strata
                .iter()
                .filter_map(|&(m, t)| (t > 1e-6).then_some((m, t as f32)))
                .collect();
            if s.layers.sand > 0. && g.ecology.sand.is_empty() {
                g.ecology.sand.resize(g.bed.len(), 0.);
            }
            if let Some(sand) = g.ecology.sand.get_mut(i) {
                *sand = s.layers.sand as f32;
            }
            let actual = c
                .values()
                .iter()
                .map(|&j| {
                    let s = &sites[j];
                    s.rect.area()
                        * (s.layers.sediment - s.initial.sediment + s.layers.lava
                            - s.initial.lava
                            - s.rock_removed
                            + s.layers.shift
                            - s.initial.shift)
                })
                .sum::<f64>()
                / area;
            budget.projection += f64::from(g.top(i) - g.void_thickness(i) - before) - actual;
            if matches!(c, Cell::Detailed(_)) {
                let axes = column::axes(g, i);
                let parent = Layers::parent(g, i);
                let mut old_voids = g
                    .detail
                    .get(&i)
                    .map_or_else(Vec::new, |p| p.old_voids.clone());
                old_voids.extend(
                    old_caves
                        .iter()
                        .skip(g.caves[i].len())
                        .map(|v| v.map(|y| f64::from(y - g.displacement[i]))),
                );
                let strata = c.values().iter().any(|&j| !sites[j].strata.is_empty()).then(|| {
                    c.map(|&j| sites[j].strata.clone())
                });
                g.detail.insert(
                    i,
                    Arc::new(Patch {
                        axes,
                        offsets: c.map(|&j| {
                            let mut l = sites[j].layers;
                            l.shift -= f64::from(applied);
                            l.difference(parent)
                        }),
                        old_voids,
                        strata,
                    }),
                );
            }
        }
    }

    fn transport(&mut self, g: &Grid, op: &Pass, tick: usize, dt: f64, budget: &mut Budget) {
        let source = g.local_point(op.x, op.z).map(f64::from);
        let dir = op.axis();
        let axis = DVec2::new(f64::from(dir.0), f64::from(dir.1));
        let n = self.sites.len();
        let mut out = vec![0.; n];
        let mut flux = vec![0.; self.faces.len()];
        let runoff = op.kind == Kind::Runoff;
        let mut slope_sum = vec![0.; n];
        let mut contributing = Vec::new();
        if runoff {
            contributing = self
                .sites
                .iter()
                .map(|s| {
                    let surface_water = f64::from(g.water[s.cell]).min(2.0);
                    (s.rain + 0.25 * surface_water) * s.weight * s.rect.area()
                })
                .collect();
            // Priority-Flood fills local pits so runoff spills toward outlets instead of
            // terminating dead in depressions.
            let mut neighbors = vec![Vec::new(); n];
            let mut boundary_face_count = vec![0u8; n];
            for e in &self.faces {
                neighbors[e.a].push((e.b, e.width, e.distance));
                neighbors[e.b].push((e.a, e.width, e.distance));
                boundary_face_count[e.a] = boundary_face_count[e.a].saturating_add(1);
                boundary_face_count[e.b] = boundary_face_count[e.b].saturating_add(1);
            }
            let mut filled = vec![f64::INFINITY; n];
            let mut pq = std::collections::BinaryHeap::new();
            for (i, s) in self.sites.iter().enumerate() {
                let top = s.layers.top();
                if boundary_face_count[i] < 4 || g.is_below_sea(top) || !g.active[s.cell] {
                    filled[i] = top;
                    pq.push(std::cmp::Reverse((order_bits(top), i)));
                }
            }
            while let Some(std::cmp::Reverse((bits, i))) = pq.pop() {
                let h = from_order_bits(bits);
                if h > filled[i] {
                    continue;
                }
                for &(k, _, _) in &neighbors[i] {
                    if filled[k].is_infinite() {
                        let next_h = self.sites[k].layers.top().max(h + 1e-4);
                        filled[k] = next_h;
                        pq.push(std::cmp::Reverse((order_bits(next_h), k)));
                    }
                }
            }
            // The filled surface graph is acyclic. Accumulate all upstream area
            // before evaluating erosion at a confluence.
            let mut downhill = vec![Vec::new(); n];
            for e in &self.faces {
                let ha = if filled[e.a].is_finite() { filled[e.a] } else { self.sites[e.a].layers.top() };
                let hb = if filled[e.b].is_finite() { filled[e.b] } else { self.sites[e.b].layers.top() };
                let h = ha - hb;
                let (a, b) = if h > 0. { (e.a, e.b) } else { (e.b, e.a) };
                if h == 0. || self.sites[a].weight == 0. {
                    continue;
                }
                let w = h.abs() * e.width / e.distance;
                downhill[a].push((b, w));
                slope_sum[a] += w;
            }
            let mut order: Vec<_> = (0..n).collect();
            order.sort_unstable_by(|&a, &b| {
                let ha = if filled[a].is_finite() { filled[a] } else { self.sites[a].layers.top() };
                let hb = if filled[b].is_finite() { filled[b] } else { self.sites[b].layers.top() };
                hb.total_cmp(&ha).then_with(|| a.cmp(&b))
            });
            for i in order {
                for &(k, w) in &downhill[i] {
                    contributing[k] += contributing[i] * (w / slope_sum[i]);
                }
            }
        }
        let strength = f64::from(op.strength);
        let radius = f64::from(op.radius);
        for (f, e) in self.faces.iter().enumerate() {
            for (i, k, sign) in [(e.a, e.b, 1.), (e.b, e.a, -1.)] {
                let s = &self.sites[i];
                if s.weight == 0. {
                    continue;
                }
                let dest = &self.sites[k];
                let force = strength * s.weight;
                let drop = s.layers.top() - dest.layers.top();
                let grade = drop / e.distance;
                let pair_area = 1. / (1. / s.rect.area() + 1. / dest.rect.area());
                let pos = s.pos - DVec2::from_array(source);
                let dist = pos.length();
                let normal = e.normal * sign;
                let q = match op.kind {
                    Kind::Talus => {
                        let bed = 0.14 + 0.65 * s.hardness;
                        let friction = bed
                            + (0.22 - bed)
                                * f64::from(crate::recipe::smooth(
                                    0.04,
                                    0.8,
                                    s.layers.sediment as f32,
                                ));
                        let excess = (drop - friction * e.distance).max(0.);
                        let k = 64. * (0.21 * strength).min(0.45) * s.weight * s.armor * e.width / e.distance;
                        excess * pair_area * (-(-dt * k / pair_area).exp_m1())
                    }
                    Kind::Runoff if grade > 0. && slope_sum[i] > 0. => {
                        let share = grade * e.width / slope_sum[i];
                        let depth = 1.4 * force * s.armor * contributing[i].sqrt() * grade
                            / (e.distance * (0.4 + s.hardness));
                        (dt * depth * s.rect.area()).min(drop * pair_area) * share
                    }
                    Kind::Runoff => 0.,
                    Kind::Ward | Kind::Wind | Kind::Resonance => {
                        let radial = pos.try_normalize().unwrap_or(axis);
                        let (heading, drive) = match op.kind {
                            Kind::Ward => {
                                if dest.weight <= 0.
                                    || (dest.pos - DVec2::from_array(source)).length()
                                        < 0.54 * radius
                                {
                                    continue;
                                }
                                (
                                    -radial,
                                    force
                                        * f64::from(crate::recipe::smooth(
                                            0.1,
                                            0.82,
                                            axis.dot(radial) as f32,
                                        ))
                                        * f64::from(crate::recipe::smooth(
                                            0.,
                                            0.16 * op.radius as f32,
                                            (dist - 0.54 * radius) as f32,
                                        )),
                                )
                            }
                            Kind::Resonance => (
                                radial,
                                force
                                    * (1.
                                        - f64::from(crate::recipe::smooth(
                                            0.,
                                            0.14 * op.radius as f32,
                                            (dist - radius * (tick as f64 + 0.5) / op.cycles as f64)
                                                .abs()
                                                as f32,
                                        ))),
                            ),
                            _ => (axis, force),
                        };
                        dt * 8.
                            * drive
                            * s.armor
                            * dest.armor
                            * e.width
                            * heading.dot(normal).max(0.)
                            * (1. + grade).clamp(0.1, 2.)
                    }
                    _ => unreachable!(),
                };
                flux[f] += sign * q;
            }
            let from = if flux[f] > 0. { e.a } else { e.b };
            out[from] += flux[f].abs();
        }
        let loads: Vec<_> = self
            .sites
            .iter_mut()
            .zip(&out)
            .map(|(s, &v)| {
                let erosion =
                    strength * s.weight * (1.12 - s.hardness) * (0.12 + 0.78 * s.rain) * s.weather;
                Self::harvest(g, s, v, dt * erosion)
            })
            .collect();
        for (e, q) in self.faces.iter().zip(flux) {
            if q == 0. {
                continue;
            }
            let (from, to) = if q > 0. { (e.a, e.b) } else { (e.b, e.a) };
            let l = loads[from].map(|v| v * (q.abs() / out[from]));
            let area = self.sites[to].rect.area();
            let dest = &mut self.sites[to];
            let gravel = (l[0] - l[1] - l[2]).max(0.) / area;
            dest.deposit(5, gravel);
            dest.deposit(2, l[2] / area);
            dest.deposit(11, l[1] / area);
            budget.moved += l[0];
            budget.travel += l[0] * e.distance;
        }
    }
}

pub(crate) fn advance(g: &mut Grid, op: &Pass, weights: &[f32], tick: usize, seed: u32) -> Budget {
    let mut terrain = Terrain::new(g, op, weights);
    let mut budget = Budget::default();
    match op.kind {
        Kind::Roots | Kind::Mycelium | Kind::GiantMushroom | Kind::GiantTree => {
            terrain.tissue(g, op, tick, seed, &mut budget)
        }
        Kind::Beach => terrain.beach(g, op, &mut budget),
        Kind::Dune => terrain.dune(g, op, seed, &mut budget),
        Kind::Vent => terrain.vent(g, op, tick, seed, &mut budget),
        _ => {
            // Integrate an authored cycle across an 8 m characteristic transport length.
            // A thin rock contact can cut a face without forcing the entire chart
            // onto its geological sampling step.
            let divisions = g
                .refinement
                .iter()
                .filter(|(i, _)| weights[**i] > 0.)
                .map(|(_, n)| *n)
                .max()
                .unwrap_or(1);
            let steps = (8. * divisions as f64 / f64::from(g.pitch)).ceil().max(1.) as usize;
            for _ in 0..steps {
                terrain.transport(g, op, tick, 1. / steps as f64, &mut budget);
            }
        }
    }
    terrain.commit(g, &mut budget);
    budget
}
