mod karst;
pub(crate) mod surface;
use crate::{
    grid::Grid,
    recipe::{Kind, Pass},
};
use serde_json::{json, Value};
const D: [(isize, isize); 8] = [
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
];
fn edges(g: &Grid, i: usize) -> impl Iterator<Item = (usize, f32, f32, f32)> + '_ {
    D.into_iter().filter_map(move |(x, z)| {
        let k = g.offset(i, x, z)?;
        if !g.active[k] {
            return None;
        }
        let len = (x as f32).hypot(z as f32);
        Some((k, x as f32 / len, z as f32 / len, len * g.pitch))
    })
}
pub(crate) struct Drainage {
    pub(crate) to: Vec<usize>,
    grade: Vec<f32>,
    pub(crate) flow: Vec<f32>,
}
pub(crate) fn drain(g: &Grid, top: &[f32], weights: &[f32]) -> Drainage {
    let n = top.len();
    let mut to = vec![usize::MAX; n];
    let mut grade = vec![0.; n];
    let mut incoming = vec![0u8; n];
    let mut flow: Vec<_> = weights
        .iter()
        .zip(&g.rain)
        .map(|(w, r)| w * r * g.pitch.powi(2))
        .collect();
    for i in 0..n {
        if weights[i] <= 0. {
            continue;
        }
        for (k, _, _, d) in edges(g, i) {
            let s = (top[i] - top[k]) / d;
            if s > grade[i] {
                grade[i] = s;
                to[i] = k;
            }
        }
        if to[i] != usize::MAX {
            incoming[to[i]] += 1
        }
    }
    let mut queue: Vec<_> = (0..n)
        .filter(|&i| incoming[i] == 0 && weights[i] > 0.)
        .collect();
    let mut head = 0;
    while head < queue.len() {
        let i = queue[head];
        head += 1;
        let k = to[i];
        if k != usize::MAX {
            flow[k] += flow[i];
            incoming[k] -= 1;
            if incoming[k] == 0 {
                queue.push(k)
            }
        }
    }
    Drainage { to, grade, flow }
}
/// The mountain model exports detached material at the edge of its drainage budget.
pub fn mountain(g: &mut Grid, steps: u32) -> f64 {
    let weights = vec![1.; g.bed.len()];
    mountain_with_weights(g, steps, &weights, false)
}

pub(crate) fn mountain_with_masks(g: &mut Grid, steps: u32, influence: Option<&[u8]>) -> f64 {
    let weights: Vec<_> = g
        .active
        .iter()
        .enumerate()
        .map(|(i, active)| {
            if *active {
                influence.map_or(1., |mask| f32::from(mask[i]) / 255.)
            } else {
                0.
            }
        })
        .collect();
    mountain_with_weights(g, steps, &weights, true)
}

fn mountain_with_weights(
    g: &mut Grid,
    steps: u32,
    weights: &[f32],
    respect_protection: bool,
) -> f64 {
    let n = g.bed.len();
    let mut removed = 0.;
    for _ in 0..steps {
        let top = g.heights();
        let d = drain(g, &top, weights);
        for i in 0..n {
            let k = d.to[i];
            if k != usize::MAX {
                let amount = ((top[i] - top[k]) * 0.35)
                    .min(0.5 * d.flow[i].sqrt() * d.grade[i] / (0.65 + 0.65 * g.cohesion[i]))
                    * weights[i];
                let (loose, _) = g.strip_sediment(i, amount);
                g.bed[i] -= amount - loose;
                removed += amount as f64;
            }
        }
        let top = g.heights();
        for i in 0..n {
            for (x, z) in [(1, 0), (0, 1)] {
                if let Some(k) = g.offset(i, x, z) {
                    if respect_protection && !(g.active[i] && g.active[k]) {
                        continue;
                    }
                    let h = top[i] - top[k];
                    let source_weight = if h >= 0. { weights[i] } else { weights[k] };
                    let a = h.signum() * (h.abs() - 0.7 * g.pitch).max(0.) * 0.12 * source_weight;
                    g.bed[i] -= a;
                    g.bed[k] += a;
                }
            }
        }
    }
    removed * f64::from(g.pitch).powi(2)
}
pub fn replay(
    g: &mut Grid,
    passes: &[Pass],
    seed: u32,
    limit: usize,
    backend: &str,
) -> Result<Vec<Value>, String> {
    let mut remaining = limit;
    let mut budgets = Vec::new();
    for op in passes {
        let ticks = remaining.min(op.cycles);
        if ticks == 0 {
            break;
        }
        remaining -= ticks;
        if op.muted {
            g.change.fill(0.);
            for _ in 0..ticks {
                crate::water::after_edit(g, false);
                crate::ecology::assess(g);
                crate::settlement::assess(g);
            }
            budgets.push(muted_budget(op, ticks));
            continue;
        }
        let mut pass = PassState::new(g, op, None, false);
        pass.advance(g, op, seed, ticks, backend)?;
        budgets.push(pass.record(g, op));
    }
    Ok(budgets)
}

