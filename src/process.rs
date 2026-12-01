use crate::{
    grid::Grid,
    recipe::{hash, smooth, Kind, Pass},
};
use serde_json::{json, Value};
use std::f32::consts::{PI, TAU};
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
    let mut flow: Vec<_> = weights.iter().zip(&g.rain).map(|(w, r)| w * r).collect();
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
                    .min(4. * d.flow[i].sqrt() * d.grade[i] / (0.65 + 0.65 * g.cohesion[i]))
                    * weights[i];
                let loose = amount.min(g.sediment[i]);
                g.sediment[i] -= loose;
                g.ash[i] = (g.ash[i] - loose).max(0.);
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
struct Transport {
    sediment: Vec<f32>,
    ash: Vec<f32>,
    moved: f64,
}
impl Transport {
    fn new(n: usize) -> Self {
        Self {
            sediment: vec![0.; n],
            ash: vec![0.; n],
            moved: 0.,
        }
    }
    fn carry(&mut self, g: &mut Grid, i: usize, k: usize, demand: f32, weather: f32) {
        let loose = g.sediment[i].max(0.);
        let available = weather.min((g.bed[i] + g.lava[i] - g.floor).max(0.));
        let weathered = (demand - loose).clamp(0., available);
        let lava = weathered.min(g.lava[i]);
        g.lava[i] -= lava;
        let rock = lava + g.detach_bed(i, weathered - lava);
        let amount = demand.min(loose) + rock;
        let tracer = if loose > 0. {
            g.ash[i] * (amount / loose).min(1.)
        } else {
            0.
        };
        self.sediment[i] -= amount - rock;
        self.sediment[k] += amount;
        self.ash[i] -= tracer;
        self.ash[k] += tracer;
        self.moved += amount as f64;
    }
}
fn vent(g: &mut Grid, op: &Pass, top: &[f32], weights: &[f32], tick: usize, seed: u32) -> f64 {
    let (a, b) = op.axis();
    let r = op.radius as f32;
    let phase = (tick as f32 + 0.5) / op.cycles as f32;
    let bend = (phase * TAU + Grid::variation_phase(seed)).sin() * r * 0.12;
    let x = op.x as f32 + a * (phase - 0.5) * r * 0.95 - b * bend;
    let z = op.z as f32 + b * (phase - 0.5) * r * 0.95 + a * bend;
    let feed = r * (0.32 + 0.15 * (PI * phase).sin());
    let streams = ((r / g.pitch).ceil() as usize * 4).clamp(24, 160);
    let load = 0.5 * PI * feed * feed * op.strength / (g.pitch * g.pitch * streams as f32);
    let mut parcel = vec![0.; top.len()];
    let mut added = 0.;
    for stream in 0..streams {
        let mut state = hash(stream as i32, tick as i32, seed ^ op.bearing);
        let mut random = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            state as f32 / u32::MAX as f32
        };
        let angle = random() * TAU;
        let (mut dx, mut dz) = angle.sin_cos();
        let offset = random().sqrt() * r * 0.14;
        let cx = ((x + dx * offset - g.origin[0]) / g.pitch).round() as isize;
        let cz = ((z + dz * offset - g.origin[1]) / g.pitch).round() as isize;
        if cx < 0 || cz < 0 || cx >= g.width as isize || cz >= g.height as isize {
            continue;
        }
        let mut i = cz as usize * g.width + cx as usize;
        let mut left = load * weights[i];
        if left == 0. {
            continue;
        }
        added += left as f64;
        let mut prev = usize::MAX;
        let steps = ((0.17 + 0.42 * (a * dx + b * dz).abs()) * r * (0.7 + 0.55 * random())
            / g.pitch)
            .round()
            .max(2.) as usize;
        for step in 0..steps {
            let mut best = -0.15;
            let mut target = None;
            for (k, u, v, d) in edges(g, i) {
                let align = dx * u + dz * v;
                if k == prev || weights[k] <= 0. || align < -0.5 {
                    continue;
                }
                let score = 1.8 * (top[i] - top[k]) / d + 0.5 * align + 0.3 * (random() - 0.5);
                if score > best {
                    best = score;
                    target = Some((k, u, v))
                }
            }
            let Some((k, u, v)) = target else { break };
            let deposit = left * (0.06 + 0.42 * (step + 1) as f32 / steps as f32);
            parcel[i] += deposit;
            left -= deposit;
            prev = i;
            i = k;
            let len = (dx + u).hypot(dz + v);
            dx = (dx + u) / len;
            dz = (dz + v) / len;
        }
        parcel[i] += left;
    }
    for _ in 0..3 {
        let mut delta = vec![0.; top.len()];
        for i in 0..top.len() {
            if parcel[i] < 0.0001 {
                continue;
            }
            let mut slopes = [(0, 0.); 8];
            let mut total = 0.;
            for (dest, (k, _, _, d)) in slopes.iter_mut().zip(edges(g, i)) {
                let drop = if weights[k] > 0. {
                    (top[i] + parcel[i] - top[k] - parcel[k] - 0.20 * d).max(0.)
                } else {
                    0.
                };
                *dest = (k, drop);
                total += drop;
            }
            if total > 0. {
                let moved = (0.45 * parcel[i]).min(total * 0.12);
                delta[i] -= moved;
                for (k, d) in slopes {
                    delta[k] += moved * d / total;
                }
            }
        }
        for (p, d) in parcel.iter_mut().zip(delta) {
            *p += d
        }
    }
    for (l, v) in g.lava.iter_mut().zip(parcel) {
        *l += v
    }
    added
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
        let mut pass = PassState::new(g, op, None, false);
        pass.advance(g, op, seed, ticks, backend)?;
        budgets.push(pass.record(g, op));
    }
    Ok(budgets)
}

