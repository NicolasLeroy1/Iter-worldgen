use base64::{engine::general_purpose::STANDARD, Engine};
use iter_worldgen::{project, protocol, voxel::Window};
use serde_json::{json, Value};
use std::io::Cursor;

const SIZE: usize = 81;

fn process(kind: &str, x: i32, z: i32, cycles: usize) -> Value {
    json!({"kind":kind,"cycles":cycles,"strength":4,"x":x,"z":z,"radius":220,"bearing":90})
}

fn project_with(passes: Vec<Value>, river: bool) -> Value {
    let heights: Vec<_> = (0..SIZE * SIZE)
        .map(|i| {
            let x = (i % SIZE) as i32 * 4 - 160;
            if river && x.abs() <= 12 {
                -3.
            } else {
                3.
            }
        })
        .collect();
    json!({"recipe":{"model":"workbench","revision":1,"variation":41,"substrate":2,
            "width":SIZE,"height":SIZE,"pitch":4,"passes":passes},
           "substrate":{"elevation":protocol::floats(&heights)}})
}

fn snapshot(doc: &Value, cycles: i32) -> Value {
    project::sample(json!({"project":doc,"cycles":cycles})).unwrap()
}

fn buildings(survey: &Value) -> &[Value] {
    survey["settlements"]["structures"].as_array().unwrap()
}

fn number(o: &Value, field: &str) -> f64 {
    o[field].as_f64().unwrap()
}

#[test]
fn repeated_town_growth_infills_existing_lanes_and_seeks_to_the_same_buildings() {
    let town = process("town", 0, 0, 28);
    let doc = project_with(vec![town.clone(), town], false);
    let cycles = [1, 28, 56, 9, 56];
    let input = cycles
        .map(|cycles| json!({"project":doc,"cycles":cycles}).to_string())
        .join("\n");
    let mut output = Vec::new();
    project::stream(Cursor::new(input), &mut output).unwrap();
    let frames: Vec<_> = std::str::from_utf8(&output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["survey"].clone())
        .collect();
    assert_eq!(buildings(&frames[0]).len(), 1);
    assert_eq!(buildings(&frames[0])[0]["stage"], 0);
    let middle = buildings(&frames[1]);
    let final_lots = buildings(&frames[2]);
    assert!(final_lots.len() > middle.len() + 15);
    for (old, new) in middle.iter().zip(final_lots) {
        assert_eq!(old["id"], new["id"]);
        assert_eq!(old["x"], new["x"]);
        assert_eq!(old["z"], new["z"]);
        assert!(number(new, "stage") >= number(old, "stage"));
    }
    let routes = frames[2]["settlements"]["routes"].as_array().unwrap();
    assert!(
        final_lots.len() > routes.len() + 8,
        "parcels should share street frontage"
    );
    assert!(final_lots
        .iter()
        .any(|b| b["kind"] == "townhouse" && b["stage"] == 2));
    assert_eq!(frames[2], frames[4]);
    let fresh = snapshot(&doc, 9);
    for (field, value) in fresh.as_object().unwrap() {
        let wire: Value = serde_json::from_slice(&serde_json::to_vec(value).unwrap()).unwrap();
        assert!(
            frames[3][field] == wire,
            "fresh and resumed differ in {field}"
        );
    }
}