/// A bypass occupies its authored ticks without adding material or allocating a solver.
pub(crate) fn muted_budget(op: &Pass, elapsed: usize) -> Value {
    json!({"kind":op.kind,"muted":true,"cycles":elapsed,"executed_cycles":0,
        "cells":0,"added_m3":0.0,"moved_m3":0.0,"balance_m3":0.0})
}

/// Retains the phase and full-pass accounting when a pass is evaluated in segments.
#[derive(Clone)]
pub(crate) struct PassState {
    pub(crate) tick: usize,
    pub(crate) external_solid: f64,
    external_surface: Vec<f32>,
    pub(crate) phase_start: usize,
    start: Vec<f32>,
    initial_void: f64,
    root_void_change: f64,
    weights: Vec<f32>,
    planting_mask: Option<Vec<u8>>,
    cells: Vec<usize>,
    flood_source: Vec<f32>,
    project_mode: bool,
    water_before: f64,
    feed_per_cycle: f64,
    added: f64,
    moved: f64,
    travel: f64,
    up: f64,
    down: f64,
    planted: usize,
    stem_height_gain: f64,
    herb_gain: f64,
    local_pitch: Option<f32>,
    pub(crate) shifted_columns: usize,
    pub(crate) settlement_progress: crate::settlement::Progress,
    dissolved: f64,
    mineral_cells: usize,
    pub(crate) transform_key: Option<String>,
}

fn compute_footprint(
    g: &Grid,
    op: &Pass,
    influence: Option<&[u8]>,
    project_mode: bool,
) -> (Vec<f32>, Vec<usize>, Vec<f32>, f64) {
    let flood_over_protection = project_mode && op.kind == Kind::Flood;
    let radius = op.radius as f32;
    let [cx, cz] = g.local_point(op.x, op.z);
    let weights: Vec<_> = (0..g.bed.len())
        .map(|i| {
            if !(if flood_over_protection {
                g.inside_rim(i)
            } else {
                g.active[i]
            }) {
                return 0.;
            }
            let (x, z) = g.pos(i);
            let (dx, dz) = (x - cx, z - cz);
            if radius > 0. && dx.hypot(dz) > radius + g.pitch {
                return 0.;
            }
            op.footprint([dx, dz], [g.pitch; 2])
                * influence.map_or(1., |mask| f32::from(mask[i]) / 255.)
        })
        .collect();
    let cells = (0..g.bed.len()).filter(|&i| weights[i] > 0.).collect();
    let flood_source = if op.kind == Kind::Flood {
        (0..g.bed.len())
            .map(|i| {
                let (x, z) = g.pos(i);
                let d = (x - cx).hypot(z - cz);
                weights[i] * op.strength * (-5. * (d / radius).powi(2)).exp()
            })
            .collect()
    } else {
        Vec::new()
    };
    let feed_per_cycle = flood_source.iter().map(|&v| v as f64).sum();
    (weights, cells, flood_source, feed_per_cycle)
}

impl PassState {
    pub(crate) fn new(g: &Grid, op: &Pass, influence: Option<&[u8]>, project_mode: bool) -> Self {
        let start = g.heights();
        let initial_void = (0..start.len())
            .map(|i| f64::from(g.void_thickness(i)))
            .sum();
        let (weights, cells, flood_source, feed_per_cycle) =
            compute_footprint(g, op, influence, project_mode);
        Self {
            tick: 0,
            external_solid: 0.,
            external_surface: Vec::new(),
            phase_start: 0,
            start,
            initial_void,
            root_void_change: 0.,
            weights,
            planting_mask: influence
                .filter(|_| {
                    matches!(
                        op.kind,
                        Kind::GiantTree | Kind::GiantMushroom | Kind::Forest
                            | Kind::Building | Kind::Town | Kind::Port | Kind::Farm | Kind::Road
                    )
                })
                .map(<[u8]>::to_vec),
            cells,
            flood_source,
            project_mode,
            water_before: crate::water::volume(g),
            feed_per_cycle,
            added: 0.,
            moved: 0.,
            travel: 0.,
            up: 0.,
            down: 0.,
            planted: 0,
            stem_height_gain: 0.,
            herb_gain: 0.,
            local_pitch: None,
            shifted_columns: 0,
            settlement_progress: Default::default(),
            dissolved: 0.,
            mineral_cells: 0,
            transform_key: None,
        }
    }