/// Retains the phase and full-pass accounting when a pass is evaluated in segments.
#[derive(Clone)]
pub(crate) struct PassState {
    pub(crate) tick: usize,
    pub(crate) external_solid: f64,
    pub(crate) phase_start: usize,
    start: Vec<f32>,
    initial_void: f64,
    weights: Vec<f32>,
    cells: Vec<usize>,
    flood_source: Vec<f32>,
    flood_over_protection: bool,
    water_before: f64,
    feed_per_cycle: f64,
    added: f64,
    moved: f64,
    up: f64,
    down: f64,
    shifted_columns: usize,
    dissolved: f64,
}

impl PassState {
    pub(crate) fn new(g: &Grid, op: &Pass, influence: Option<&[u8]>, project_mode: bool) -> Self {
        let flood_over_protection = project_mode && op.kind == Kind::Flood;
        let start = g.heights();
        let initial_void = (0..start.len())
            .map(|i| f64::from(g.void_thickness(i)))
            .sum();
        let radius = op.radius as f32;
        let weights: Vec<_> = (0..start.len())
            .map(|i| {
                if !(if flood_over_protection {
                    g.inside_rim(i)
                } else {
                    g.active[i]
                }) {
                    return 0.;
                }
                let (x, z) = g.pos(i);
                let radial = if radius == 0. {
                    1.
                } else {
                    1. - smooth(0.72, 1., (x - op.x as f32).hypot(z - op.z as f32) / radius)
                };
                radial * influence.map_or(1., |mask| f32::from(mask[i]) / 255.)
            })
            .collect();
        let cells = (0..start.len()).filter(|&i| weights[i] > 0.).collect();
        let flood_source = if op.kind == Kind::Flood {
            (0..start.len())
                .map(|i| {
                    let (x, z) = g.pos(i);
                    let d = (x - op.x as f32).hypot(z - op.z as f32);
                    weights[i] * op.strength * (-5. * (d / radius).powi(2)).exp()
                })
                .collect()
        } else {
            Vec::new()
        };
        let feed_per_cycle = flood_source.iter().map(|&v| v as f64).sum();
        Self {
            tick: 0,
            external_solid: 0.,
            phase_start: 0,
            start,
            initial_void,
            weights,
            cells,
            flood_source,
            flood_over_protection,
            water_before: g.water.iter().map(|&v| v as f64).sum(),
            feed_per_cycle,
            added: 0.,
            moved: 0.,
            up: 0.,
            down: 0.,
            shifted_columns: 0,
            dissolved: 0.,
        }
    }

