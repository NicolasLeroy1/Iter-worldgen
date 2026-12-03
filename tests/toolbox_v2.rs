use base64::{engine::general_purpose::STANDARD as B64, Engine};
use iter_worldgen::grid::Grid;
use iter_worldgen::influence::{compute_derived_field, DerivedField};
use iter_worldgen::project;
use iter_worldgen::recipe::{Kind, Pass, Recipe};
use iter_worldgen::voxel::{self, Window};
use serde_json::{json, Value};

fn unpack_f32(b64: &str) -> Vec<f32> {
    let raw = B64.decode(b64).expect("valid base64");
    raw.chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn project_v2(extra: Value) -> Value {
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
            "substrate": 2,
            "variation": 19,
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
fn spring_dam_and_drain_manage_hydrology_water_table_and_open_rim() {
    let doc = project_v2(json!({
        "total_cycles": 10,
        "influences": [
            {
                "id": "valley-dam",
                "kind": "dam",
                "start_tick": 0,
                "end_tick": 3,
                "x": 0,
                "z": 40,
                "radius": 72,
                "strength": 2.0,
                "bearing": 180,
                "height_m": 8.0
            },
            {
                "id": "headwater-spring",
                "kind": "spring",
                "start_tick": 1,
                "end_tick": 7,
                "x": 0,
                "z": -40,
                "radius": 48,
                "strength": 2.0,
                "evaporation": 0.05
            },
            {
                "id": "basin-drain",
                "kind": "drain",
                "start_tick": 7,
                "end_tick": 10,
                "x": 0,
                "z": 0,
                "radius": 0,
                "strength": 1.2,
                "evaporation": 0.35
            }
        ]
    }));
    let mid = project::sample(json!({"project": doc, "cycles": 6})).unwrap();
    let water_mid = unpack_f32(mid["water"].as_str().unwrap());
    let wt_mid = unpack_f32(mid["water_table"].as_str().unwrap());
    assert!(water_mid.iter().sum::<f32>() > 0.5);
    assert!(wt_mid.iter().any(|&v| v > 0.1));
    // Dam registers a masonry wall structure crest.
    let structs = mid["settlements"]["structures"].as_array().unwrap();
    assert!(structs.iter().any(|s| s["kind"] == "wall"));
    // Rim column exits open at the chart boundary.
    assert_eq!(water_mid[0], 0.0);

    let end = project::sample(json!({"project": doc, "cycles": 10})).unwrap();
    let water_end = unpack_f32(end["water"].as_str().unwrap());
    assert!(water_end.iter().sum::<f32>() < water_mid.iter().sum::<f32>());
}

#[test]
fn stratified_mesa_starter_weather_snow_glacier_and_wildfire() {
    let mut doc = project_v2(json!({
        "total_cycles": 12,
        "influences": [
            {
                "id": "mesa-weather",
                "kind": "weather",
                "start_tick": 0,
                "end_tick": 4,
                "x": 0,
                "z": 0,
                "radius": 200,
                "strength": 2.0
            },
            {
                "id": "high-snow",
                "kind": "snow",
                "start_tick": 0,
                "end_tick": 6,
                "x": 0,
                "z": 0,
                "radius": 0,
                "strength": 2.0,
                "snowline_m": 25.0
            },
            {
                "id": "ice-glacier",
                "kind": "glacier",
                "start_tick": 4,
                "end_tick": 8,
                "x": 0,
                "z": 0,
                "radius": 180,
                "strength": 1.6,
                "snowline_m": 25.0
            },
            {
                "id": "plain-herbs",
                "kind": "herbs",
                "start_tick": 2,
                "end_tick": 6,
                "x": 96,
                "z": 0,
                "radius": 80,
                "strength": 2.0,
                "flowering": true
            },
            {
                "id": "brush-fire",
                "kind": "wildfire",
                "start_tick": 7,
                "end_tick": 10,
                "x": 96,
                "z": 0,
                "radius": 64,
                "strength": 2.0,
                "bearing": 90
            }
        ]
    }));
    doc["recipe"]["substrate"] = json!(4);
    doc["recipe"]["sea_level"] = Value::Null;

    let survey = project::sample(json!({"project": doc, "cycles": 6})).unwrap();
    assert!(survey.get("strata_sections").is_some(), "mesa emits stratigraphic horizons");
    let snow = unpack_f32(survey["snow"].as_str().unwrap());
    assert!(snow.iter().any(|&s| s > 0.2), "snow accumulates above snowline");

    let after_fire = project::sample(json!({"project": doc, "cycles": 10})).unwrap();
    let ash = unpack_f32(after_fire["mobile_ash"].as_str().unwrap());
    assert!(ash.iter().any(|&a| a > 0.01), "wildfire deposits ash stratum");
    let fire_rep = after_fire["influence_reports"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "brush-fire")
        .unwrap();
    assert!(fire_rep["report"]["burned_m2"].as_f64().unwrap() > 0.0);
}

#[test]
fn storm_surge_seismic_quarry_wall_and_scatter_produce_features() {
    let mut doc = project_v2(json!({
        "total_cycles": 8,
        "influences": [
            {
                "id": "shore-wall",
                "kind": "wall",
                "start_tick": 0,
                "end_tick": 2,
                "x": -60,
                "z": 72,
                "radius": 44,
                "strength": 2.0,
                "height_m": 4.0
            },
            {
                "id": "surge-1",
                "kind": "storm_surge",
                "start_tick": 1,
                "end_tick": 4,
                "x": 0,
                "z": 0,
                "radius": 140,
                "strength": 1.6,
                "bearing": 90
            },
            {
                "id": "quake-1",
                "kind": "seismic_fatigue",
                "start_tick": 0,
                "end_tick": 3,
                "x": 60,
                "z": -40,
                "radius": 80,
                "strength": 1.8
            },
            {
                "id": "quarry-1",
                "kind": "quarry",
                "start_tick": 2,
                "end_tick": 5,
                "x": 70,
                "z": 60,
                "radius": 48,
                "strength": 2.0,
                "depth": 6.0,
                "bearing": 180
            },
            {
                "id": "scatter-all",
                "kind": "scatter",
                "start_tick": 5,
                "end_tick": 8,
                "x": 0,
                "z": 0,
                "radius": 180,
                "strength": 2.0,
                "prop_kind": "auto"
            }
        ]
    }));
    doc["recipe"]["substrate"] = json!(1);

    let survey = project::sample(json!({"project": doc, "cycles": -1})).unwrap();
    let props = survey["props"].as_array().expect("scatter populates props");
    assert!(!props.is_empty());
    let structs = survey["settlements"]["structures"].as_array().unwrap();
    assert!(structs.iter().any(|s| s["kind"] == "wall"));
}

#[test]
fn flat_starter_three_and_parallel_voxel_sampling_are_deterministic() {
    let recipe: Recipe = serde_json::from_value(json!({
        "model": "workbench",
        "revision": 2,
        "variation": 42,
        "substrate": 3,
        "width": 33,
        "height": 33,
        "pitch": 8.0
    }))
    .unwrap();
    let mut g = Grid::new(&recipe);
    assert!(g.bed.iter().all(|&h| h == 0.0));
    g.snow[0] = 1.5;
    g.water_table[0] = 0.7;

    let ins = compute_derived_field(&g, DerivedField::Insolation);
    let snow = compute_derived_field(&g, DerivedField::SnowDepth);
    let wet = compute_derived_field(&g, DerivedField::Wetness);
    assert!(ins.iter().all(|&v| (0.0..=1.0).contains(&v)));
    assert_eq!(snow[0], 1.5);
    assert!(wet[0] >= 0.7);

    let win = Window {
        origin: [-40.0, -8.0, -40.0],
        size: [32, 16, 32],
        pitch: 2.5,
    };
    let a = voxel::sample(&g, win).unwrap();
    let b = voxel::sample(&g, win).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.len(), 32 * 16 * 32);

    // Ensure Pass still builds cleanly for basic Kind regression
    let pass = Pass::new(Kind::Talus, 1, 1.0, 0, 0, 40, 0);
    assert!(pass.valid());
}