    pub(crate) fn update_influence(&mut self, g: &Grid, op: &Pass, influence: Option<&[u8]>) {
        let (weights, cells, flood_source, feed_per_cycle) =
            compute_footprint(g, op, influence, self.project_mode);
        self.weights = weights;
        self.cells = cells;
        self.flood_source = flood_source;
        self.feed_per_cycle = feed_per_cycle;
        self.planting_mask = influence
            .filter(|_| {
                matches!(
                    op.kind,
                    Kind::GiantTree
                        | Kind::GiantMushroom
                        | Kind::Forest
                        | Kind::Building
                        | Kind::Town
                        | Kind::Port
                        | Kind::Farm
                        | Kind::Road
                )
            })
            .map(<[u8]>::to_vec);
    }

    pub(crate) fn advance(
        &mut self,
        g: &mut Grid,
        op: &Pass,
        seed: u32,
        ticks: usize,
        backend: &str,
    ) -> Result<(), String> {
        let grades_land = matches!(op.kind, Kind::Building | Kind::Town | Kind::Farm | Kind::Port | Kind::Road)
            && op.form != crate::recipe::Form::Refuge;
        if ticks > 0 && self.local_pitch.is_none() && !grades_land {
            if let Some(target) = op.resolution_m {
                self.local_pitch = Some(crate::voxel::column::refine(g, &self.cells, target)?);
            }
        }
        if ticks > 1
            && (grades_land
                || op.kind != Kind::Flood && g.pools.active
                || !g.settlements.centres.is_empty())
        {
            for _ in 0..ticks {
                self.advance(g, op, seed, 1, backend)?;
            }
            return Ok(());
        }
        let phase = self.phase_start + self.tick;
        debug_assert!(phase + ticks <= op.cycles);
        if op.kind == Kind::Flood {
            if self.project_mode {
                crate::water::flood_project(g, &self.flood_source, ticks);
            } else {
                crate::water::flood(g, &self.flood_source, ticks, backend)?;
            }
        } else {
            let weights = &self.weights;
            for tick in phase..phase + ticks {
                match op.kind {
                    Kind::Talus
                    | Kind::Runoff
                    | Kind::Wind
                    | Kind::Ward
                    | Kind::Resonance
                    | Kind::Vent
                    | Kind::Dune
                    | Kind::Beach => {
                        let budget = surface::advance(g, op, weights, tick, seed);
                        let area = f64::from(g.pitch).powi(2);
                        self.moved += budget.moved / area;
                        self.travel += budget.travel / area;
                        self.added += budget.added / area;
                        self.external_solid += budget.projection;
                        continue;
                    }
                    Kind::Building | Kind::Town | Kind::Port | Kind::Farm | Kind::Road | Kind::Ruin => {
                        if self.cells.is_empty() {
                            continue;
                        }
                        let mut settlements = std::mem::take(&mut g.settlements);
                        settlements.advance(
                            g, op, weights, self.planting_mask.as_deref(), seed,
                            &mut self.settlement_progress,
                        );
                        g.settlements = settlements;
                        if grades_land {
                            let (budget, resolution) = surface::grade_settlement(g, op, weights)?;
                            let area = f64::from(g.pitch).powi(2);
                            self.moved += budget.moved / area;
                            self.travel += budget.travel / area;
                            self.external_solid += budget.projection;
                            if let Some(pitch) = resolution {
                                self.local_pitch = Some(self.local_pitch.map_or(pitch, |p| p.min(pitch)));
                            }
                        }
                    }
                    Kind::Fault | Kind::Convergence | Kind::Rift | Kind::Transform => {
                        let motion = crate::plates::advance(
                            g,
                            op,
                            weights,
                            &self.cells,
                            tick,
                            self.transform_key.as_deref(),
                        );
                        self.up += motion.uplift;
                        self.down += motion.subsidence;
                        self.shifted_columns += motion.shifted_cells;
                        self.external_solid += motion.projection;
                        continue;
                    }
                    Kind::Crystal => {
                        let mut deposit = std::mem::take(&mut g.minerals);
                        self.mineral_cells += deposit.advance(g, op, weights, &self.cells, seed);
                        g.minerals = deposit;
                    }
                    Kind::Succession => {
                        let (planted, growth) = crate::ecology::succession(g, op, weights, seed);
                        self.planted += planted;
                        self.stem_height_gain += growth;
                    }
                    Kind::GiantTree | Kind::GiantMushroom | Kind::Forest => {
                        let (planted, growth) = crate::ecology::grow_plants(
                            g,
                            op,
                            weights,
                            self.planting_mask.as_deref(),
                            tick,
                            seed,
                        );
                        self.planted += planted;
                        self.stem_height_gain += growth;
                        if op.kind != Kind::Forest {
                            let (heave, void_change, projection) =
                                crate::growth::advance(g, op, weights, tick, seed);
                            self.up += heave;
                            self.root_void_change += void_change;
                            self.external_solid += projection;
                        }
                        continue;
                    }
                    Kind::Herbs => {
                        self.herb_gain +=
                            crate::ecology::grow_herbs(g, op, &self.cells, weights, tick, seed);
                        continue;
                    }
                    Kind::Roots | Kind::Mycelium => {
                        let (heave, _, projection) =
                            crate::growth::advance(g, op, weights, tick, seed);
                        self.up += heave;
                        self.external_solid += projection;
                        continue;
                    }
                    Kind::Karst => {
                        let (removed, projection) =
                            karst::advance(g, op, &self.cells, weights, seed);
                        self.dissolved += removed;
                        self.external_solid += projection;
                    }
                    Kind::Flood => unreachable!(),
                }
            }
        }
        if op.kind != Kind::Flood && ticks > 0 {
            crate::water::after_edit(g, self.project_mode);
        }
        crate::ecology::assess(g);
        crate::settlement::assess(g);
        self.tick += ticks;
        Ok(())
    }