#[test]
fn route_spans_a_channel_and_harbour_reaches_navigable_water() {
    let doc = project_with(
        vec![
            process("town", -62, 0, 9),
            process("road", 65, 0, 7),
            process("port", 47, -30, 18),
        ],
        true,
    );
    let survey = snapshot(&doc, -1);
    let routes: Vec<_> = survey["settlements"]["routes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["id"].as_str().unwrap().starts_with("road/65/0/"))
        .collect();
    let index = routes.iter().position(|r| r["kind"] == "bridge").unwrap();
    let points = routes[index]["points"].as_array().unwrap();
    assert!(points[0][0].as_f64().unwrap() < -12.);
    assert!(points[2][0].as_f64().unwrap() > 12.);
    assert!(points[1][0].as_f64().unwrap().abs() <= 12.);
    assert_eq!(points[0][1], points[2][1]);
    assert_eq!(
        routes[index - 1]["points"]
            .as_array()
            .unwrap()
            .last()
            .unwrap(),
        &points[0]
    );
    assert_eq!(routes[index + 1]["points"][0], points[2]);
    let pier = buildings(&survey)
        .iter()
        .find(|b| b["kind"] == "pier")
        .unwrap();
    let extent = number(pier, "bearing").to_radians().sin() * number(pier, "length_m") / 2.;
    assert!((number(pier, "x") + extent).abs() <= 12.);
    assert!(number(pier, "x") - extent > 12.);
    assert_eq!(pier["stage"], 2);
    assert!(buildings(&survey).iter().any(|s| s["kind"] == "fishery"));
    assert!(buildings(&survey).iter().any(|s| s["kind"] == "storehouse"));
}

#[test]
fn protected_corridors_dry_ports_and_zero_influence_reject_construction() {
    let mut doc = project_with(
        vec![process("town", -72, 0, 8), process("road", 64, 0, 8)],
        true,
    );
    let mask: Vec<u8> = (0..SIZE * SIZE)
        .map(|i| if matches!(i % SIZE, 45 | 46) { 255 } else { 0 })
        .collect();
    doc["masks"] = json!({"protection":STANDARD.encode(mask)});
    let survey = snapshot(&doc, -1);
    assert_eq!(survey["budgets"][1]["routes_started"], 0);
    doc["masks"] = json!({"influence":STANDARD.encode(vec![0;SIZE*SIZE])});
    assert!(snapshot(&doc, -1).get("settlements").is_none());
    let dry_port = project_with(vec![process("port", 0, 0, 3)], false);
    assert!(snapshot(&dry_port, -1).get("settlements").is_none());
}

#[test]
fn fields_keep_their_ids_through_damage_and_repair() {
    let farm = process("farm", 0, 0, 24);
    let doc = project_with(vec![farm.clone(), process("ruin", 0, 0, 6), farm], false);
    let grown = snapshot(&doc, 24);
    let lost = snapshot(&doc, 30);
    let repaired = snapshot(&doc, -1);
    let field = buildings(&grown)
        .iter()
        .find(|s| s["kind"] == "field" && s["stage"] == 2)
        .unwrap();
    let get_damage = |s: &Value| {
        number(
            buildings(s)
                .iter()
                .find(|b| b["id"] == field["id"])
                .unwrap(),
            "damage",
        )
    };
    assert_eq!(get_damage(&grown), 0.);
    assert!(get_damage(&lost) > 0.1);
    assert!(get_damage(&repaired) < get_damage(&lost));
    assert!(lost["budgets"][1]["structures_damaged"].as_u64().unwrap() >= 3);
}

#[test]
fn structure_voxels_follow_the_same_staged_tower_with_an_open_interior() {
    let mut tower = process("building", 0, 0, 12);
    tower["form"] = json!("tower");
    let doc = project_with(vec![tower], false);
    let survey = snapshot(&doc, -1);
    let b = &buildings(&survey)[0];
    let (x, z, base) = (number(b, "x"), number(b, "z"), number(b, "base_m"));
    let heading = number(b, "bearing").to_radians();
    let (sin, cos) = heading.sin_cos();
    let at = |world: &project::World, across: f64, along: f64, y: f64| {
        world
            .voxels(Window {
                origin: [
                    x + across * cos + along * sin,
                    base + y,
                    z + across * sin - along * cos,
                ],
                size: [1; 3],
                pitch: 0.125,
            })
            .unwrap()[0]
    };
    let mut world = project::World::open(doc).unwrap();
    world.seek(1).unwrap();
    assert_eq!(at(&world, 0., 0., 0.2), 18);
    assert_eq!(at(&world, 3.3, 1., 3.), 0);
    world.seek(-1).unwrap();
    assert_eq!(at(&world, 3.3, 1., 3.), 18);
    assert_eq!(at(&world, 0., 0., 3.), 0);
    assert_eq!(at(&world, 0., -3.3, 1.4), 0);
    assert_eq!(at(&world, 0., 0., number(b, "height_m") * 0.92 - 0.1), 18);
}

#[test]
fn moored_boats_displace_water_and_share_their_surveyed_waterline_and_bearing() {
    let mut doc = project_with(vec![process("port", 12, 0, 24)], false);
    let coast: Vec<_> = (0..SIZE * SIZE)
        .map(|i| if i % SIZE < SIZE / 2 { -3. } else { 2. })
        .collect();
    doc["substrate"]["elevation"] = json!(protocol::floats(&coast));
    let survey = snapshot(&doc, -1);
    let mut world = project::World::open(doc).unwrap();
    world.seek(-1).unwrap();
    for role in ["fishing_boat", "cargo_boat"] {
        let b = buildings(&survey)
            .iter()
            .find(|b| b["kind"] == role)
            .unwrap();
        let berth = survey["settlements"]["berths"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["vessel_id"] == b["id"])
            .unwrap();
        assert_eq!(berth["navigable"], true);
        let draft = number(berth, "draft_m");
        let h = number(b, "height_m");
        let (sin, cos) = number(b, "bearing").to_radians().sin_cos();
        let voxel = |lateral: f64, along: f64, y: f64| {
            world
                .voxels(Window {
                    origin: [
                        number(b, "x") + lateral * cos + along * sin,
                        number(b, "base_m") + y,
                        number(b, "z") + lateral * sin - along * cos,
                    ],
                    size: [1; 3],
                    pitch: 0.1,
                })
                .unwrap()[0]
        };
        assert_eq!(voxel(0., 0., -draft + 0.01), 13, "wooden keel on {role}");
        assert_eq!(voxel(0., 0., -draft * 0.4), 0, "dry hold on {role}");
        assert_eq!(
            voxel(number(b, "width_m") * 0.65, 0., -draft * 0.4),
            12,
            "water outside {role}"
        );
        assert_eq!(
            voxel(0., number(b, "length_m") * 0.09, h - 0.1),
            13,
            "mast on {role}"
        );
    }
}

fn gallery(open: bool, wet: bool) -> iter_worldgen::grid::Grid {
    let mut g = iter_worldgen::grid::Grid::empty(17, 17, 4.);
    g.bed.fill(15.);
    for z in 8..=12 {
        g.caves[z * 17 + 10] = vec![[3., 8.]];
    }
    for x in 5..=10 {
        g.caves[8 * 17 + x] = vec![[3., 8.]];
    }
    if open {
        g.bed[8 * 17 + 4] = 3.;
    }
    if wet {
        g.water[8 * 17 + 4] = 1.5;
    }
    g.seal_rim();
    g
}

fn grow_refuge(g: &mut iter_worldgen::grid::Grid, cycles: usize) {
    use iter_worldgen::{
        process::replay,
        recipe::{Form, Kind, Pass},
    };
    let mut op = Pass::new(Kind::Building, cycles, 4., 8, 12, 60, 90);
    op.form = Form::Refuge;
    replay(g, &[op], 41, cycles, "cpu").unwrap();
}

#[test]
fn refuge_follows_a_bent_gallery_to_daylight_and_occupies_cavity_air() {
    use iter_worldgen::voxel::sample;
    let mut g = gallery(true, false);
    grow_refuge(&mut g, 1);
    let first = &g.settlements.structures[0];
    assert_eq!(first.stage, 0);
    let id = first.id.clone();
    grow_refuge(&mut g, 10);
    let b = &g.settlements.structures[0];
    assert_eq!(b.id, id);
    assert_eq!(b.stage, 2);
    assert_eq!(b.accessible, Some(true));
    assert_eq!(b.base_m, 3.);
    assert!(b.base_m + b.height_m < 8.);
    let r = &g.settlements.routes[0];
    assert_eq!(r.kind, "cave_path");
    assert_eq!(r.points[0], [-16., 3., 0.]);
    assert!(r.points.iter().any(|p| p[0] >= 7. && p[2] <= 1.));
    assert!(r.points.last().unwrap()[2] > 7.);
    let (sin, cos) = b.bearing.to_radians().sin_cos();
    let voxel = |lateral, along, y| {
        sample(
            &g,
            Window {
                origin: [
                    b.x + lateral * cos + along * sin,
                    y,
                    b.z + lateral * sin - along * cos,
                ],
                size: [1; 3],
                pitch: 0.1,
            },
        )
        .unwrap()[0]
    };
    assert_eq!(voxel(0., 0., 3.2), 18, "subterranean floor");
    assert_eq!(voxel(1.35, 0., 4.), 18, "subterranean wall");
    assert_eq!(voxel(0., 0., 4.), 0, "shelter interior");
    assert_eq!(voxel(0., 0., 5.3), 19, "shelter roof");
    assert_ne!(voxel(0., 0., 9.), 0, "geological roof remains overhead");

    // Close only the entrance: the same standing shelter loses its access.
    g.bed[8 * 17 + 4] = 15.;
    grow_refuge(&mut g, 1);
    assert_eq!(g.settlements.structures[0].id, id);
    assert_eq!(g.settlements.structures[0].accessible, Some(false));
    assert_eq!(g.settlements.structures[0].damage, 0.);
    g.bed[8 * 17 + 4] = 3.;
    grow_refuge(&mut g, 1);
    assert_eq!(g.settlements.structures[0].accessible, Some(true));
}

#[test]
fn a_sealed_low_flooded_or_blocked_gallery_cannot_seed_a_refuge() {
    let mut low = gallery(true, false);
    for holes in &mut low.caves {
        for band in holes {
            band[1] = 5.3;
        }
    }
    let mut cliff = gallery(true, false);
    cliff.bed[8 * 17 + 4] = 1.;
    let mut protected = gallery(true, false);
    protected.active[8 * 17 + 4] = false;
    for mut g in [
        gallery(false, false),
        gallery(true, true),
        low,
        cliff,
        protected,
    ] {
        grow_refuge(&mut g, 1);
        assert!(g.settlements.structures.is_empty());
        assert!(g.settlements.routes.is_empty());
    }
}