    pub(crate) fn advance(
        &mut self,
        g: &mut Grid,
        op: &Pass,
        seed: u32,
        ticks: usize,
        backend: &str,
    ) -> Result<(), String> {
        let phase = self.phase_start + self.tick;
        debug_assert!(phase + ticks <= op.cycles);
        if op.kind == Kind::Flood {
            if self.flood_over_protection {
                crate::water::flood_project(g, &self.flood_source, ticks);
            } else {
                crate::water::flood(g, &self.flood_source, ticks, backend)?;
            }
        } else {
            let n = self.start.len();
            let r = op.radius as f32;
            let axis = op.axis();
            let weights = &self.weights;
            for tick in phase..phase + ticks {
                match op.kind {
                    Kind::Convergence | Kind::Rift | Kind::Transform => {
                        let motion = crate::plates::advance(g, op, weights, &self.cells, tick);
                        self.up += motion.uplift;
                        self.down += motion.subsidence;
                        self.shifted_columns += motion.shifted_cells;
                        continue;
                    }
                    Kind::Roots | Kind::Mycelium => {
                        self.up += crate::growth::advance(g, op, &self.cells, weights, tick, seed);
                        continue;
                    }
                    _ => {}
                }
                let top = g.heights();
                if op.kind == Kind::Vent {
                    self.added += vent(g, op, &top, weights, tick, seed);
                    continue;
                }
                let mut tr = Transport::new(n);
                let drainage = (op.kind == Kind::Runoff).then(|| drain(g, &top, weights));
                for &i in &self.cells {
                    let w = weights[i];
                    let force = op.strength * w;
                    let (x, z) = g.pos(i);
                    let (dx, dz) = (x - op.x as f32, z - op.z as f32);
                    let dist = dx.hypot(dz);
                    let hardness = g.cohesion[i] + (0.88 - g.cohesion[i]) * g.lava[i].clamp(0., 1.);
                    let weather = g.weathering[i];
                    match op.kind {
                        Kind::Fault => {
                            let along = (dx * axis.0 + dz * axis.1) / r;
                            let across =
                                (-dx * axis.1 + dz * axis.0) / r - 0.1 * (4. * along).sin();
                            let front = -1. + 2. * (tick as f32 + 0.5) / op.cycles as f32;
                            let slip = force
                                * (-7. * (along - front).powi(2) - 4. * across * across).exp()
                                * (18. * across).tanh();
                            g.bed[i] += slip;
                            g.displacement[i] += slip;
                            for interval in &mut g.caves[i] {
                                interval[0] += slip;
                                interval[1] += slip
                            }
                            self.up += slip.max(0.) as f64;
                            self.down += (-slip).max(0.) as f64;
                        }
                        Kind::Karst => {
                            let along = (dx * axis.0 + dz * axis.1) / r;
                            let across = (-dx * axis.1 + dz * axis.0) / r;
                            let channel = (1.
                                - ((across
                                    - 0.15 * (5. * along + Grid::variation_phase(seed)).sin())
                                    / 0.32)
                                    .powi(2))
                            .max(0.);
                            let cut = force * channel * weather * (1.15 - hardness) * g.rain[i];
                            let mid = g.original[i] + g.displacement[i] - r * 0.12;
                            self.dissolved += f64::from(g.dissolve_seam(i, mid, cut));
                        }
                        Kind::Runoff => {
                            let d = drainage.as_ref().unwrap();
                            let k = d.to[i];
                            if k != usize::MAX {
                                let cap =
                                    1.4 * force * d.flow[i].sqrt() * d.grade[i] / (0.4 + hardness);
                                tr.carry(
                                    g,
                                    i,
                                    k,
                                    cap.min((top[i] - top[k]) * 0.32 * w),
                                    cap * weather,
                                );
                            }
                        }
                        Kind::Talus => {
                            let rock = 0.14 + 0.65 * hardness;
                            let friction = rock + (0.22 - rock) * smooth(0.04, 0.8, g.sediment[i]);
                            let mut best = 0.;
                            let mut target = i;
                            for (k, _, _, d) in edges(g, i) {
                                let excess = top[i] - top[k] - friction * d;
                                if excess > best {
                                    best = excess;
                                    target = k
                                }
                            }
                            if target != i {
                                tr.carry(
                                    g,
                                    i,
                                    target,
                                    (0.21 * op.strength).min(0.45) * best * w,
                                    force * (0.12 + 0.78 * g.rain[i]) * (1.12 - hardness) * weather,
                                )
                            }
                        }
                        Kind::Ward => {
                            let rim = 0.54 * r;
                            if dist <= rim {
                                continue;
                            }
                            let drive = force
                                * smooth(0.10, 0.82, (dx * axis.0 + dz * axis.1) / dist)
                                * smooth(0., (3. * g.pitch).max(0.16 * r), dist - rim);
                            let mut best = 0.;
                            let mut target = i;
                            for (k, u, v, d) in edges(g, i) {
                                let radius = (dx + u * d).hypot(dz + v * d);
                                if weights[k] == 0. || radius < rim || radius >= dist {
                                    continue;
                                }
                                let score = (dist - radius) / d
                                    - ((top[k] - top[i]) / d).max(0.) / (1. + drive);
                                if score > best {
                                    best = score;
                                    target = k
                                }
                            }
                            if target != i {
                                tr.carry(
                                    g,
                                    i,
                                    target,
                                    drive * best.min(1.),
                                    drive * (1. - 0.8 * hardness) * weather,
                                )
                            }
                        }
                        Kind::Wind | Kind::Resonance => {
                            let (mut heading, mut drive) = (axis, force);
                            if op.kind == Kind::Resonance {
                                drive *= 1.
                                    - smooth(
                                        0.,
                                        (2. * g.pitch).max(0.14 * r),
                                        (dist - r * (tick as f32 + 0.5) / op.cycles as f32).abs(),
                                    );
                                if dist > 0. {
                                    heading = (dx / dist, dz / dist)
                                }
                            }
                            let mut best = f32::NEG_INFINITY;
                            let mut target = i;
                            for (k, u, v, _) in edges(g, i) {
                                let align = u * heading.0 + v * heading.1;
                                if align < 0.35 {
                                    continue;
                                }
                                let score = align - 0.55 * (top[k] - top[i]) / g.pitch;
                                if score > best {
                                    best = score;
                                    target = k
                                }
                            }
                            if target != i {
                                tr.carry(
                                    g,
                                    i,
                                    target,
                                    drive * (1. + (top[i] - top[target]) / g.pitch).clamp(0.1, 2.),
                                    drive * (1. - 0.8 * hardness) * weather,
                                )
                            }
                        }
                        Kind::Flood
                        | Kind::Vent
                        | Kind::Convergence
                        | Kind::Rift
                        | Kind::Transform
                        | Kind::Roots
                        | Kind::Mycelium => unreachable!(),
                    }
                }
                self.moved += tr.moved;
                for i in 0..n {
                    g.sediment[i] = (g.sediment[i] + tr.sediment[i]).max(0.);
                    g.ash[i] = (g.ash[i] + tr.ash[i]).clamp(0., g.sediment[i]);
                }
            }
        }
        self.tick += ticks;
        Ok(())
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
        let area = f64::from(g.pitch).powi(2);
        let mut record = json!({"kind":op.kind,"cycles":self.tick,"cells":self.cells.len(),"added_m3":self.added*area,"moved_m3":self.moved*area,"balance_m3":(net-self.added-self.up+self.down+self.dissolved)*area});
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
        if op.kind == Kind::Karst {
            record["dissolved_m3"] = json!(self.dissolved * area);
        }
        if op.kind == Kind::Flood {
            let feed = self.feed_per_cycle * self.tick as f64;
            record["water_added_m3"] = json!(feed * area);
            record["water_balance_m3"] = json!(
                (g.water.iter().map(|&v| v as f64).sum::<f64>() - self.water_before - feed) * area
            );
        }
        record
    }
}