    pub(crate) fn exclude_surface(&mut self, cell: usize, delta: f32) {
        if delta != 0. {
            if self.external_surface.is_empty() {
                self.external_surface.resize(self.start.len(), 0.);
            }
            self.external_surface[cell] += delta;
        }
    }

    pub(crate) fn record(&self, g: &mut Grid, op: &Pass) -> Value {
        g.change = (0..self.start.len())
            .map(|i| g.top(i) - self.start[i])
            .collect();
        let final_void: f64 = (0..self.start.len())
            .map(|i| f64::from(g.void_thickness(i)))
            .sum();
        let net = g.change.iter().map(|&v| v as f64).sum::<f64>() + self.initial_void
            - final_void
            - self.external_solid;
        for (change, external) in g.change.iter_mut().zip(&self.external_surface) {
            *change -= external;
        }
        let area = f64::from(g.pitch).powi(2);
        let mut record = json!({"kind":op.kind,"cycles":self.tick,"cells":self.cells.len(),"added_m3":self.added*area,"moved_m3":self.moved*area,"balance_m3":(net-self.added-self.up+self.down+self.dissolved+self.root_void_change)*area});
        if let Some(pitch) = self.local_pitch {
            record["local_pitch_m"] = json!(pitch);
        }
        if matches!(op.kind,Kind::Building|Kind::Town|Kind::Port|Kind::Farm|Kind::Road|Kind::Ruin) {
            self.settlement_progress.report(&mut record);
        }
        if matches!(
            op.kind,
            Kind::Talus | Kind::Runoff | Kind::Wind | Kind::Dune | Kind::Ward | Kind::Resonance
        ) || matches!(op.kind, Kind::Building | Kind::Town | Kind::Farm | Kind::Port | Kind::Road) {
            record["transport_m3_m"] = json!(self.travel * area);
        }
        if matches!(
            op.kind,
            Kind::Fault | Kind::Convergence | Kind::Rift | Kind::Transform
        ) {
            record["uplift_m3"] = json!(self.up * area);
            record["subsidence_m3"] = json!(self.down * area);
        }
        if op.kind == Kind::Transform {
            record["shifted_column_steps"] = json!(self.shifted_columns);
        }
        if matches!(op.kind, Kind::Roots | Kind::Mycelium) {
            record["growth_m3"] = json!(self.up * area);
            record["uplift_m3"] = json!(self.up * area);
        }
        if matches!(
            op.kind,
            Kind::Forest | Kind::Succession | Kind::GiantTree | Kind::GiantMushroom
        ) {
            if self.root_void_change != 0. {
                record["cavity_volume_change_m3"] = json!(self.root_void_change * area);
            }
            record["plants_established"] = json!(self.planted);
            record["stem_height_gain_m"] = json!(self.stem_height_gain);
            record["uplift_m3"] = json!(self.up * area);
        }
        if op.kind == Kind::Herbs {
            record["cover_gain_m2"] = json!(self.herb_gain * area);
        }
        if op.kind == Kind::Crystal {
            record["mineral_cells"] = json!(self.mineral_cells);
        }
        if op.kind == Kind::Karst {
            record["dissolved_m3"] = json!(self.dissolved * area);
        }
        if op.kind == Kind::Flood {
            let feed = self.feed_per_cycle * self.tick as f64;
            record["water_added_m3"] = json!(feed * area);
            record["water_balance_m3"] =
                json!(crate::water::volume(g) - self.water_before - feed * area);
        }
        record
    }
}
