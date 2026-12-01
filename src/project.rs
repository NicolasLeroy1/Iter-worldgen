//! Versioned project evaluation uses the same fixed-cycle solvers as recipe replay.
mod excavation;
mod strokes;
use strokes::{Brush, Process, Stroke, Tick};

use crate::{
    grid::Grid,
    process::{mountain, mountain_with_masks, PassState},
    protocol,
    recipe::{Pass, Recipe, Weather},
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use excavation::{Excavation, Spoil, Tool};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::{BufRead, Write},
    path::PathBuf,
    sync::Arc,
};

const MAX_CYCLES: usize = 128;
const MAX_EVENTS: usize = 32;
const MAX_REQUEST: usize = 32 * 1024 * 1024;
const CHECKPOINT_INTERVAL: usize = 8;
const CHECKPOINT_LIMIT: usize = 3;
const CANCELLED: &str = "Project simulation cancelled";

#[derive(Deserialize)]
struct Project {
    recipe: Recipe,
    #[serde(default)]
    events: Vec<Event>,
    #[serde(default)]
    strokes: Vec<Stroke>,
    #[serde(default)]
    masks: Masks,
    substrate: Option<Substrate>,
}

#[derive(Default, Deserialize)]
struct Masks {
    protection: Option<String>,
    influence: Option<String>,
}

#[derive(Deserialize)]
struct Substrate {
    elevation: String,
    origin: Option<[f32; 2]>,
}

