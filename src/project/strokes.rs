//! A gesture inserts solver ticks into an existing timeline without advancing its other clocks.
use super::{excavation::Tool, Forcing, Grid, PlannedKind, MAX_CYCLES};
use crate::recipe::Pass;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stroke {
    id: String,
    at: usize,
    process: Value,
}

pub(super) enum Process {
    Pass(Pass),
    Event(PlannedKind),
}

pub(super) struct Brush {
    pub id: String,
    pub process: Process,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tick {
    Base,
    Stroke { index: usize, phase: usize },
}

pub(super) fn compile(
    entries: Vec<Stroke>,
    base_ticks: usize,
    grid: &Grid,
    influence: Option<&[u8]>,
    ids: &mut HashSet<String>,
    cancelled: &impl Fn() -> bool,
) -> Result<(Vec<Brush>, Vec<Tick>), String> {
    if entries.len() > 128 {
        return Err("A project supports at most 128 strokes".into());
    }
    let mut timeline = vec![Tick::Base; base_ticks];
    let mut brushes = Vec::with_capacity(entries.len());
    for stroke in entries {
        super::check_cancellation(cancelled)?;
        if stroke.id.trim().is_empty()
            || stroke.id.chars().count() > 80
            || !ids.insert(stroke.id.clone())
        {
            return Err("Strokes require a unique, nonempty ID of at most 80 characters".into());
        }
        if stroke.at > timeline.len() {
            return Err("Stroke insertion is beyond the current timeline".into());
        }
        let (process, duration) = match stroke.process["kind"].as_str() {
            Some(kind @ ("ash" | "rain")) => {
                let forcing: Forcing =
                    serde_json::from_value(stroke.process.clone()).map_err(|e| e.to_string())?;
                let weather = forcing.weather(kind)?;
                let action = if kind == "ash" {
                    PlannedKind::Ash(weather)
                } else {
                    PlannedKind::Rain(weather)
                };
                (Process::Event(action), 1)
            }
            Some("excavate") => {
                let tool: Tool =
                    serde_json::from_value(stroke.process).map_err(|e| e.to_string())?;
                let prepared = tool.prepare(grid, influence, cancelled)?;
                let duration = prepared.duration;
                (Process::Event(PlannedKind::Excavate(prepared)), duration)
            }
            _ => {
                let pass: Pass =
                    serde_json::from_value(stroke.process).map_err(|e| e.to_string())?;
                if !pass.valid() {
                    return Err("Invalid terrain brush process".into());
                }
                let duration = pass.cycles;
                (Process::Pass(pass), duration)
            }
        };
        if duration > MAX_CYCLES - timeline.len() {
            return Err(format!("Brush insertion exceeds the {MAX_CYCLES} cycle project limit"));
        }
        let index = brushes.len();
        timeline.splice(
            stroke.at..stroke.at,
            (0..duration).map(|phase| Tick::Stroke { index, phase }),
        );
        brushes.push(Brush {
            id: stroke.id,
            process,
        });
    }
    Ok((brushes, timeline))
}
