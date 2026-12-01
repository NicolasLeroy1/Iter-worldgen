use base64::{engine::general_purpose::STANDARD, Engine};
use iter_worldgen::{project, protocol};
use serde_json::{json, Value};
use std::io::Cursor;

fn recipe() -> Value {
    json!({
        "model":"workbench", "revision":1, "variation":83, "substrate":2,
        "width":17, "height":17, "pitch":8, "passes":[],
    })
}

fn sample(document: &Value, cycles: i32) -> Value {
    project::sample(json!({"project": document, "cycles": cycles})).unwrap()
}

#[test]
fn project_keeps_the_legacy_recipe_surface_and_budgets() {
    let mut recipe = recipe();
    recipe["events"] = json!([
        {"kind":"ash","x":0,"z":24,"radius":80,"strength":3,"bearing":30},
        {"kind":"rain","x":0,"z":8,"radius":80,"strength":3,"bearing":50},
        {"kind":"ash","x":8,"z":12,"radius":80,"strength":3,"bearing":310}
    ]);
    recipe["passes"] = json!([
        {"kind":"vent","cycles":7,"strength":3,"x":0,"z":0,"radius":80,"bearing":12},
        {"kind":"fault","cycles":4,"strength":2,"x":0,"z":0,"radius":60,"bearing":45},
        {"kind":"resonance","cycles":3,"strength":2,"x":0,"z":0,"radius":80,"bearing":45},
        {"kind":"flood","cycles":5,"strength":2,"x":0,"z":0,"radius":50,"bearing":0}
    ]);
    for model in ["workbench", "massif"] {
        recipe["model"] = json!(model);
        for cycles in [0, 3, 10, 12, 17, -1] {
            let legacy = protocol::sample(json!({"recipe":recipe, "cycles":cycles})).unwrap();
            let project = sample(&json!({"recipe":recipe}), cycles);
            for (field, legacy) in legacy.as_object().unwrap() {
                assert_eq!(
                    &project[field], legacy,
                    "{model}, cycle {cycles}, field {field}"
                );
            }
        }
    }
}

#[test]
fn progressive_excavation_obeys_masks_and_reports_spoil() {
    let width = 17;
    let center = 8 * width + 8;
    let start = center - 4;
    let end = center + 4;
    let mut protection = vec![0; width * width];
    protection[center] = 255;
    let mut influence = vec![255; width * width];
    influence[end] = 128;
    let document = json!({
        "recipe":recipe(),
        "substrate":{"elevation":protocol::floats(&[10.; 289]),"origin":[-68,-68]},
        "masks":{"protection":STANDARD.encode(protection),"influence":STANDARD.encode(influence)},
        "events":[{"id":"trench","kind":"excavate","cycle":0,"duration":4,
            "path":[[-32,0],[32,0]],"radius":9,"depth":4}]
    });
    let before = sample(&document, 0);
    assert_eq!(before["origin"], json!([-68.0, -68.0]));
    assert_eq!(before["events_applied"], json!([]));
    let early = sample(&document, 1);
    let heights = protocol::unpack(early["elevation"].as_str().unwrap(), 289).unwrap();
    assert_eq!(heights[start], 6.);
    assert_eq!(heights[end], 10.);
    assert_eq!(early["events_applied"][0]["executed_cycles"], 1);
    let full = sample(&document, -1);
    let heights = protocol::unpack(full["elevation"].as_str().unwrap(), 289).unwrap();
    assert_eq!(heights[center], 10.);
    assert!((heights[end] - (10. - 4. * 128. / 255.)).abs() < 1e-5);
    assert_eq!(full["total_cycles"], 4);
    let spoil = &full["events_applied"][0];
    assert!(spoil["rock_m3"].as_f64().unwrap() > 0.);
    assert_eq!(spoil["removed_m3"], spoil["exported_m3"]);
    assert!(spoil["balance_m3"].as_f64().unwrap().abs() < 0.1);
}