#[derive(Deserialize)]
struct Event {
    id: String,
    cycle: usize,
    #[serde(flatten)]
    kind: EventKind,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum EventKind {
    Rain(Forcing),
    Ash(Forcing),
    Excavate(Tool),
}

#[derive(Deserialize)]
struct Forcing {
    x: i32,
    z: i32,
    radius: u32,
    strength: u32,
    bearing: u32,
}

impl Forcing {
    fn weather(self, kind: &str) -> Result<Weather, String> {
        let event = Weather {
            kind: kind.into(),
            x: self.x,
            z: self.z,
            radius: self.radius,
            strength: self.strength,
            bearing: self.bearing,
        };
        if !event.valid() {
            return Err("Invalid project rain or ash event".into());
        }
        Ok(event)
    }
}

struct PlannedEvent {
    id: String,
    cycle: usize,
    kind: PlannedKind,
}

enum PlannedKind {
    Rain(Weather),
    Ash(Weather),
    Excavate(Excavation),
}

#[derive(Clone)]
enum EventProgress {
    Rain {
        forcing_added: f64,
    },
    Ash {
        emitted: f64,
        retained: f64,
        exported: f64,
    },
    Excavation {
        executed: usize,
        spoil: Spoil,
    },
}

impl EventProgress {
    fn report(&self, id: &str, cycle: usize, area: f64) -> Value {
        let mut report = match *self {
            Self::Rain { forcing_added } => {
                json!({"kind":"rain", "rain_supply_added":forcing_added})
            }
            Self::Ash {
                emitted,
                retained,
                exported,
            } => json!({
                "kind":"ash", "emitted_m3":emitted, "retained_m3":retained,
                "exported_m3":exported, "balance_m3":retained + exported - emitted,
            }),
            Self::Excavation { executed, spoil } => {
                let removed = spoil.rock + spoil.lava + spoil.sediment;
                json!({
                    "kind":"excavate", "executed_cycles":executed, "removed_m3":removed * area,
                    "rock_m3":spoil.rock * area, "lava_m3":spoil.lava * area,
                    "sediment_m3":spoil.sediment * area, "ash_m3":spoil.ash * area,
                    "exported_m3":removed * area, "balance_m3":(spoil.solid_delta + removed) * area,
                })
            }
        };
        report["id"] = json!(id);
        report["cycle"] = json!(cycle);
        report
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum PassSource {
    Base(usize),
    Stroke(usize),
}

#[derive(Clone)]
struct Snapshot {
    cycle: usize,
    grid: Grid,
    pass_index: usize,
    base_cycle: usize,
    base_pass_phase: usize,
    pass: Option<(PassSource, PassState)>,
    stroke_reports: Vec<Option<Value>>,
    stroke_spoil: Vec<Spoil>,
    interrupted_changes: HashMap<PassSource, Arc<[f32]>>,
    budgets: Vec<Value>,
    events: Vec<Option<EventProgress>>,
}

struct Runner {
    recipe: Recipe,
    events: Vec<PlannedEvent>,
    brushes: Vec<Brush>,
    timeline: Vec<Tick>,
    influence: Option<Vec<u8>>,
    total: usize,
    mountain_removed: f64,
    state: Snapshot,
    initial: Snapshot,
    checkpoints: VecDeque<Snapshot>,
}

impl Runner {
    fn new(mut project: Project, cancelled: &impl Fn() -> bool) -> Result<Self, String> {
        project.recipe.normalize()?;
        let recipe = project.recipe;
        let (width, height, pitch) = recipe.domain();
        let cells = width * height;
        let protection = decode_mask(project.masks.protection, cells, "protection")?;
        let influence = decode_mask(project.masks.influence, cells, "influence")?;
        if project.events.len() > MAX_EVENTS {
            return Err(format!(
                "A project supports at most {MAX_EVENTS} scheduled events"
            ));
        }
        check_cancellation(cancelled)?;
        let mut grid = Grid::substrate(&recipe);
        if let Some(substrate) = project.substrate {
            let elevation = protocol::unpack(&substrate.elevation, cells)?;
            if elevation.iter().any(|e| !(-32768. ..=32768.).contains(e)) {
                return Err("Imported elevations must be within ±32768 metres".into());
            }
            grid.floor = elevation
                .iter()
                .fold(-100., |floor, &e| floor.min(e - 100.));
            grid.bed = elevation;
            if let Some([x, z]) = substrate.origin {
                if [x, z].iter().any(|v| !(-1.0e7..=1.0e7).contains(v)) {
                    return Err("Invalid imported substrate origin".into());
                }
                grid.origin = [x + pitch / 2., z + pitch / 2.];
            }
        }
        grid.initialize_weather(&recipe.events);
        if let Some(protection) = &protection {
            for (active, &mask) in grid.active.iter_mut().zip(protection) {
                *active = mask == 0;
            }
        }
        let mountain_removed = if recipe.model == "massif" {
            let steps = recipe.steps.unwrap_or(0);
            if protection.is_some() || influence.is_some() {
                mountain_with_masks(&mut grid, steps, influence.as_deref())
            } else {
                mountain(&mut grid, steps)
            }
        } else {
            0.
        };
        grid.seal_rim();
        let mut ids = HashSet::new();
        let mut total: usize = recipe
            .passes
            .as_ref()
            .unwrap()
            .iter()
            .map(|pass| pass.cycles)
            .sum();
        let mut events = Vec::with_capacity(project.events.len());
        for event in project.events {
            check_cancellation(cancelled)?;
            if event.id.trim().is_empty()
                || event.id.chars().count() > 80
                || !ids.insert(event.id.clone())
            {
                return Err(
                    "Scheduled events require unique, nonempty IDs of at most 80 characters".into(),
                );
            }
            if event.cycle > MAX_CYCLES {
                return Err("Scheduled event is past cycle 128".into());
            }
            total = total.max(event.cycle);
            let kind = match event.kind {
                EventKind::Rain(forcing) => PlannedKind::Rain(forcing.weather("rain")?),
                EventKind::Ash(forcing) => PlannedKind::Ash(forcing.weather("ash")?),
                EventKind::Excavate(tool) => {
                    if tool.duration > MAX_CYCLES - event.cycle {
                        return Err("Excavation extends past cycle 128".into());
                    }
                    let excavation = tool.prepare(&grid, influence.as_deref(), cancelled)?;
                    total = total.max(event.cycle + excavation.duration);
                    PlannedKind::Excavate(excavation)
                }
            };
            events.push(PlannedEvent {
                id: event.id,
                cycle: event.cycle,
                kind,
            });
        }
        events.sort_by_key(|event| event.cycle);
        let (brushes, timeline) = strokes::compile(
            project.strokes,
            total,
            &grid,
            influence.as_deref(),
            &mut ids,
            cancelled,
        )?;
        let total = timeline.len();
        let mut state = Snapshot {
            cycle: 0,
            grid,
            pass_index: 0,
            pass: None,
            base_cycle: 0,
            base_pass_phase: 0,
            stroke_reports: vec![None; brushes.len()],
            stroke_spoil: vec![Spoil::default(); brushes.len()],
            interrupted_changes: HashMap::new(),
            budgets: Vec::new(),
            events: vec![None; events.len()],
        };
        apply_weather(&events, influence.as_deref(), &mut state, cancelled)?;
        Ok(Self {
            recipe,
            brushes,
            timeline,
            events,
            influence,
            total,
            mountain_removed,
            initial: state.clone(),
            state,
            checkpoints: VecDeque::new(),
        })
    }

    fn reuse_prefix(&mut self, previous: Runner, new_key: &Value, previous_key: &Value) {
        if ["masks", "substrate"]
            .iter()
            .any(|key| new_key.get(key) != previous_key.get(key))
        {
            return;
        }
        let recipe_base = |recipe: &Recipe| {
            let mut value = serde_json::to_value(recipe).unwrap();
            value.as_object_mut().unwrap().remove("passes");
            value
        };
        if recipe_base(&self.recipe) != recipe_base(&previous.recipe) {
            return;
        }
        let passes = self.recipe.passes.as_ref().unwrap();
        let previous_passes = previous.recipe.passes.as_ref().unwrap();
        let pass_prefix = if passes == previous_passes {
            self.total.min(previous.total)
        } else {
            passes
                .iter()
                .zip(previous_passes)
                .take_while(|(pass, old)| pass == old)
                .map(|(pass, _)| pass.cycles)
                .sum()
        };
        let events = ordered_events(new_key);
        let old_events = ordered_events(previous_key);
        let matched = events
            .iter()
            .zip(&old_events)
            .take_while(|(event, old)| event == old)
            .count();
        let earliest_edit = [events.get(matched), old_events.get(matched)]
            .into_iter()
            .flatten()
            .filter_map(|event| event["cycle"].as_u64())
            .min();
        let event_boundary = match earliest_edit {
            Some(0) => return,
            Some(cycle) => cycle as usize - 1,
            None => self.total.min(previous.total),
        };
        let last_valid_base = pass_prefix.min(event_boundary);
        let last_valid = self
            .timeline
            .iter()
            .zip(&previous.timeline)
            .take_while(|(new, old)| {
                if new != old {
                    return false;
                }
                match new {
                    Tick::Base => true,
                    Tick::Stroke { index, .. } => {
                        new_key["strokes"][*index] == previous_key["strokes"][*index]
                    }
                }
            })
            .count();
        for mut state in previous.checkpoints.into_iter().chain([previous.state]) {
            if state.cycle == 0 || state.cycle > last_valid || state.base_cycle > last_valid_base {
                continue;
            }
            state.stroke_reports.resize(self.brushes.len(), None);
            state
                .stroke_spoil
                .resize(self.brushes.len(), Spoil::default());
            state.events.truncate(matched);
            state.events.resize(self.events.len(), None);
            // A sampled state's sculpt field can be overwritten by a partial-pass report.
            // A new sample regenerates that same field from the retained pass state.
            if self
                .checkpoints
                .iter()
                .any(|checkpoint| checkpoint.cycle == state.cycle)
            {
                continue;
            }
            if self.checkpoints.len() == CHECKPOINT_LIMIT {
                self.checkpoints.pop_front();
            }
            self.checkpoints.push_back(state);
        }
    }

    fn sample(&mut self, cycles: i32, cancelled: &impl Fn() -> bool) -> Result<Value, String> {
        let target = match cycles {
            -1 => self.total,
            n if (0..=MAX_CYCLES as i32).contains(&n) => (n as usize).min(self.total),
            _ => return Err("Project cycles must be -1 or between 0 and 128".into()),
        };
        check_cancellation(cancelled)?;
        let resume = self
            .checkpoints
            .iter()
            .filter(|state| state.cycle <= target)
            .max_by_key(|state| state.cycle);
        if self.state.cycle > target || resume.is_some_and(|state| state.cycle > self.state.cycle) {
            self.state = resume.unwrap_or(&self.initial).clone();
        }
        // A cancelled boundary can contain only the weather already completed at that cycle.
        // Finish it before exposing a snapshot, advancing, or storing a checkpoint.
        apply_weather(
            &self.events,
            self.influence.as_deref(),
            &mut self.state,
            cancelled,
        )?;
        while self.state.cycle < target {
            check_cancellation(cancelled)?;
            let previous_pass = self.state.pass_index;
            self.step()?;
            apply_weather(
                &self.events,
                self.influence.as_deref(),
                &mut self.state,
                cancelled,
            )?;
            if (self.state.cycle % CHECKPOINT_INTERVAL == 0
                || self.state.pass_index != previous_pass)
                && !self
                    .checkpoints
                    .iter()
                    .any(|state| state.cycle == self.state.cycle)
            {
                if self.checkpoints.len() == CHECKPOINT_LIMIT {
                    self.checkpoints.pop_front();
                }
                self.checkpoints.push_back(self.state.clone());
            }
        }
        check_cancellation(cancelled)?;
        let mut budgets = self.state.budgets.clone();
        let mut stroke_reports = self.state.stroke_reports.clone();
        if let Some((source, pass)) = &self.state.pass {
            let op = pass_operation(&self.recipe, &self.brushes, *source);
            let record = pass.record(&mut self.state.grid, op);
            extend_change(
                &mut self.state.grid.change,
                self.state.interrupted_changes.get(source),
            );
            merge_pass_report(*source, &mut budgets, &mut stroke_reports, record);
        }
        let stroke_reports: Vec<_> = stroke_reports
            .into_iter()
            .zip(&self.brushes)
            .filter_map(|(report, brush)| {
                report.map(|mut value| {
                    value["id"] = json!(brush.id);
                    value
                })
            })
            .collect();
        let area = f64::from(self.state.grid.pitch).powi(2);
        let reports: Vec<_> = self
            .events
            .iter()
            .zip(&self.state.events)
            .filter_map(|(event, progress)| {
                progress
                    .as_ref()
                    .map(|progress| progress.report(&event.id, event.cycle, area))
            })
            .collect();
        let mut survey = protocol::survey(
            &self.recipe,
            &self.state.grid,
            &budgets,
            self.mountain_removed,
        );
        survey["cycle"] = json!(self.state.cycle);
        survey["total_cycles"] = json!(self.total);
        survey["base_cycle"] = json!(self.state.base_cycle);
        survey["strokes_applied"] = json!(stroke_reports);
        survey["floor"] = json!(self.state.grid.floor);
        survey["events_applied"] = json!(reports);
        Ok(survey)
    }

    fn step(&mut self) -> Result<(), String> {
        let state = &mut self.state;
        let tick = self.timeline[state.cycle];
        let source = match tick {
            Tick::Base if state.pass_index < self.recipe.passes.as_ref().unwrap().len() => {
                Some(PassSource::Base(state.pass_index))
            }
            Tick::Stroke { index, .. }
                if matches!(self.brushes[index].process, Process::Pass(_)) =>
            {
                Some(PassSource::Stroke(index))
            }
            _ => None,
        };
        if state
            .pass
            .as_ref()
            .is_some_and(|(active, _)| Some(*active) != source)
        {
            finish_segment(state, &self.recipe, &self.brushes);
        }
        if tick == Tick::Base {
            let mut delta = None;
            for (index, event) in self.events.iter().enumerate() {
                let PlannedKind::Excavate(operation) = &event.kind else {
                    continue;
                };
                let Some(phase) = state.base_cycle.checked_sub(event.cycle) else {
                    continue;
                };
                if phase >= operation.duration {
                    continue;
                }
                let delta = delta.get_or_insert_with(|| vec![0.; state.grid.bed.len()]);
                let change = operation.step(&mut state.grid, phase, delta);
                if let Some((_, pass)) = &mut state.pass {
                    pass.external_solid += change.solid_delta;
                }
                let report = state.events[index].get_or_insert(EventProgress::Excavation {
                    executed: 0,
                    spoil: Spoil::default(),
                });
                if let EventProgress::Excavation { executed, spoil } = report {
                    *executed += 1;
                    spoil.add(change);
                }
            }
            if let Some(delta) = delta {
                state.grid.change = delta;
            }
        }
        let phase = match tick {
            Tick::Base => state.base_pass_phase,
            Tick::Stroke { phase, .. } => phase,
        };
        if let Some(source) = source {
            let operation = pass_operation(&self.recipe, &self.brushes, source);
            let (_, pass) = state.pass.get_or_insert_with(|| {
                let mut pass =
                    PassState::new(&state.grid, operation, self.influence.as_deref(), true);
                pass.phase_start = phase;
                (source, pass)
            });
            pass.advance(&mut state.grid, operation, self.recipe.variation, 1, "cpu")?;
            if tick == Tick::Base {
                state.base_pass_phase += 1;
            }
            if phase + 1 == operation.cycles {
                finish_segment(state, &self.recipe, &self.brushes);
                if tick == Tick::Base {
                    state.pass_index += 1;
                    state.base_pass_phase = 0;
                }
            }
        } else if let Tick::Stroke { index, phase } = tick {
            let brush = &self.brushes[index];
            let Process::Event(action) = &brush.process else {
                unreachable!()
            };
            let progress = match action {
                PlannedKind::Excavate(operation) => {
                    let mut delta = vec![0.; state.grid.bed.len()];
                    let removed = operation.step(&mut state.grid, phase, &mut delta);
                    state.grid.change = delta;
                    state.stroke_spoil[index].add(removed);
                    EventProgress::Excavation {
                        executed: phase + 1,
                        spoil: state.stroke_spoil[index],
                    }
                }
                _ => {
                    state.grid.change.fill(0.);
                    weather_effect(action, self.influence.as_deref(), state)
                }
            };
            let mut report = progress.report(
                &brush.id,
                state.cycle + 1,
                f64::from(state.grid.pitch).powi(2),
            );
            report["cycles"] = json!(phase + 1);
            state.stroke_reports[index] = Some(report);
        }
        if tick == Tick::Base {
            state.base_cycle += 1;
        }
        state.cycle += 1;
        Ok(())
    }
}

fn pass_operation<'a>(recipe: &'a Recipe, brushes: &'a [Brush], source: PassSource) -> &'a Pass {
    match source {
        PassSource::Base(index) => &recipe.passes.as_ref().unwrap()[index],
        PassSource::Stroke(index) => match &brushes[index].process {
            Process::Pass(pass) => pass,
            _ => unreachable!(),
        },
    }
}

// Segment boundaries pause the phase of a pass. Physical budgets only count the
// intervals in which that pass actually ran.
fn merge_pass_report(
    source: PassSource,
    budgets: &mut Vec<Value>,
    strokes: &mut [Option<Value>],
    segment: Value,
) {
    let previous = match source {
        PassSource::Base(index) => {
            if budgets.len() == index {
                budgets.push(segment);
                return;
            }
            &mut budgets[index]
        }
        PassSource::Stroke(index) => match &mut strokes[index] {
            Some(previous) => previous,
            slot => {
                *slot = Some(segment);
                return;
            }
        },
    };
    for (field, value) in segment.as_object().unwrap() {
        if matches!(field.as_str(), "cycles" | "shifted_column_steps") {
            previous[field] = json!(previous[field].as_u64().unwrap() + value.as_u64().unwrap());
        } else if field.ends_with("_m3") {
            previous[field] = json!(previous[field].as_f64().unwrap() + value.as_f64().unwrap());
        }
    }
}

// Only interrupted operations retain a field. Checkpoints share immutable segments.
fn extend_change(change: &mut [f32], earlier: Option<&Arc<[f32]>>) {
    if let Some(earlier) = earlier {
        for (latest, first) in change.iter_mut().zip(earlier.iter()) {
            *latest += first;
        }
    }
}

fn finish_segment(state: &mut Snapshot, recipe: &Recipe, brushes: &[Brush]) {
    if let Some((source, pass)) = state.pass.take() {
        let operation = pass_operation(recipe, brushes, source);
        let record = pass.record(&mut state.grid, operation);
        extend_change(
            &mut state.grid.change,
            state.interrupted_changes.remove(&source).as_ref(),
        );
        if pass.phase_start + pass.tick < operation.cycles {
            state
                .interrupted_changes
                .insert(source, Arc::from(state.grid.change.as_slice()));
        }
        merge_pass_report(
            source,
            &mut state.budgets,
            &mut state.stroke_reports,
            record,
        );
    }
}

fn ordered_events(project: &Value) -> Vec<&Value> {
    let mut events: Vec<_> = project
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect();
    events.sort_by_key(|event| event["cycle"].as_u64());
    events
}

fn decode_mask(
    encoded: Option<String>,
    cells: usize,
    role: &str,
) -> Result<Option<Vec<u8>>, String> {
    let Some(encoded) = encoded else {
        return Ok(None);
    };
    if encoded.len() != cells.div_ceil(3) * 4 {
        return Err(format!("Invalid {role} mask length for project grid"));
    }
    let mask = B64
        .decode(encoded)
        .map_err(|error| format!("Invalid {role} mask: {error}"))?;
    if mask.len() != cells {
        return Err(format!("Invalid {role} mask length for project grid"));
    }
    Ok(Some(mask))
}

fn check_cancellation(cancelled: &impl Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

fn apply_weather(
    events: &[PlannedEvent],
    influence: Option<&[u8]>,
    state: &mut Snapshot,
    cancelled: &impl Fn() -> bool,
) -> Result<(), String> {
    let base_cycle = state.base_cycle;
    for (index, event) in events.iter().enumerate().filter(|(_, event)| {
        event.cycle == base_cycle && !matches!(event.kind, PlannedKind::Excavate(_))
    }) {
        if state.events[index].is_some() {
            continue;
        }
        check_cancellation(cancelled)?;
        let progress = weather_effect(&event.kind, influence, state);
        state.events[index] = Some(progress);
    }
    Ok(())
}

fn weather_effect(
    kind: &PlannedKind,
    influence: Option<&[u8]>,
    state: &mut Snapshot,
) -> EventProgress {
    match kind {
        PlannedKind::Rain(event) => EventProgress::Rain {
            forcing_added: state.grid.add_rain(event, influence),
        },
        PlannedKind::Ash(event) => {
            let grid = &mut state.grid;
            let mut deposits = vec![0.; grid.bed.len()];
            let mut exported = 0.;
            let emitted = Grid::ashfall(
                event,
                grid.width,
                grid.origin,
                grid.pitch,
                &mut deposits,
                &mut exported,
            );
            let mut retained = 0.;
            let mut rejected = 0.;
            let mut solid_delta = 0.;
            for (i, deposit) in deposits.iter_mut().enumerate() {
                let weight = if grid.active[i] {
                    influence.map_or(1., |mask| f32::from(mask[i]) / 255.)
                } else {
                    0.
                };
                let thickness = *deposit * weight;
                let before = grid.top(i);
                grid.sediment[i] += thickness;
                grid.ash[i] += thickness;
                grid.initial_ash[i] += thickness;
                retained += f64::from(thickness);
                rejected += f64::from(*deposit) - f64::from(thickness);
                *deposit = grid.top(i) - before;
                solid_delta += f64::from(*deposit);
            }
            let area = f64::from(grid.pitch).powi(2);
            exported += rejected * area;
            grid.ash_emitted += emitted;
            grid.ash_exported += exported;
            grid.change = deposits;
            if let Some((_, pass)) = &mut state.pass {
                pass.external_solid += solid_delta;
            }
            EventProgress::Ash {
                emitted,
                retained: retained * area,
                exported,
            }
        }
        PlannedKind::Excavate(_) => unreachable!(),
    }
}

#[derive(Deserialize)]
struct StreamRequest {
    project: Value,
    #[serde(default = "all_cycles")]
    cycles: i32,
    cancel_file: Option<PathBuf>,
}

fn all_cycles() -> i32 {
    -1
}

pub fn sample(input: Value) -> Result<Value, String> {
    let (project, cycles) = if input.get("project").is_some() {
        let request: StreamRequest =
            serde_json::from_value(input).map_err(|error| error.to_string())?;
        (request.project, request.cycles)
    } else {
        let cycles = match input.get("cycles") {
            None => all_cycles(),
            Some(value) => value
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or("Invalid project cycles")?,
        };
        (input, cycles)
    };
    let project = serde_json::from_value(project).map_err(|error| error.to_string())?;
    Runner::new(project, &|| false)?.sample(cycles, &|| false)
}

pub fn stream(mut reader: impl BufRead, mut writer: impl Write) -> Result<(), String> {
    use std::io::Read;
    let mut cached: Option<(Value, Runner)> = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader
            .by_ref()
            .take(MAX_REQUEST as u64 + 1)
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            return Ok(());
        }
        if line.len() > MAX_REQUEST {
            return Err("Project request exceeds 32 MiB".into());
        }
        let response = (|| {
            let request: StreamRequest =
                serde_json::from_slice(&line).map_err(|error| error.to_string())?;
            let cancelled = || {
                request
                    .cancel_file
                    .as_ref()
                    .is_some_and(|path| path.is_file())
            };
            check_cancellation(&cancelled)?;
            if !matches!(&cached, Some((key, _)) if *key == request.project) {
                let project = serde_json::from_value(request.project.clone())
                    .map_err(|error| error.to_string())?;
                let mut runner = Runner::new(project, &cancelled)?;
                if let Some((previous_key, previous)) = cached.take() {
                    runner.reuse_prefix(previous, &request.project, &previous_key);
                }
                cached = Some((request.project, runner));
            }
            cached
                .as_mut()
                .unwrap()
                .1
                .sample(request.cycles, &cancelled)
        })();
        let response = match response {
            Ok(survey) => json!({"survey": survey}),
            Err(error) => json!({"error": error}),
        };
        serde_json::to_writer(&mut writer, &response).map_err(|error| error.to_string())?;
        writer
            .write_all(b"\n")
            .and_then(|()| writer.flush())
            .map_err(|error| error.to_string())?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn document() -> Value {
        json!({"recipe":{"model":"workbench","revision":1,"variation":42,"width":17,"height":17,"pitch":8,
            "passes":[
                {"kind":"vent","cycles":9,"strength":3,"x":0,"z":0,"radius":80,"bearing":12},
                {"kind":"fault","cycles":12,"strength":2,"x":0,"z":0,"radius":70,"bearing":12}
            ]},"events":[{"id":"fallout","kind":"ash","cycle":9,"x":0,"z":0,"radius":80,"strength":3,"bearing":30}]})
    }

    fn runner(document: &Value) -> Runner {
        Runner::new(serde_json::from_value(document.clone()).unwrap(), &|| false).unwrap()
    }

    #[test]
    fn edits_keep_only_checkpoints_before_the_changed_input() {
        let source = document();
        let mut edits = source.clone();
        let mut original = runner(&source);
        original.sample(16, &|| false).unwrap();
        edits["recipe"]["passes"][1]["strength"] = json!(1);
        let mut updated = runner(&edits);
        updated.reuse_prefix(original, &edits, &source);
        let cycles: Vec<_> = updated
            .checkpoints
            .iter()
            .map(|state| state.cycle)
            .collect();
        assert_eq!(cycles, [8, 9]);
        assert_eq!(
            updated.sample(-1, &|| false).unwrap(),
            sample(edits.clone()).unwrap()
        );

        let mut original = runner(&source);
        original.sample(16, &|| false).unwrap();
        edits["events"][0]["strength"] = json!(4);
        let mut updated = runner(&edits);
        updated.reuse_prefix(original, &edits, &source);
        let cycles: Vec<_> = updated
            .checkpoints
            .iter()
            .map(|state| state.cycle)
            .collect();
        assert_eq!(cycles, [8]);
        assert_eq!(
            updated.sample(-1, &|| false).unwrap(),
            sample(edits).unwrap()
        );
    }

    #[test]
    fn applying_a_brush_to_the_current_frame_reuses_that_exact_prefix() {
        let source = document();
        let mut previous = runner(&source);
        let original = previous.sample(12, &|| false).unwrap();
        let mut edited = source.clone();
        edited["strokes"] = json!([{"id":"pulse","at":12,"process":{
            "kind":"flood","cycles":4,"strength":3,"x":0,"z":0,"bearing":0,"radius":80}}]);
        let mut resumed = runner(&edited);
        resumed.reuse_prefix(previous, &edited, &source);
        assert!(resumed.checkpoints.iter().any(|frame| frame.cycle == 12));
        let before = resumed.sample(12, &|| false).unwrap();
        assert_eq!(before["elevation"], original["elevation"]);
        assert_eq!(before["budgets"], original["budgets"]);
        assert_eq!(
            resumed.sample(-1, &|| false).unwrap(),
            sample(edited).unwrap()
        );
    }

    #[test]
    fn cancellation_keeps_a_consistent_resumable_state() {
        let source = document();
        let mut worker = runner(&source);
        let polls = Cell::new(0);
        let stopped = worker.sample(-1, &|| {
            polls.set(polls.get() + 1);
            polls.get() > 5
        });
        assert_eq!(stopped.unwrap_err(), CANCELLED);
        assert_eq!(worker.state.cycle, 4);
        assert_eq!(
            worker.sample(-1, &|| false).unwrap(),
            sample(source).unwrap()
        );
    }

    #[test]
    fn retry_finishes_partially_applied_weather_without_double_deposition() {
        let mut source = document();
        let events = source["events"].as_array_mut().unwrap();
        let mut second = events[0].clone();
        second["id"] = json!("second-fallout");
        events.push(second);
        let mut worker = runner(&source);
        worker.sample(8, &|| false).unwrap();
        let polls = Cell::new(0);
        let stopped = worker.sample(9, &|| {
            polls.set(polls.get() + 1);
            polls.get() > 3
        });
        assert_eq!(stopped.unwrap_err(), CANCELLED);
        assert_eq!(worker.state.cycle, 9);
        assert!(worker.state.events[0].is_some());
        assert!(worker.state.events[1].is_none());
        let resumed = worker.sample(9, &|| false).unwrap();
        assert_eq!(
            resumed,
            sample(json!({"project": source, "cycles": 9})).unwrap()
        );
    }
}
