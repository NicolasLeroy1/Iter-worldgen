//! Versioned project evaluation uses the same fixed-cycle solvers as recipe replay.
pub(crate) mod excavation;
mod strokes;
use strokes::{Brush, Process, Stroke, Tick};

use crate::{
    grid::Grid,
    influence::{self, Influence, InfluenceRuntime, PlannedInfluence},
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

pub(crate) const MAX_CYCLES: usize = 512;
const MAX_EVENTS: usize = 128;
const MAX_REQUEST: usize = 32 * 1024 * 1024;
const CHECKPOINT_INTERVAL: usize = 8;
const CHECKPOINT_LIMIT: usize = 12;
const CANCELLED: &str = "Project simulation cancelled";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    format: Option<String>,
    revision: Option<u32>,
    recipe: Recipe,
    #[serde(default)]
    events: Vec<Event>,
    #[serde(default)]
    strokes: Vec<Stroke>,
    #[serde(default)]
    influences: Vec<Influence>,
    total_cycles: Option<usize>,
    #[serde(default)]
    masks: Masks,
    substrate: Option<Substrate>,
    #[serde(default)]
    voxel_bricks: Vec<crate::voxel::substrate::Brick>,
    floor: Option<f32>,
    #[serde(default, rename = "view")]
    _view: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Masks {
    protection: Option<String>,
    influence: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Substrate {
    elevation: String,
    origin: Option<[f64; 2]>,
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
    #[serde(default)]
    muted: bool,
    x: i32,
    z: i32,
    radius: u32,
    strength: u32,
    bearing: u32,
}

impl Forcing {
    fn weather(self, kind: &str) -> Result<Weather, String> {
        let event = Weather {
            muted: self.muted,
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

impl PlannedKind {
    fn muted_report(&self, elapsed: usize) -> Option<EventProgress> {
        let kind = match self {
            Self::Rain(event) if event.muted => "rain",
            Self::Ash(event) if event.muted => "ash",
            Self::Excavate(cut) if cut.muted => "excavate",
            _ => return None,
        };
        Some(EventProgress::Muted { kind, elapsed })
    }
}

#[derive(Clone)]
enum EventProgress {
    Muted {
        kind: &'static str,
        elapsed: usize,
    },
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
            Self::Muted { kind, elapsed } => json!({
                "kind":kind, "muted":true, "cycles":elapsed, "executed_cycles":0,
            }),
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
                    "local_pitch_m":(spoil.sample_pitch>0.).then_some(spoil.sample_pitch),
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum CutSource {
    Event(usize),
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
    cuts: HashMap<CutSource, Vec<f32>>,
    weather_last: bool,
    interrupted_changes: HashMap<PassSource, Arc<[f32]>>,
    damaged_structures: HashMap<PassSource, std::collections::BTreeSet<String>>,
    budgets: Vec<Value>,
    events: Vec<Option<EventProgress>>,
    influences: Vec<InfluenceRuntime>,
}

/// An evaluated terrain project with persistent replay state. Queries at different
/// pitches share the same world and playhead.
pub struct World {
    recipe: Recipe,
    events: Vec<PlannedEvent>,
    brushes: Vec<Brush>,
    influences: Vec<PlannedInfluence>,
    timeline: Vec<Tick>,
    influence: Option<Vec<u8>>,
    total: usize,
    mountain_removed: f64,
    state: Snapshot,
    initial: Snapshot,
    checkpoints: VecDeque<Snapshot>,
}

impl World {
    /// Open a project at its initial cycle, including local material bricks.
    pub fn open(document: Value) -> Result<Self, String> {
        Self::new(
            serde_json::from_value(document).map_err(|e| e.to_string())?,
            &|| false,
        )
    }
    /// Advance or rewind to a cycle. Pass -1 to evaluate the final frame.
    pub fn seek(&mut self, cycles: i32) -> Result<(), String> {
        self.advance_to(cycles, &|| false)
    }

    /// Sample the current material field without replay or a world-sized allocation.
    pub fn voxels(&self, window: crate::voxel::Window) -> Result<Vec<u8>, String> {
        crate::voxel::sample(&self.state.grid, window)
    }

    fn new(mut project: Project, cancelled: &impl Fn() -> bool) -> Result<Self, String> {
        if project.format.is_some()
            && (project.format.as_deref() != Some("iter-worldgen-project")
                || !matches!(project.revision, Some(1) | Some(2)))
        {
            return Err("Unsupported project format or revision".into());
        }
        project.recipe.normalize()?;
        let recipe = project.recipe;
        let (width, height, _) = recipe.domain();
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
                grid.set_world_corner([x, z]);
            }
        }
        crate::voxel::substrate::Substrate::install(
            &mut grid,
            project.voxel_bricks,
            &recipe.materials,
        )?;
        if let Some(floor) = project.floor {
            if !floor.is_finite() || !(-32768. ..=32768.).contains(&floor) {
                return Err("Project floor must be finite and within ±32768 metres".into());
            }
            grid.floor = floor;
        }
        crate::water::compartments::seed(&mut grid);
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
        crate::water::compartments::remap(&mut grid);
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
                return Err(format!("Scheduled event is past cycle {MAX_CYCLES}"));
            }
            total = total.max(event.cycle);
            let kind = match event.kind {
                EventKind::Rain(forcing) => PlannedKind::Rain(forcing.weather("rain")?),
                EventKind::Ash(forcing) => PlannedKind::Ash(forcing.weather("ash")?),
                EventKind::Excavate(tool) => {
                    if tool.duration > MAX_CYCLES - event.cycle {
                        return Err(format!("Excavation extends past cycle {MAX_CYCLES}"));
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
        let planned_influences = influence::compile(
            project.influences,
            &grid,
            influence.as_deref(),
            &mut ids,
            cancelled,
        )?;
        if let Some(tc) = project.total_cycles {
            if tc > MAX_CYCLES {
                return Err(format!("Project total_cycles must be <= {MAX_CYCLES}"));
            }
        }
        let max_inf_end = planned_influences
            .iter()
            .map(|inf| inf.end_tick)
            .max()
            .unwrap_or(0);
        let total = timeline
            .len()
            .max(max_inf_end)
            .max(project.total_cycles.unwrap_or(0));
        if total > MAX_CYCLES {
            return Err(format!("Project total cycles exceeds limit of {MAX_CYCLES}"));
        }
        let mut state = Snapshot {
            cycle: 0,
            grid,
            pass_index: 0,
            pass: None,
            base_cycle: 0,
            base_pass_phase: 0,
            stroke_reports: vec![None; brushes.len()],
            cuts: HashMap::new(),
            weather_last: false,
            stroke_spoil: vec![Spoil::default(); brushes.len()],
            interrupted_changes: HashMap::new(),
            damaged_structures: HashMap::new(),
            budgets: Vec::new(),
            events: vec![None; events.len()],
            influences: vec![InfluenceRuntime::default(); planned_influences.len()],
        };
        apply_weather(&events, influence.as_deref(), &mut state, cancelled)?;
        Ok(Self {
            recipe,
            brushes,
            influences: planned_influences,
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

    fn reuse_prefix(&mut self, previous: World, new_key: &Value, previous_key: &Value) {
        if ["masks", "substrate", "voxel_bricks"]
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
        let matched_ticks = self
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
        let mut last_valid = if matched_ticks == self.timeline.len()
            && self.timeline.len() == previous.timeline.len()
        {
            self.total.min(previous.total)
        } else {
            matched_ticks
        };
        let new_infs = new_key.get("influences").and_then(Value::as_array);
        let old_infs = previous_key.get("influences").and_then(Value::as_array);
        if new_infs != old_infs {
            let max_len = new_infs.map_or(0, Vec::len).max(old_infs.map_or(0, Vec::len));
            let mut earliest_inf = None::<usize>;
            for i in 0..max_len {
                let a = new_infs.and_then(|v| v.get(i));
                let b = old_infs.and_then(|v| v.get(i));
                if a != b {
                    for spec in [a, b].into_iter().flatten() {
                        let st = spec.get("start_tick").and_then(Value::as_u64).unwrap_or(0) as usize;
                        earliest_inf = Some(earliest_inf.map_or(st, |cur| cur.min(st)));
                    }
                }
            }
            match earliest_inf {
                Some(0) | None => return,
                Some(tick) => last_valid = last_valid.min(tick),
            }
        }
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
            state
                .influences
                .resize_with(self.influences.len(), InfluenceRuntime::default);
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

    fn advance_to(&mut self, cycles: i32, cancelled: &impl Fn() -> bool) -> Result<(), String> {
        let target = match cycles {
            -1 => self.total,
            n if (0..=MAX_CYCLES as i32).contains(&n) => (n as usize).min(self.total),
            _ => return Err(format!("Project cycles must be -1 or between 0 and {MAX_CYCLES}")),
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
            if let Err(error) = self.step() {
                // A failed resolution request may follow an excavation on the
                // same tick. Restore a completed boundary before a retry.
                self.state = self
                    .checkpoints
                    .iter()
                    .filter(|s| s.cycle <= self.state.cycle)
                    .max_by_key(|s| s.cycle)
                    .unwrap_or(&self.initial)
                    .clone();
                return Err(error);
            }
            apply_weather(
                &self.events,
                self.influence.as_deref(),
                &mut self.state,
                cancelled,
            )?;
            if (self.state.cycle.is_multiple_of(CHECKPOINT_INTERVAL)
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
        check_cancellation(cancelled)
    }

    fn sample(&mut self, cycles: i32, cancelled: &impl Fn() -> bool) -> Result<Value, String> {
        self.advance_to(cycles, cancelled)?;
        let mut budgets = self.state.budgets.clone();
        let mut stroke_reports = self.state.stroke_reports.clone();
        if let Some((source, pass)) = &self.state.pass {
            let op = pass_operation(&self.recipe, &self.brushes, *source);
            let weather_change = self
                .state
                .weather_last
                .then(|| std::mem::take(&mut self.state.grid.change));
            let record = pass.record(&mut self.state.grid, op);
            extend_change(
                &mut self.state.grid.change,
                self.state.interrupted_changes.get(source),
            );
            if let Some(change) = weather_change {
                self.state.grid.change = change;
            }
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
        if !self.influences.is_empty() {
            let influence_reports: Vec<Value> = self
                .influences
                .iter()
                .zip(&self.state.influences)
                .map(|(plan, rt)| influence::format_report(plan, rt, self.state.cycle, area))
                .collect();
            survey["influence_reports"] = json!(influence_reports);
        }
        Ok(survey)
    }

    fn step(&mut self) -> Result<(), String> {
        let state = &mut self.state;
        let current_cycle = state.cycle;
        let in_legacy_timeline = current_cycle < self.timeline.len();
        let tick = self.timeline.get(current_cycle).copied().unwrap_or(Tick::Base);
        let source = if in_legacy_timeline {
            match tick {
                Tick::Base if state.pass_index < self.recipe.passes.as_ref().unwrap().len() => {
                    Some(PassSource::Base(state.pass_index))
                }
                Tick::Stroke { index, .. }
                    if matches!(self.brushes[index].process, Process::Pass(_)) =>
                {
                    Some(PassSource::Stroke(index))
                }
                _ => None,
            }
        } else {
            None
        };
        if state
            .pass
            .as_ref()
            .is_some_and(|(active, _)| Some(*active) != source)
        {
            finish_segment(state, &self.recipe, &self.brushes);
        }
        let operation = source.map(|s| pass_operation(&self.recipe, &self.brushes, s));
        let muted = operation.is_some_and(|op| op.muted);
        if muted || !in_legacy_timeline {
            state.grid.change.fill(0.);
        }
        state.weather_last = false;
        if in_legacy_timeline && tick == Tick::Base {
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
                if let Some(skipped) = event.kind.muted_report(phase + 1) {
                    state.events[index] = Some(skipped);
                    continue;
                }
                let key = CutSource::Event(index);
                let change = operation.step(
                    &mut state.grid,
                    phase,
                    state.cuts.entry(key).or_default(),
                    |i, delta| {
                        if let Some((_, pass)) = &mut state.pass {
                            pass.exclude_surface(i, delta);
                        }
                    },
                )?;
                if phase + 1 == operation.duration {
                    state.cuts.remove(&key);
                }
                if let Some((_, pass)) = &mut state.pass {
                    pass.external_solid += change.parent_delta;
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
        }
        if in_legacy_timeline {
            let phase = match tick {
                Tick::Base => state.base_pass_phase,
                Tick::Stroke { phase, .. } => phase,
            };
            if let (Some(source), Some(operation)) = (source, operation) {
                if muted {
                    merge_pass_report(
                        source,
                        &mut state.budgets,
                        &mut state.stroke_reports,
                        crate::process::muted_budget(operation, 1),
                    );
                } else {
                    let (_, pass) = state.pass.get_or_insert_with(|| {
                        let mut pass = PassState::new(
                            &state.grid,
                            operation,
                            self.influence.as_deref(),
                            true,
                        );
                        pass.phase_start = phase;
                        (source, pass)
                    });
                    pass.advance(&mut state.grid, operation, self.recipe.variation, 1, "cpu")?;
                }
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
                let progress = if let Some(skipped) = action.muted_report(phase + 1) {
                    state.grid.change.fill(0.);
                    skipped
                } else {
                    match action {
                        PlannedKind::Excavate(operation) => {
                            let key = CutSource::Stroke(index);
                            let removed = operation.step(
                                &mut state.grid,
                                phase,
                                state.cuts.entry(key).or_default(),
                                |_, _| {},
                            )?;
                            if phase + 1 == operation.duration {
                                state.cuts.remove(&key);
                            }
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
        }
        let mut active_influences: Vec<(usize, i32)> = self
            .influences
            .iter()
            .enumerate()
            .filter(|(_, inf)| inf.is_active_at(current_cycle))
            .map(|(idx, inf)| (idx, inf.phase_order))
            .collect();
        active_influences.sort_by_key(|&(idx, order)| (order, idx));
        let mut needs_inf_post_assess = false;
        for (idx, _) in active_influences {
            let plan = &self.influences[idx];
            let mut runtime = std::mem::take(&mut state.influences[idx]);
            let mut exclude = |cell: usize, delta: f32| {
                if let Some((_, pass)) = &mut state.pass {
                    pass.exclude_surface(cell, delta);
                }
            };
            let res = influence::step_influence(
                plan,
                current_cycle,
                &mut state.grid,
                &self.recipe,
                self.influence.as_deref(),
                &mut runtime,
                &mut exclude,
            );
            state.influences[idx] = runtime;
            if res? {
                needs_inf_post_assess = true;
            }
        }
        if (in_legacy_timeline && (source.is_none() || muted)) || needs_inf_post_assess {
            crate::water::after_edit(&mut state.grid, true);
            crate::ecology::assess(&mut state.grid);
            crate::settlement::assess(&mut state.grid);
        }
        if in_legacy_timeline && tick == Tick::Base {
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
        if matches!(
            field.as_str(),
            "cycles" | "shifted_column_steps" | "plants_established" | "mineral_cells"
                | "centres_founded" | "structures_started" | "routes_started"
                | "structures_completed"
        ) {
            previous[field] = json!(previous[field].as_u64().unwrap_or(0) + value.as_u64().unwrap_or(0));
        } else if field == "structures_damaged" {
            previous[field] = value.clone();
        } else if field == "local_pitch_m" {
            let pitch = value.as_f64().unwrap();
            previous[field] = json!(previous[field].as_f64().map_or(pitch, |earlier| earlier.min(pitch)));
        } else if field.ends_with("_m3")
            || field.ends_with("_m2")
            || field == "stem_height_gain_m"
            || field == "transport_m3_m"
        {
            previous[field] = json!(previous[field].as_f64().unwrap_or(0.) + value.as_f64().unwrap_or(0.));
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
        let mut record = pass.record(&mut state.grid, operation);
        if !pass.settlement_progress.damaged.is_empty() || state.damaged_structures.contains_key(&source) {
            let seen = state.damaged_structures.entry(source).or_default();
            seen.extend(pass.settlement_progress.damaged);
            record["structures_damaged"] = json!(seen.len());
        }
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

pub(crate) fn decode_mask(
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

pub(crate) fn check_cancellation(cancelled: &impl Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

pub(crate) fn apply_rain_event(
    grid: &mut Grid,
    event: &Weather,
    influence: Option<&[u8]>,
) -> f64 {
    grid.add_rain(event, influence)
}

pub(crate) fn apply_ash_event(
    grid: &mut Grid,
    event: &Weather,
    influence: Option<&[u8]>,
    exclude: &mut dyn FnMut(usize, f32),
) -> (f64, f64, f64, f64) {
    let mut deposits = vec![0.; grid.bed.len()];
    let mut exported = 0.;
    let emitted = Grid::ashfall(
        event,
        grid.local_point(event.x, event.z),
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
        grid.deposit_layer(i, 11, thickness);
        grid.initial_ash[i] += thickness;
        if let Some(patch) = grid.detail.get_mut(&i) {
            if let Some(cell_strata) = &patch.strata {
                let mut updated = (**patch).clone();
                let mut next_strata = cell_strata.clone();
                for s in next_strata.values_mut() {
                    crate::voxel::detail::push_stratum(s, 11, f64::from(thickness));
                }
                updated.strata = Some(next_strata);
                *patch = Arc::new(updated);
            }
        }
        retained += f64::from(thickness);
        rejected += f64::from(*deposit) - f64::from(thickness);
        *deposit = grid.top(i) - before;
        solid_delta += f64::from(*deposit);
        exclude(i, *deposit);
    }
    let area = f64::from(grid.pitch).powi(2);
    exported += rejected * area;
    grid.ash_emitted += emitted;
    grid.ash_exported += exported;
    grid.change = deposits;
    crate::water::compartments::remap(grid);
    crate::ecology::assess(grid);
    (emitted, retained * area, exported, solid_delta)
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
        let progress = if let Some(skipped) = event.kind.muted_report(0) {
            skipped
        } else {
            state.weather_last = true;
            weather_effect(&event.kind, influence, state)
        };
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
        PlannedKind::Rain(event) => {
            state.grid.change.fill(0.);
            EventProgress::Rain {
                forcing_added: apply_rain_event(&mut state.grid, event, influence),
            }
        }
        PlannedKind::Ash(event) => {
            let mut exclude = |cell: usize, delta: f32| {
                if let Some((_, pass)) = &mut state.pass {
                    pass.exclude_surface(cell, delta);
                }
            };
            let (emitted, retained, exported, solid_delta) =
                apply_ash_event(&mut state.grid, event, influence, &mut exclude);
            if let Some((_, pass)) = &mut state.pass {
                pass.external_solid += solid_delta;
            }
            EventProgress::Ash {
                emitted,
                retained,
                exported,
            }
        }
        PlannedKind::Excavate(_) => unreachable!(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamRequest {
    project: Value,
    #[serde(default = "all_cycles")]
    cycles: i32,
    cancel_file: Option<PathBuf>,
    window: Option<crate::voxel::Window>,
}

fn all_cycles() -> i32 {
    -1
}

/// Validate assets, operations and timeline insertions before replacing an editor draft.
pub fn validate(input: Value) -> Result<Value, String> {
    let project = serde_json::from_value(input).map_err(|error| error.to_string())?;
    let runner = World::new(project, &|| false)?;
    Ok(json!({"total_cycles": runner.total}))
}

pub fn sample(mut input: Value) -> Result<Value, String> {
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
        if let Some(obj) = input.as_object_mut() {
            obj.remove("cycles");
        }
        (input, cycles)
    };
    let project = serde_json::from_value(project).map_err(|error| error.to_string())?;
    World::new(project, &|| false)?.sample(cycles, &|| false)
}

/// JSON-friendly material tile for embedding engines that cannot consume binary stdout.
pub fn tile(request: Value) -> Result<Value, String> {
    let window: crate::voxel::Window = serde_json::from_value(
        request
            .get("window")
            .cloned()
            .ok_or("Missing voxel window")?,
    )
    .map_err(|e| e.to_string())?;
    window.count()?;
    let grid = volume_grid(request)?;
    Ok(json!({"voxels":B64.encode(crate::voxel::sample(&grid,window)?)}))
}

pub(crate) fn volume_grid(mut request: Value) -> Result<Grid, String> {
    if let Some(obj) = request.as_object_mut() {
        for key in ["bottom", "top", "vertical_pitch"] {
            obj.remove(key);
        }
    }
    let request: StreamRequest =
        serde_json::from_value(request).map_err(|error| error.to_string())?;
    let project = serde_json::from_value(request.project).map_err(|error| error.to_string())?;
    let mut runner = World::new(project, &|| false)?;
    runner.advance_to(request.cycles, &|| false)?;
    Ok(runner.state.grid)
}

pub fn stream(mut reader: impl BufRead, mut writer: impl Write) -> Result<(), String> {
    use std::io::Read;
    let mut cached: Option<(Value, World)> = None;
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
                let mut runner = World::new(project, &cancelled)?;
                if let Some((previous_key, previous)) = cached.take() {
                    runner.reuse_prefix(previous, &request.project, &previous_key);
                }
                cached = Some((request.project, runner));
            }
            let runner = &mut cached.as_mut().unwrap().1;
            if let Some(window) = request.window {
                window.count()?;
                runner.advance_to(request.cycles, &cancelled)?;
                let data = runner.voxels(window)?;
                return Ok(json!({"voxels":B64.encode(data)}));
            }
            runner
                .sample(request.cycles, &cancelled)
                .map(|survey| json!({"survey":survey}))
        })();
        let response = match response {
            Ok(reply) => reply,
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

    fn runner(document: &Value) -> World {
        World::new(serde_json::from_value(document.clone()).unwrap(), &|| false).unwrap()
    }

    #[test]
    fn resumed_farm_reports_the_finest_later_earthworks() {
        let pass = |kind, cycles, strength| json!({
            "kind":kind,"cycles":cycles,"strength":strength,"x":0,"z":0,"radius":120,"bearing":90
        });
        let source = json!({
            "recipe":{"model":"workbench","revision":1,"variation":77,"width":41,"height":41,
                "pitch":6,"passes":[pass("farm", 28, 4)]},
            "substrate":{"elevation":protocol::floats(&[20.;41*41])},
            "strokes":[{"id":"uplift","at":1,"process":pass("fault", 4, 4)}]
        });
        let mut world = runner(&source);
        let first = world.sample(1, &|| false).unwrap();
        assert!(first["budgets"][0].get("local_pitch_m").is_none());
        let complete = world.sample(-1, &|| false).unwrap();
        let farm = &complete["budgets"][0];
        assert!(farm["moved_m3"].as_f64().unwrap() > 0.);
        // The gentler scarp still admits lanes. On the 6 m parent grid,
        // their 1 m working resolution subdivides to 0.75 m.
        assert_eq!(farm["local_pitch_m"], 0.75);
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
