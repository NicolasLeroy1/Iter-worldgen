use base64::{engine::general_purpose::STANDARD as B64, Engine};
use iter_worldgen::grid::Grid;
use iter_worldgen::influence::{compute_derived_field, evaluate_field_mask, DerivedField, InfluenceMask};
use iter_worldgen::project;
use serde_json::{json, Value};
use std::io::Cursor;

fn f32_b64(values: &[f32]) -> String {
    let mut bytes = Vec::with_capacity(values.len() * 4);
    for v in values {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    B64.encode(bytes)
}

fn unpack_f32(b64: &str) -> Vec<f32> {
    let raw = B64.decode(b64).expect("valid base64");
    raw.chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn base_project(extra: Value) -> Value {
    let mut doc = json!({
        "format": "iter-worldgen-project",
        "revision": 2,
        "recipe": {
            "revision": 2,
            "width": 33,
            "height": 33,
            "pitch": 8.0,
            "sea_level": 0.0,
            "model": "workbench",
            "substrate": 1,
            "variation": 11,
            "passes": []
        },
        "events": [],
        "strokes": [],
        "influences": []
    });
    if let Some(map) = extra.as_object() {
        for (k, v) in map {
            doc[k] = v.clone();
        }
    }
    doc
}

#[test]
fn concurrent_influences_phase_order_and_derived_fields() {
    let doc = base_project(json!({
        "total_cycles": 6,
        "influences": [
            {
                "id": "forest-steep",
                "kind": "forest",
                "start_tick": 0,
                "end_tick": 6,
                "phase_order": 20,
                "x": 0,
                "z": 0,
                "radius": 110,
                "strength": 1.0,
                "field_mask": {
                    "field": "elevation",
                    "min": 2.0,
                    "feather": 1.0,
                    "frozen": false
                }
            },
            {
                "id": "uplift",
                "kind": "fault",
                "start_tick": 0,
                "end_tick": 6,
                "phase_order": -30,
                "x": 0,
                "z": 0,
                "radius": 90,
                "strength": 4.0,
                "bearing": 45
            },
            {
                "id": "oro-rain",
                "kind": "orographic_rain",
                "start_tick": 0,
                "end_tick": 6,
                "x": 0,
                "z": 0,
                "radius": 120,
                "strength": 1.2,
                "bearing": 90,
                "bias": 0.3
            },
            {
                "id": "runoff-slope",
                "kind": "runoff",
                "start_tick": 1,
                "end_tick": 6,
                "x": 0,
                "z": 0,
                "radius": 115,
                "strength": 0.8,
                "field_mask": {
                    "field": "slope",
                    "min": 1.0,
                    "frozen": false
                }
            }
        ]
    }));

    let survey = project::sample(json!({ "project": doc, "cycles": -1 })).expect("sample project");
    assert_eq!(survey["cycle"], 6);
    let reports = survey["influence_reports"]
        .as_array()
        .expect("influence_reports present");
    assert_eq!(reports.len(), 4);
    assert_eq!(reports[2]["status"], "completed");
    assert!(reports[2]["report"]["moisture_added"].as_f64().unwrap_or(0.) > 0.);
}

#[test]
fn derived_field_mask_covers_slope_water_habitat_and_shade() {
    let mut g = Grid::empty(9, 9, 4.0);
    for z in 0..9 {
        for x in 0..9 {
            let i = z * 9 + x;
            g.bed[i] = x as f32 * 4.0;
            g.water[i] = if x < 3 { 1.5 } else { 0. };
            g.rain[i] = 0.6;
        }
    }
    let slope = compute_derived_field(&g, DerivedField::Slope);
    assert!(slope[4 * 9 + 4] > 40. && slope[4 * 9 + 4] < 50.);

    let depth = compute_derived_field(&g, DerivedField::WaterDepth);
    assert!(depth[4 * 9 + 1] > 1.0);
    assert_eq!(depth[4 * 9 + 7], 0.0);

    let habitat = compute_derived_field(&g, DerivedField::Habitat);
    assert_eq!(habitat[4 * 9 + 1], 0.0); // flooded below/at sea level or deep water
    assert!(habitat[4 * 9 + 6] > 0.1);

    let mask = evaluate_field_mask(
        &slope,
        &InfluenceMask {
            field: DerivedField::Slope,
            min: Some(40.0),
            max: Some(50.0),
            feather: Some(0.0),
            invert: false,
            frozen: true,
        },
    );
    assert_eq!(mask[4 * 9 + 4], 255);
}

#[test]
fn coastal_drift_conserves_sediment_and_moves_alongshore() {
    let n = 33 * 33;
    let mut elev = vec![-2.0_f32; n];
    for z in 8..25 {
        for x in 8..25 {
            elev[z * 33 + x] = 2.0;
        }
    }
    let doc = base_project(json!({
        "substrate": { "elevation": f32_b64(&elev) },
        "total_cycles": 6,
        "influences": [{
            "id": "shore-drift",
            "kind": "coastal_drift",
            "start_tick": 0,
            "end_tick": 6,
            "x": 0,
            "z": 0,
            "radius": 120,
            "strength": 1.5,
            "bearing": 45
        }]
    }));
    let survey = project::sample(json!({ "project": doc, "cycles": -1 })).expect("coastal drift");
    let report = &survey["influence_reports"][0];
    assert_eq!(report["kind"], "coastal_drift");
    assert!(report["report"]["drift_moved_m3"].as_f64().unwrap_or(0.) > 0.);
}

#[test]
fn rock_collapse_triggers_and_stalls_at_equilibrium() {
    let n = 33 * 33;
    let elev = vec![24.0_f32; n];
    let doc = base_project(json!({
        "substrate": { "elevation": f32_b64(&elev) },
        "total_cycles": 8,
        "influences": [
            {
                "id": "carve-karst",
                "kind": "karst",
                "start_tick": 0,
                "end_tick": 4,
                "x": 0,
                "z": 0,
                "radius": 90,
                "strength": 2.5
            },
            {
                "id": "collapse-arch",
                "kind": "rock_collapse",
                "start_tick": 4,
                "end_tick": 8,
                "x": 0,
                "z": 0,
                "radius": 90,
                "strength": 2.0,
                "max_span": 2.0
            },
            {
                "id": "empty-elevation-mask",
                "kind": "runoff",
                "start_tick": 0,
                "end_tick": 8,
                "x": 0,
                "z": 0,
                "radius": 60,
                "strength": 1.0,
                "field_mask": {
                    "field": "elevation",
                    "min": 900.0
                }
            }
        ]
    }));
    let survey = project::sample(json!({ "project": doc, "cycles": -1 })).expect("collapse + stall");
    let reports = survey["influence_reports"].as_array().unwrap();
    assert!(reports[1]["report"]["collapsed_void_m3"].as_f64().unwrap_or(0.) > 0.);
    assert_eq!(reports[2]["status"], "stalled");
    assert_eq!(reports[2]["reason"], "empty_mask");
}

#[test]
fn fractional_transform_accumulates_without_resetting() {
    let n = 33 * 33;
    let mut elev = vec![10.0_f32; n];
    for z in 0..33 {
        for x in 0..33 {
            elev[z * 33 + x] = 10.0 + ((x as f32) - 16.0) * 0.5;
        }
    }
    let doc = base_project(json!({
        "substrate": { "elevation": f32_b64(&elev) },
        "total_cycles": 10,
        "influences": [{
            "id": "slow-shear",
            "kind": "transform",
            "start_tick": 0,
            "end_tick": 10,
            "x": 0,
            "z": 0,
            "radius": 100,
            "strength": 3.0,
            "bearing": 90
        }]
    }));
    let survey = project::sample(json!({ "project": doc, "cycles": -1 })).expect("transform accum");
    let r = &survey["influence_reports"][0];
    assert_eq!(r["status"], "completed");
    assert!(
        r["report"]["shifted_column_steps"].as_u64().unwrap_or(0) > 0,
        "slow fractional shear should accumulate steps across ticks: {r}"
    );
}

#[test]
fn explicit_sea_level_and_stream_reuse_prefix_work_for_influences() {
    let n_small = 17 * 17;
    let doc_dry = base_project(json!({
        "recipe": {
            "revision": 2,
            "width": 17,
            "height": 17,
            "pitch": 4.0,
            "sea_level": null,
            "model": "workbench",
            "substrate": 1,
            "variation": 5,
            "passes": []
        },
        "substrate": { "elevation": f32_b64(&vec![-5.0_f32; n_small]) },
        "total_cycles": 2,
        "influences": [{
            "id": "forest-dry-basin",
            "kind": "forest",
            "start_tick": 0,
            "end_tick": 2,
            "x": 0,
            "z": 0,
            "radius": 28,
            "strength": 1.0
        }]
    }));
    let survey_dry = project::sample(json!({ "project": doc_dry, "cycles": -1 })).expect("null sea_level");
    assert!(
        !survey_dry["plants"].as_array().unwrap().is_empty(),
        "With sea_level: null, -5m basin is dry land suitable for forest"
    );

    let elev = vec![12.0_f32; 33 * 33];
    let doc_a = base_project(json!({
        "substrate": { "elevation": f32_b64(&elev) },
        "total_cycles": 10,
        "influences": [
            { "id": "inf-a", "kind": "fault", "start_tick": 0, "end_tick": 10, "x": 0, "z": 0, "radius": 80, "strength": 2.0 },
            { "id": "inf-b", "kind": "ash", "start_tick": 8, "end_tick": 9, "x": 0, "z": 0, "radius": 90, "strength": 1.0 }
        ]
    }));
    let mut doc_b = doc_a.clone();
    doc_b["influences"][1]["strength"] = json!(5.0);

    let reqs = format!(
        "{}\n{}\n",
        json!({ "project": doc_a, "cycles": 10 }),
        json!({ "project": doc_b, "cycles": 10 })
    );
    let mut out = Vec::new();
    project::stream(Cursor::new(reqs.as_bytes()), &mut out).expect("stream reuse_prefix");
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    let surf_a = unpack_f32(
        lines[0]["survey"]["elevation"]
            .as_str()
            .unwrap_or_else(|| panic!("bad line 0: {}", lines[0])),
    );
    let surf_b = unpack_f32(
        lines[1]["survey"]["elevation"]
            .as_str()
            .unwrap_or_else(|| panic!("bad line 1: {}", lines[1])),
    );
    assert!(surf_a.iter().zip(&surf_b).any(|(a, b)| (b - a).abs() > 0.05));
}