#[test]
fn persistent_worker_reuses_phase_and_accounts_for_boundary_weather() {
    let mut recipe = recipe();
    recipe["passes"] = json!([
        {"kind":"fault","cycles":14,"strength":3,"x":0,"z":0,"radius":80,"bearing":12},
        {"kind":"runoff","cycles":4,"strength":1,"x":0,"z":0,"radius":0,"bearing":0}
    ]);
    let document = json!({"recipe":recipe,"events":[
        {"id":"initial-rain","kind":"rain","cycle":0,"x":0,"z":16,"radius":80,"strength":3,"bearing":30},
        {"id":"deposit","kind":"ash","cycle":8,"x":0,"z":16,"radius":80,"strength":3,"bearing":30},
        {"id":"final-rain","kind":"rain","cycle":18,"x":0,"z":16,"radius":80,"strength":3,"bearing":30}
    ]});
    let mut edited = document.clone();
    edited["recipe"]["passes"][1]["strength"] = json!(2);
    edited["events"][2]["strength"] = json!(5);
    let queries = [
        (&document, 0),
        (&document, 7),
        (&document, 8),
        (&document, 18),
        (&document, 10),
        (&edited, 18),
        (&edited, 14),
        (&edited, 8),
    ];
    let input = queries
        .iter()
        .map(|(doc, cycles)| json!({"project":doc,"cycles":cycles}).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let mut output = Vec::new();
    project::stream(Cursor::new(input), &mut output).unwrap();
    let output = String::from_utf8(output).unwrap();
    let lines: Vec<_> = output.lines().collect();
    assert_eq!(lines.len(), queries.len());
    for ((document, cycle), line) in queries.into_iter().zip(&lines) {
        let expected = json!({"survey":sample(document, cycle)}).to_string();
        assert!(
            *line == expected,
            "persistent wire output differs at cycle {cycle}"
        );
    }
    let actual: Vec<Value> = lines
        .into_iter()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["survey"].clone())
        .collect();
    assert_eq!(actual[0]["events_applied"][0]["id"], "initial-rain");
    assert_eq!(actual[1]["events_applied"].as_array().unwrap().len(), 1);
    assert_eq!(actual[2]["events_applied"][1]["id"], "deposit");
    assert!(
        actual[2]["events_applied"][1]["balance_m3"]
            .as_f64()
            .unwrap()
            .abs()
            < 0.1
    );
    assert_eq!(actual[3]["events_applied"][2]["id"], "final-rain");
    assert!(
        actual[3]["budgets"][0]["balance_m3"]
            .as_f64()
            .unwrap()
            .abs()
            < 0.1
    );
}

#[test]
fn invalid_projects_are_rejected_without_breaking_the_worker() {
    let valid = json!({"recipe":recipe()});
    let mut wrong_mask = valid.clone();
    wrong_mask["masks"]["influence"] = json!("AQID");
    assert!(project::sample(wrong_mask)
        .unwrap_err()
        .contains("mask length"));
    let mut wrong_cycle = valid.clone();
    wrong_cycle["events"] = json!([{ "id":"late", "kind":"rain", "cycle":129,
        "x":0, "z":0, "radius":80, "strength":1,"bearing":0 }]);
    assert!(project::sample(wrong_cycle.clone())
        .unwrap_err()
        .contains("past cycle"));
    let input = format!(
        "{}\n{}\n",
        json!({"project":wrong_cycle}),
        json!({"project":valid})
    );
    let mut output = Vec::new();
    project::stream(Cursor::new(input), &mut output).unwrap();
    let output = String::from_utf8(output).unwrap();
    let lines: Vec<Value> = output
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(lines[0]["error"].is_string());
    assert_eq!(lines[1]["survey"]["cycle"], 0);
}

