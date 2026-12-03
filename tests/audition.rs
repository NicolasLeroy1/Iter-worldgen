use iter_worldgen::{project, protocol};
use serde_json::{json, Value};
use std::io::Cursor;

fn pass(kind: &str, cycles: usize) -> Value {
    json!({"kind":kind,"cycles":cycles,"strength":3,"x":0,"z":0,"radius":48,"bearing":12})
}

fn weather(kind: &str) -> Value {
    json!({"kind":kind,"strength":2,"x":0,"z":8,"radius":80,"bearing":5})
}

fn sample(doc: &Value, cycles: i32) -> Value {
    project::sample(json!({"project":doc,"cycles":cycles})).unwrap()
}

fn document() -> Value {
    let mut tree = pass("giant_tree", 3);
    tree["x"] = json!(-32);
    tree["z"] = json!(-32);
    let mut storm = weather("ash");
    storm["id"] = json!("storm");
    storm["cycle"] = json!(7);
    json!({"recipe":{"model":"workbench","revision":1,"width":17,"height":17,"pitch":8,"variation":31,
            "passes":[pass("vent", 12),pass("fault", 3)], "events":[weather("rain")]},
          "substrate":{"elevation":protocol::floats(&[10.;289])},
          "strokes":[{"id":"grove","at":4,"process":tree},
                     {"id":"shower","at":7,"process":weather("rain")},
                     {"id":"cut-stroke","at":8,"process":{"kind":"excavate","x":0,"z":0,"radius":5,"depth":3,"duration":2}}],
          "events":[{"id":"trench","cycle":2,"duration":4,"kind":"excavate","x":8,"z":0,"radius":6,"depth":4},storm]})
}

#[test]
fn muted_operations_preserve_dates_physical_budgets_and_worker_replay() {
    let doc = document();
    let pointers = [
        "/recipe/passes/0",
        "/recipe/passes/1",
        "/recipe/events/0",
        "/events/0",
        "/events/1",
        "/strokes/0/process",
        "/strokes/1/process",
        "/strokes/2/process",
    ];
    let mut requests = Vec::new();
    let original = sample(&doc, -1);
    for path in pointers {
        let mut muted = doc.clone();
        muted.pointer_mut(path).unwrap()["muted"] = json!(true);
        let full = sample(&muted, -1);
        assert!(
            ["elevation", "rain", "plants", "mobile_ash"]
                .iter()
                .any(|key| full[key] != original[key]),
            "{path} should contribute when enabled"
        );
        assert_eq!(full["cycle"], 21);
        assert_eq!(full["base_cycle"], 15);
        assert_eq!(full["total_cycles"], original["total_cycles"]);
        if path != "/recipe/events/0" {
            let (record, elapsed) = match path {
                "/recipe/passes/0" => (&full["budgets"][0], 12),
                "/recipe/passes/1" => (&full["budgets"][1], 3),
                "/events/0" => (&full["events_applied"][0], 4),
                "/events/1" => (&full["events_applied"][1], 0),
                "/strokes/0/process" => (&full["strokes_applied"][0], 3),
                "/strokes/1/process" => (&full["strokes_applied"][1], 1),
                "/strokes/2/process" => (&full["strokes_applied"][2], 2),
                _ => unreachable!(),
            };
            assert_eq!(record["muted"], true);
            assert_eq!(record["executed_cycles"], 0);
            assert_eq!(record["cycles"], elapsed);
            for (key, value) in record.as_object().unwrap() {
                if key.ends_with("_m3") {
                    assert_eq!(value.as_f64(), Some(0.), "{path} {key}");
                }
            }
        }
        // Repeat across checkpoint boundaries, with both a rewind and an enable edit.
        for (project, cycles) in [(&doc, 21), (&muted, 21), (&muted, 9), (&doc, 21)] {
            requests.push(json!({"project":project,"cycles":cycles}));
        }
    }
    let input = requests
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let mut output = Vec::new();
    project::stream(Cursor::new(input), &mut output).unwrap();
    let output = String::from_utf8(output).unwrap();
    assert_eq!(output.lines().count(), requests.len());
    for (line, request) in output.lines().zip(requests) {
        let expected = json!({"survey": project::sample(request.clone()).unwrap()}).to_string();
        assert!(
            line == expected,
            "stale checkpoint at {}",
            request["cycles"]
        );
    }
}

#[test]
fn remaining_excavation_and_gravity_run_during_a_muted_planting_pass() {
    let mut doc = document();
    doc["strokes"] = json!([]);
    doc["recipe"]["passes"] = json!([pass("giant_tree", 12)]);
    doc["recipe"]["passes"][0]["muted"] = json!(true);
    doc["recipe"]["events"][0]["muted"] = json!(true);
    doc["events"][1]["cycle"] = json!(12);
    // Initial surface water can drain from this raised column into its dry neighbours.
    doc["voxel_bricks"] = json!([{"origin":[-4.,10.,-4.],"extent_m":8.,"octree":12}]);
    let mut reference = doc.clone();
    reference["recipe"]["passes"] = json!([]);
    reference["recipe"]["events"] = json!([]);
    let initial = sample(&doc, 0);
    for cycle in [1, 3, 6, 9, 12] {
        let muted = sample(&doc, cycle);
        let idle = sample(&reference, cycle);
        for field in [
            "elevation",
            "sections",
            "terrain_detail",
            "water",
            "water_detail",
            "rain",
            "plants",
            "mobile_ash",
            "events_applied",
        ] {
            assert_eq!(muted[field], idle[field], "{field} at {cycle}");
        }
        assert_eq!(muted["base_cycle"], cycle);
        assert_eq!(muted["budgets"][0]["cycles"], cycle);
        if cycle == 1 {
            assert_ne!(muted["water"], initial["water"]);
        }
        if cycle == 3 {
            assert!(muted["events_applied"][0]["removed_m3"].as_f64().unwrap() > 0.);
            assert_eq!(muted["sculpt"], idle["sculpt"]);
        }
    }
}

#[test]
fn recipe_and_project_replay_agree_with_muted_passes_and_initial_weather() {
    let mut doc = document();
    let recipe = &mut doc["recipe"];
    recipe["events"][0]["muted"] = json!(true);
    recipe["passes"][1]["muted"] = json!(true);
    for cycles in [0, 5, 12, 13, 15] {
        let survey = protocol::sample(json!({"recipe":recipe,"cycles":cycles})).unwrap();
        let project = sample(&json!({"recipe":recipe}), cycles);
        for (key, value) in survey.as_object().unwrap() {
            assert_eq!(value, &project[key], "{key} at {cycles}");
        }
    }
    for path in [
        "/recipe/events/0",
        "/recipe/passes/0",
        "/events/0",
        "/events/1",
        "/strokes/0/process",
        "/strokes/1/process",
        "/strokes/2/process",
    ] {
        let mut invalid = document();
        invalid.pointer_mut(path).unwrap()["muted"] = json!("false");
        assert!(
            project::validate(invalid).is_err(),
            "Invalid flag accepted for {path}"
        );
    }
}