#[test]
fn protected_terrain_is_fixed_but_water_can_cross_it() {
    let mut recipe = recipe();
    recipe["passes"] = json!([
        {"kind":"flood","cycles":16,"strength":4,"x":-48,"z":0,"radius":40,"bearing":0},
        {"kind":"fault","cycles":1,"strength":4,"x":-8,"z":0,"radius":60,"bearing":0}
    ]);
    let width = 17;
    let mut protection = vec![0; width * width];
    for row in protection.chunks_mut(width) {
        row[8] = 255;
    }
    let document = json!({
        "recipe":recipe,
        "substrate":{"elevation":protocol::floats(&[10.; 289])},
        "masks":{"protection":STANDARD.encode(protection)},
        "events":[{"id":"late-rain","kind":"rain","cycle":24,"x":0,"z":16,"radius":80,"strength":3,"bearing":30}]
    });
    let flood = sample(&document, 16);
    let water = protocol::unpack(flood["water"].as_str().unwrap(), 289).unwrap();
    assert!(water[8 * width + 8] > 0.);
    assert!(water[8 * width + 9] > 0.);
    assert!(
        flood["budgets"][0]["water_balance_m3"]
            .as_f64()
            .unwrap()
            .abs()
            < 0.1
    );
    let late = sample(&document, -1);
    let heights = protocol::unpack(late["elevation"].as_str().unwrap(), 289).unwrap();
    assert!(heights.chunks(width).all(|row| row[8] == 10.));
    assert_eq!(late["cycle"], 24);
    assert_eq!(late["events_applied"][0]["id"], "late-rain");
}

fn brush_pass(kind: &str, cycles: usize) -> Value {
    json!({"kind":kind,"cycles":cycles,"strength":3,"x":0,"z":0,"radius":80,"bearing":24})
}

#[test]
fn brush_at_the_end_runs_the_same_solver_as_a_prepared_recipe() {
    let a = brush_pass("vent", 6);
    let b = brush_pass("runoff", 3);
    let mut recipe = recipe();
    recipe["passes"] = json!([a, b]);
    let batch = sample(&json!({"recipe":recipe}), -1);
    recipe["passes"] = json!([]);
    let edited = json!({"recipe":recipe, "strokes":[
        {"id":"lava","at":0,"process":a}, {"id":"rain-runoff","at":6,"process":b}
    ]});
    let result = sample(&edited, -1);
    for field in [
        "elevation",
        "sections",
        "sculpt",
        "water",
        "rain",
        "cover",
        "mobile_ash",
    ] {
        assert_eq!(batch[field], result[field], "{field}");
    }
    for (i, id) in ["lava", "rain-runoff"].iter().enumerate() {
        let mut expected = batch["budgets"][i].clone();
        expected["id"] = json!(id);
        assert_eq!(result["strokes_applied"][i], expected);
    }
    assert_eq!(result["base_cycle"], 0);
    assert_eq!(result["total_cycles"], 9);
}

#[test]
fn an_inserted_stroke_pauses_weather_excavation_and_other_strokes() {
    let mut recipe = recipe();
    recipe["passes"] = json!([brush_pass("fault", 8)]);
    let base = json!({"recipe":recipe,"events":[
        {"id":"digger","cycle":0,"kind":"excavate","radius":12,"depth":8,"duration":8},
        {"id":"fall","cycle":3,"kind":"ash","x":0,"z":0,"bearing":45,"radius":80,"strength":1}
    ]});
    let mut edited = base.clone();
    edited["strokes"] = json!([
        {"id":"vent","at":3,"process":brush_pass("vent", 5)},
        {"id":"shower","at":4,"process":{"kind":"rain","x":32768,"z":32768,"bearing":0,"radius":80,"strength":1}}
    ]);
    let before = sample(&base, 3);
    let at = sample(&edited, 3);
    assert_eq!(at["elevation"], before["elevation"]);
    assert_eq!(at["events_applied"], before["events_applied"]);
    assert_eq!(at["events_applied"][1]["id"], "fall");
    assert_eq!(at["strokes_applied"], json!([]));
    let after_one = sample(&edited, 4);
    let after_shower = sample(&edited, 5);
    assert_eq!(after_shower["base_cycle"], 3);
    assert_eq!(after_shower["elevation"], after_one["elevation"]);
    assert_eq!(after_shower["strokes_applied"][0]["cycles"], 1);
    assert_eq!(after_shower["strokes_applied"][1]["id"], "shower");
    let completed = sample(&edited, 9);
    assert_eq!(completed["base_cycle"], 3);
    assert_eq!(completed["events_applied"], before["events_applied"]);
    assert_eq!(completed["strokes_applied"][0]["cycles"], 5);
    let final_state = sample(&edited, -1);
    assert_eq!(final_state["total_cycles"], 14);
    assert_eq!(final_state["base_cycle"], 8);
    assert_eq!(final_state["budgets"][0]["cycles"], 8);
    assert!(
        final_state["budgets"][0]["balance_m3"]
            .as_f64()
            .unwrap()
            .abs()
            < 0.1
    );
    let mut uninterrupted = edited.clone();
    uninterrupted["strokes"].as_array_mut().unwrap().pop();
    let control = sample(&uninterrupted, -1);
    assert_eq!(control["elevation"], final_state["elevation"]);
    assert_eq!(control["sections"], final_state["sections"]);
}

#[test]
fn interleaved_brush_scrubs_edits_and_replay_match_a_fresh_worker() {
    let mut recipe = recipe();
    recipe["passes"] = json!([brush_pass("fault", 14)]);
    let mut edited = json!({"recipe":recipe,"strokes":[
        {"id":"first","at":5,"process":brush_pass("flood", 9)},
        {"id":"dig","at":7,"process":{"kind":"excavate","x":5,"z":5,"radius":20,"depth":5,"duration":4}},
        {"id":"ash","at":8,"process":{"kind":"ash","x":0,"z":0,"bearing":0,"radius":90,"strength":3}}
    ]});
    let original = edited.clone();
    edited["strokes"][1]["process"]["depth"] = json!(8);
    let queries = [
        (&original, 0),
        (&original, 5),
        (&original, 16),
        (&original, 8),
        (&original, -1),
        (&edited, 21),
        (&edited, 9),
        (&edited, -1),
    ];
    let requests = queries
        .iter()
        .map(|(project, cycles)| json!({"project":project,"cycles":cycles}).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let mut output = Vec::new();
    project::stream(Cursor::new(requests), &mut output).unwrap();
    let output = String::from_utf8(output).unwrap();
    for ((project, cycle), line) in queries.into_iter().zip(output.lines()) {
        assert_eq!(json!({"survey":sample(project,cycle)}).to_string(), line);
    }
}

#[test]
fn stroke_bounds_apply_to_the_evolving_timeline() {
    let entry = json!({"id":"brush","at":1,"process":brush_pass("fault", 4)});
    let recipe = recipe();
    assert!(project::sample(json!({"recipe":recipe,"strokes":[entry]})).is_err());
    let mut valid = entry.clone();
    valid["at"] = json!(0);
    assert!(project::sample(json!({"recipe":recipe,"strokes":[valid,entry]})).is_err());
    let too_many = (0..33)
        .map(|id| json!({"id":id.to_string(),"at":0,"process":brush_pass("fault",1)}))
        .collect::<Vec<_>>();
    assert!(project::sample(json!({"recipe":recipe,"strokes":too_many})).is_err());
    let too_long = (0..3)
        .map(|id| json!({"id":id.to_string(),"at":0,"process":brush_pass("fault",48)}))
        .collect::<Vec<_>>();
    assert!(project::sample(json!({"recipe":recipe,"strokes":too_long})).is_err());
}

#[test]
fn interrupted_strike_slip_counts_every_shifted_column_step() {
    let mut recipe = recipe();
    recipe["width"] = json!(41);
    recipe["height"] = json!(41);
    recipe["pitch"] = json!(4);
    let mut transform = brush_pass("transform", 12);
    transform["bearing"] = json!(90);
    transform["strength"] = json!(4);
    recipe["passes"] = json!([transform]);
    let regular = json!({"recipe":recipe});
    let early = sample(&regular, 2);
    let full = sample(&regular, -1);
    let mut paused = regular.clone();
    paused["strokes"] = json!([{"id":"distant-rain","at":2,"process":{
        "kind":"rain","x":32768,"z":32768,"bearing":0,"radius":80,"strength":1}}]);
    let resumed = sample(&paused, -1);
    let shifted = |survey: &Value| {
        survey["budgets"][0]["shifted_column_steps"]
            .as_u64()
            .unwrap()
    };
    assert!(shifted(&early) > 0 && shifted(&early) < shifted(&full));
    assert_eq!(shifted(&resumed), shifted(&full));
    assert_eq!(resumed["elevation"], full["elevation"]);
}
