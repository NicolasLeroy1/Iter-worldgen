use base64::{engine::general_purpose::STANDARD as B64, Engine};
use iter_worldgen::{
    grid::Grid,
    process::replay,
    project, protocol,
    recipe::{Kind, Pass},
    voxel::{self, Window},
};
use serde_json::{json, Value};

fn project() -> Value {
    json!({"recipe":{"model":"workbench","revision":1,"variation":83,"substrate":2,
        "width":17,"height":17,"pitch":8,"passes":[]},
        "substrate":{"origin":[9990000.25,-9990000.75],"elevation":protocol::floats(&[10.;289])}})
}

fn brick(origin: [f64; 3], pitch: f64, size: [usize; 3], runs: Value) -> Value {
    json!({"origin":origin,"pitch":pitch,"size":size,"runs":runs})
}
fn window(doc: &Value, origin: [f64; 3], size: [usize; 3], pitch: f64, cycle: i32) -> Vec<u8> {
    let v = protocol::volume(
        json!({"project":doc,"cycles":cycle,"window":{"origin":origin,"size":size,"pitch":pitch}}),
    )
    .unwrap();
    let start = v.windows(2).position(|w| w == b"\n\n").unwrap() + 2;
    v[start..].to_vec()
}

#[test]
fn material_bricks_retain_fine_topology_between_solver_centres_and_tile_at_any_pitch() {
    let mut doc = project();
    // Two sub-metre materials, a suspended lintel and an air pocket share a single 8 m column.
    let x = 9990064.25;
    let z = -9989936.75;
    doc["voxel_bricks"] = json!([
        brick([x, 12., z], 0.375, [4, 2, 2], json!([[16, 7]])),
        brick(
            [x, 12., z],
            0.375,
            [4, 1, 1],
            json!([[1, 255], [1, 0], [1, 6], [1, 255]])
        )
    ]);
    let at = [x + 0.1875, 12.1875, z + 0.1875];
    let slab = window(&doc, at, [4, 2, 2], 0.375, 0);
    assert_eq!(slab, [7, 0, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7]);
    let other = window(&doc, [at[0] + 0.75, at[1], at[2]], [2, 2, 2], 0.375, 0);
    for (whole, tile) in slab.chunks_exact(4).zip(other.chunks_exact(2)) {
        assert_eq!(&whole[2..], tile);
    }
    let fine = window(&doc, at, [10, 1, 1], 0.125, 0);
    assert_eq!([fine[0], fine[3], fine[6], fine[9]], [7, 0, 6, 7]);
    assert_eq!(window(&doc, [at[0], 11., at[2]], [1, 1, 1], 0.01, 0), [0]);
    assert!(window(&doc, [at[0], -20000., at[2]], [1, 1, 1], 0.001, 0)[0] > 0);
}

#[test]
fn the_solver_excavates_the_voxel_roof_and_exposes_a_different_material() {
    let mut doc = project();
    let x = 9990068.25;
    let z = -9989932.75;
    doc["voxel_bricks"] = json!([
        brick([x - 2., 10., z - 2.], 1., [4, 3, 4], json!([[48, 6]])),
        brick([x - 2., 15., z - 2.], 1., [4, 2, 4], json!([[32, 7]]))
    ]);
    doc["events"] = json!([{"id":"cut","kind":"excavate","cycle":0,"duration":1,"radius":5,"depth":3,"x":x,"z":z}]);
    for (cycle, expected, rock) in [(0, 17., 7), (1, 12., 6)] {
        let survey = project::sample(json!({"project":doc,"cycles":cycle})).unwrap();
        let heights = protocol::unpack(survey["elevation"].as_str().unwrap(), 289).unwrap();
        assert_eq!(heights[144], expected);
        assert_eq!(
            B64.decode(survey["cover"].as_str().unwrap()).unwrap()[4 * 144 + 1] + 1,
            rock
        );
    }
    assert_eq!(
        window(&doc, [x, 11.5, z], [1, 6, 1], 1., 1),
        [6, 0, 0, 0, 0, 0]
    );
}
#[test]
fn stream_tile_edits_invalidate_cached_replay_and_reject_invalid_geometry() {
    let mut doc = project();
    let at = [9990068.25, 10.45, -9989932.75];
    let request = |doc: &Value| {
        json!({"project":doc,"cycles":0,"window":{"origin":at,"pitch":0.3,"size":[1,1,1]}})
            .to_string()
    };
    let empty = request(&doc);
    let mut world = iter_worldgen::World::open(doc.clone()).unwrap();
    world.seek(-1).unwrap();
    assert_eq!(
        world
            .voxels(Window {
                origin: at,
                size: [1; 3],
                pitch: 0.3
            })
            .unwrap(),
        [0]
    );
    doc["voxel_bricks"] = json!([brick([at[0], 10., at[2]], 0.3, [2, 2, 2], json!([[8, 7]]))]);
    let mut output = Vec::new();
    project::stream(
        format!("{empty}\n{}\n{empty}\n", request(&doc)).as_bytes(),
        &mut output,
    )
    .unwrap();
    let ids: Vec<_> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            B64.decode(v["voxels"].as_str().unwrap()).unwrap()[0]
        })
        .collect();
    assert_eq!(ids, [0, 7, 0]);
    for (pitch, size) in [
        (0., [1; 3]),
        (f64::INFINITY, [1; 3]),
        (1e-18, [1; 3]),
        (1., [usize::MAX, 2, 2]),
        (0.7, [0, 1, 1]),
    ] {
        assert!(Window {
            size,
            pitch,
            origin: at
        }
        .count()
        .is_err());
    }
    doc["voxel_bricks"][0]["runs"] = json!([[9, 7]]);
    assert!(project::validate(doc).is_err());
}

#[test]
fn a_landmark_branches_in_place_and_lifts_the_cavity_beneath_its_collar() {
    let mut ground = Grid::empty(57, 57, 20.);
    ground.bed.fill(50.);
    ground.rain.fill(1.);
    ground.cohesion.fill(0.35);
    let at = 28 * 57 + 28;
    ground.floor = -2100.;
    ground.caves[at].push([-1900., -1870.]);
    ground.caves[at].push([-52., -40.]);
    ground.caves[at].push([38., 47.]);
    ground.seal_rim();
    let mut pass = Pass::new(Kind::GiantTree, 44, 7.5, 0, 0, 950, 0);
    pass.height_m = Some(1000.);
    pass.root_axes = Some(6);
    let mut first = ground.clone();
    replay(&mut first, std::slice::from_ref(&pass), 18, 1, "cpu").unwrap();
    let first = first.tree_joints(at).unwrap();
    assert!(first.iter().any(|j| j[6] == 0. && j[2] > 0.));
    let axes: Vec<_> = first
        .iter()
        .filter(|j| j[0] == 0. && j[6] == -3. && j[2] < 0.)
        .collect();
    assert_eq!(axes.len(), 6);
    assert!(axes.iter().any(|j| j[1] < 0.) && axes.iter().any(|j| j[1] > 0.));
    let mut early = ground.clone();
    replay(&mut early, std::slice::from_ref(&pass), 18, 5, "cpu").unwrap();
    let budget = replay(&mut ground, &[pass], 18, 44, "cpu").unwrap();
    let before = early.tree_joints(at).unwrap();
    let after = ground.tree_joints(at).unwrap();
    assert!(after.len() > 500 && after.len() > before.len() * 3);
    for (i, p) in after.iter().enumerate().skip(1) {
        assert!((p[0] as usize) < i);
    }
    for (a, b) in before.iter().zip(&after) {
        assert_eq!((a[0], a[6]), (b[0], b[6]));
        assert!(b[4] >= a[4]);
    }
    assert!(after.iter().any(|j| j[6] == 3.) && after.iter().any(|j| j[6] == -2.));
    assert!(ground.roots[at] > 25.);
    assert!(after
        .iter()
        .any(|j| j[6] == -4. && after[j[0] as usize][6] == -1.));
    assert!(after
        .iter()
        .any(|j| j[6] == -4. && after[j[0] as usize][6] == -3.));
    assert!((ground.caves[at][0][0] + 1900.).abs() < 0.01);
    let shallow_shift = ground.caves[at][2][0] - 38.;
    let deeper_shift = ground.caves[at][1][0] + 52.;
    assert!(shallow_shift > deeper_shift + 1.);
    assert!(budget[0]["cavity_volume_change_m3"].as_f64().unwrap().abs() > 1.);
    assert!(budget[0]["balance_m3"].as_f64().unwrap().abs() < 5.);

    let cave = voxel::sample(
        &ground,
        Window {
            origin: [0., f64::from(ground.roots[at] + 42.), 0.],
            size: [1; 3],
            pitch: 0.19,
        },
    )
    .unwrap();
    assert_ne!(cave[0], voxel::WOOD);
    let angle = (ground.ecology.plants[&at].bearing as f64).to_radians();
    let (sin, cos) = angle.sin_cos();
    let material = |j: &[f32; 7]| {
        let x = f64::from(j[1]);
        let z = f64::from(j[3]);
        voxel::sample(
            &ground,
            Window {
                origin: [
                    cos * x + sin * z,
                    f64::from(ground.top(at) + j[2]),
                    cos * z - sin * x,
                ],
                size: [1; 3],
                pitch: 0.19,
            },
        )
        .unwrap()[0]
    };
    assert_eq!(material(&after[1]), voxel::WOOD);
    assert!(after
        .iter()
        .filter(|j| j[6] < 0.)
        .take(24)
        .any(|j| material(j) == voxel::ROOT));
}

#[test]
fn identical_surfaces_grow_different_roots_over_different_buried_materials() {
    let mut doc = project();
    doc["recipe"]["passes"] = json!([{"kind":"giant_tree","height_m":48,"cycles":32,"strength":5,
        "x":9990068,"z":-9989933,"radius":65,"bearing":12}]);
    let roots = |mat| {
        let mut scene = doc.clone();
        scene["voxel_bricks"] = json!([brick(
            [9990020.25, -14.5, -9989980.75],
            1.5,
            [64, 16, 64],
            json!([[65536, mat]])
        )]);
        let frame = project::sample(json!({"project":scene,"cycles":32})).unwrap();
        let data = B64
            .decode(frame["plants"][0]["joints"].as_str().unwrap())
            .unwrap();
        let values: Vec<_> = data
            .chunks_exact(4)
            .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
            .collect();
        values
            .chunks_exact(7)
            .filter(|p| p[6] < 0.)
            .map(|p| p[1].hypot(p[3]))
            .fold(0., f32::max)
    };
    assert!(
        roots(2) > roots(7) * 1.12,
        "Root tips should travel farther through sand than basalt below the same surface"
    );
}

#[test]
fn separate_root_fronts_push_a_buried_material_seam_down_into_new_voxels() {
    let mut scene = json!({"recipe":{"model":"workbench","revision":1,"substrate":2,"variation":83,
        "width":65,"height":65,"pitch":8,"passes":[{"kind":"giant_tree","height_m":360,"root_axes":6,
        "x":0,"z":0,"radius":248,"cycles":44,"strength":7,"bearing":15}]},
        "substrate":{"elevation":protocol::floats(&vec![50.;65*65])},
        "voxel_bricks":[brick([-180.,-57.,-180.],3.,[120,2,120],json!([[28800,6]]))]});
    let window = Window {
        origin: [-140., -57.75, -140.],
        size: [113, 1, 113],
        pitch: 2.5,
    };
    let mut world = iter_worldgen::World::open(scene.clone()).unwrap();
    let before = world.voxels(window).unwrap();
    assert!(!before.contains(&6));
    world.seek(44).unwrap();
    let after = world.voxels(window).unwrap();
    assert!(after.iter().filter(|&&m| m == 6).count() > 12);
    world.seek(0).unwrap();
    assert_eq!(world.voxels(window).unwrap(), before);
    world.seek(44).unwrap();
    assert_eq!(world.voxels(window).unwrap(), after);
    for invalid in [0, 13] {
        scene["recipe"]["passes"][0]["root_axes"] = json!(invalid);
        assert!(project::validate(scene.clone()).is_err());
    }
}

#[test]
fn refining_a_crown_preserves_its_main_limbs_and_independent_edits() {
    use iter_worldgen::recipe::{Form, TwigFocus};
    let mut terrain = Grid::empty(65, 65, 20.);
    terrain.bed.fill(50.);
    terrain.rain.fill(1.);
    terrain.cohesion.fill(0.35);
    terrain.seal_rim();
    let mut pass = Pass::new(Kind::GiantTree, 48, 7., 0, 0, 600, 0);
    pass.height_m = Some(360.);
    pass.root_axes = Some(6);
    pass.specimen_seed = Some(1234);
    let sample = |passes: &[Pass], age: usize| {
        let mut g = terrain.clone();
        replay(&mut g, passes, 17, age, "cpu").unwrap();
        g.tree_joints(32 * 65 + 32).unwrap()
    };
    let base = sample(&[pass.clone()], 48);
    let shoots = |rows: &[[f32; 7]], order: f32| -> Vec<[f32; 4]> {
        rows.iter()
            .filter(|j| j[6] >= 0. && j[6] <= order)
            .map(|j| [j[1], j[2], j[3], j[6]])
            .collect()
    };
    let mut edit = pass.clone();
    edit.root_axes = Some(2);
    let roots = sample(&[edit.clone()], 48);
    assert_eq!(shoots(&base, 20.), shoots(&roots, 20.));
    let foliage = |r: &[[f32; 7]]| {
        r.iter()
            .filter(|j| j[6] >= 0.)
            .map(|j| j[5])
            .collect::<Vec<_>>()
    };
    assert_eq!(foliage(&base), foliage(&roots));
    edit.bearing = 90;
    assert_eq!(shoots(&sample(&[edit], 48), 20.), shoots(&base, 20.));

    let mut fine = pass.clone();
    fine.twig_length_m = Some(0.7);
    let all = sample(&[fine.clone()], 48);
    let tip = base
        .iter()
        .filter(|j| j[6] >= 2.)
        .max_by(|a, b| a[1].total_cmp(&b[1]))
        .unwrap();
    fine.twig_focus = Some(TwigFocus {
        center_m: [tip[1], tip[2], tip[3]],
        radius_m: 85.,
    });
    let local = sample(&[fine.clone()], 48);
    assert!(all.len() > local.len() && local.len() > base.len());
    assert_eq!(shoots(&base, 1.), shoots(&local, 1.));
    fine.twig_focus.as_mut().unwrap().center_m = [8000.; 3];
    assert_eq!(sample(&[fine], 48), base);

    let mut early = pass.clone();
    early.cycles = 8;
    let mut late = pass;
    late.cycles = 40;
    late.form = Form::Windswept;
    let before = sample(&[early.clone()], 8);
    let storm = sample(&[early, late], 48);
    assert_ne!(shoots(&storm, 1.), shoots(&base, 1.));
    for (old, new) in before.iter().zip(&storm).filter(|(j, _)| j[6] >= 0.) {
        assert_eq!((old[0], old[6]), (new[0], new[6]));
    }
}

#[test]
fn narrow_cut_preserves_its_volume_and_outline_between_survey_points() {
    // Integral of the brush's radial smoothstep. Translate the cut off the grid,
    // split it over cycles, and sample the surrounding rock from the same world.
    let radius = 1.5;
    let depth = 6.;
    let inner = 0.55 * radius;
    let edge = radius - inner;
    let volume = std::f64::consts::TAU
        * depth
        * (inner * inner / 2. + edge * inner / 2. + 0.15 * edge * edge);
    for pitch in [4., 8., 16.] {
        for x in [0., 2.] {
            let doc = json!({"recipe":{"model":"workbench","revision":1,"variation":1,"width":17,"height":17,"pitch":pitch,"passes":[]},
                "substrate":{"elevation":protocol::floats(&[50.;289])},
                "events":[{"kind":"excavate","id":"pit","duration":3,"cycle":0,"x":x,"z":2.,
                    "radius":radius,"depth":depth,"resolution_m":0.1}]});
            let survey = project::sample(json!({"project":doc,"cycles":3})).unwrap();
            let removed = survey["events_applied"][0]["removed_m3"].as_f64().unwrap();
            assert!(
                (removed - volume).abs() < 0.005,
                "{pitch}, {x}: {removed} vs {volume}"
            );
            assert!(survey["terrain_detail"].is_string());
            assert_eq!(window(&doc, [x, 46., 2.], [1; 3], 0.1, 3), [0]);
            assert_ne!(window(&doc, [x + 2., 46., 2.], [1; 3], 0.1, 3), [0]);
        }
    }
}

#[test]
fn an_excavated_subcell_gate_opens_only_above_its_sill() {
    let wall = |z| brick([3.5, 50., z], 1., [1, 120, 68], json!([[8160, 7]]));
    let mut doc = json!({"recipe":{"model":"workbench","revision":1,"variation":1,"width":17,"height":17,"pitch":8,
        "passes":[{"kind":"flood","cycles":40,"strength":8,"x":-36,"z":0,"radius":40,"bearing":0}]},
        "substrate":{"elevation":protocol::floats(&[50.;289])},"voxel_bricks":[wall(-68.),wall(0.)]});
    let spill = |doc: &Value, t| {
        let s = project::sample(json!({"project":doc,"cycles":t})).unwrap();
        let water = protocol::unpack(s["water"].as_str().unwrap(), 289).unwrap();
        assert!(s["budgets"][0]["water_balance_m3"].as_f64().unwrap().abs() < 0.3);
        water
            .chunks_exact(17)
            .flat_map(|row| &row[9..])
            .copied()
            .sum::<f32>()
    };
    assert_eq!(spill(&doc, 40), 0.);
    doc["events"] =
        json!([{"id":"gate","kind":"excavate","cycle":0,"x":4,"z":0,"radius":1.5,"depth":119}]);
    assert_eq!(window(&doc, [4., 50.5, 0.], [1, 2, 1], 1., 1), [7, 0]);
    assert_eq!(window(&doc, [4., 51.5, 2.], [1; 3], 1., 1), [7]);
    assert_eq!(spill(&doc, 1), 0.);
    assert!(spill(&doc, 40) > 0.);
    doc["events"][0]["depth"] = json!(20.);
    assert_eq!(spill(&doc, 40), 0.);
}

#[test]
fn a_fruiting_margin_grows_around_rock_between_parent_centres() {
    let mut doc = json!({"recipe":{"model":"workbench","revision":1,"variation":83,"substrate":2,
        "width":33,"height":33,"pitch":8,"passes":[{"kind":"giant_mushroom","cycles":30,
        "strength":6,"x":0,"z":0,"radius":80,"bearing":0,"height_m":60,"specimen_seed":13}]},
        "substrate":{"elevation":protocol::floats(&[10.;1089])}});
    let fruit = |doc: &Value| {
        let s = project::sample(json!({"project":doc,"cycles":30})).unwrap();
        s["plants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["cell"] == 544)
            .unwrap()
            .clone()
    };
    let clear = fruit(&doc);
    doc["voxel_bricks"] = json!([brick([3.5, 10., -3.], 1., [1, 100, 6], json!([[600, 7]]))]);
    let shaped = fruit(&doc);
    assert_eq!(clear["id"], shaped["id"]);
    let profile = shaped["cap_profile"].as_array().unwrap();
    let angle = shaped["bearing"].as_f64().unwrap().to_radians();
    let east =
        (angle / std::f64::consts::TAU * profile.len() as f64).round() as usize % profile.len();
    let extent = profile[east].as_f64().unwrap() * shaped["radius"].as_f64().unwrap();
    assert!(
        extent < 4.0
            && profile[(east + profile.len() / 2) % profile.len()]
                .as_f64()
                .unwrap()
                > 0.8
    );
    assert!(clear["radius"].as_f64().unwrap() * clear["cap_profile"][east].as_f64().unwrap() > 7.);
}

#[test]
fn forest_stem_ids_and_coordinates_survive_a_change_of_resolution() {
    use std::collections::BTreeMap;
    let stems = |pitch: usize, seed| {
        let n = 512 / pitch;
        let doc = json!({"recipe":{"model":"workbench","revision":1,"variation":seed,"width":n,"height":n,"pitch":pitch,
            "passes":[{"kind":"forest","cycles":24,"strength":3,"x":2,"z":1,"radius":128,"bearing":27}]},
            "substrate":{"elevation":protocol::floats(&vec![20.;n*n])}});
        let s = project::sample(json!({"project":doc})).unwrap();
        let mut positions = BTreeMap::new();
        for p in s["plants"].as_array().unwrap() {
            let i = p["cell"].as_u64().unwrap() as usize;
            let position = std::array::from_fn::<_, 2, _>(|k| {
                let col = if k == 0 { i % n } else { i / n };
                s["origin"][k].as_f64().unwrap()
                    + (col as f64 + 0.5) * pitch as f64
                    + p["offset_m"][k].as_f64().unwrap()
            });
            assert!(positions
                .insert(p["id"].as_str().unwrap().to_owned(), position)
                .is_none());
        }
        positions
    };
    for seed in [11, 83] {
        let coarse = stems(16, seed);
        let fine = stems(4, seed);
        assert!(coarse.len() > 50);
        assert_eq!(
            coarse.keys().collect::<Vec<_>>(),
            fine.keys().collect::<Vec<_>>()
        );
        for (id, point) in coarse {
            for k in 0..2 {
                assert!((point[k] - fine[&id][k]).abs() < 0.0001);
            }
        }
    }
}

#[test]
fn rewinding_restores_overlapping_cuts_and_their_unchanged_neighbours() {
    let doc = json!({"recipe":{"model":"workbench","revision":1,"variation":1,"width":17,"height":17,"pitch":8,"passes":[]},
        "substrate":{"elevation":protocol::floats(&[50.;289])},
        "events":[{"kind":"excavate","id":"first","duration":8,"cycle":0,"x":1,"z":2,"depth":3,"radius":2.5},
            {"kind":"excavate","id":"second","duration":4,"cycle":8,"x":2,"z":2,
             "depth":3,"radius":1.5,"resolution_m":0.1}]});
    let win = Window {
        origin: [-2., 43.5, 2.],
        size: [32, 14, 1],
        pitch: 0.25,
    };
    let mut world = iter_worldgen::World::open(doc.clone()).unwrap();
    world.seek(8).unwrap();
    let first = world.voxels(win).unwrap();
    world.seek(12).unwrap();
    let both = world.voxels(win).unwrap();
    assert_ne!(first, both);
    world.seek(8).unwrap();
    assert_eq!(first, world.voxels(win).unwrap());
    world.seek(12).unwrap();
    assert_eq!(both, world.voxels(win).unwrap());
    assert_eq!(both, window(&doc, win.origin, win.size, win.pitch, 12));
}

#[test]
fn sparse_authored_octants_preserve_fine_leaves_and_legacy_overpaint() {
    let mut doc = project();
    let x = 9990064.25;
    let z = -9989936.75;
    let mut node = json!(6);
    for _ in 0..18 {
        node = json!([node, 255, 255, 255, 255, 255, 255, 255]);
    }
    doc["voxel_bricks"] = json!([{"origin":[x,16.,z],"extent_m":8.0,"octree":node}]);
    let pitch = 8. / 2_f64.powi(18);
    let at = [x + pitch * 0.5, 16. + pitch * 0.5, z + pitch * 0.5];
    assert_eq!(
        window(&doc, at, [2, 2, 2], pitch, 0),
        [6, 0, 0, 0, 0, 0, 0, 0]
    );
    doc["voxel_bricks"].as_array_mut().unwrap().push(brick(
        [x, 16., z],
        pitch,
        [1; 3],
        json!([[1, 7]]),
    ));
    assert_eq!(window(&doc, at, [1; 3], pitch, 0), [7]);
    for invalid in [json!([0, 1]), json!(13), json!(-1), json!({"leaf":1})] {
        doc["voxel_bricks"][0]["octree"] = invalid;
        assert!(project::validate(doc.clone()).is_err());
    }
}

fn stacked_pools() -> Value {
    serde_json::from_str(include_str!("../studio/examples/stacked-caves.iwg.json")).unwrap()
}

#[test]
fn external_bank_reads_the_same_authored_caves_and_registered_water() {
    let doc = stacked_pools();
    let mut bed = Vec::new();
    for _ in 0..289 {
        bed.extend([50., 0.5, 1.]);
    }
    let bank=protocol::bank(json!({"width":17,"height":17,"pitch":8,"origin":[-64.,-64.],
        "floor":-100,"bed":protocol::floats(&bed),"mask":B64.encode([1;289]),"ash":protocol::floats(&[0.;289]),
        "passes":[],"variation":18,"voxel_bricks":doc["voxel_bricks"]})).unwrap();
    let survey = project::sample(json!({"project":doc,"cycles":0})).unwrap();
    for key in [
        "water_detail",
        "cave_water_m3",
        "terrain_detail",
        "water",
        "sections",
    ] {
        assert_eq!(bank[key], survey[key], "{key}");
    }
}

#[test]
fn growing_roots_breach_a_septum_and_drain_only_after_contact() {
    let doc = stacked_pools();
    let budgets = |t| {
        let s = project::sample(json!({"project":doc,"cycles":t})).unwrap();
        let data = B64.decode(s["water_detail"].as_str().unwrap()).unwrap();
        let bands = protocol::unpack(s["water_detail"].as_str().unwrap(), data.len() / 4).unwrap();
        let lower: f64 = bands
            .chunks_exact(8)
            .filter(|b| b[5] < 40.)
            .map(|b| f64::from(b[3] - b[1]) * f64::from(b[4] - b[2]) * f64::from(b[6] - b[5]))
            .sum();
        assert!((s["cave_water_m3"].as_f64().unwrap() - 160.).abs() < 1e-8);
        if t > 0 {
            let p = &s["plants"][0];
            assert_eq!(p["descending_axes"], 6);
            assert!(p["height"].as_f64().unwrap() > 0. && p["root_depth"].as_f64().unwrap() > 0.);
        }
        lower
    };
    assert_eq!(budgets(0), 32.);
    assert!((budgets(1) - 32.).abs() < 1e-3);
    assert!(budgets(16) > 33.);
    let at = [2., 36.5, 2.];
    let wet = window(&doc, at, [1, 24, 1], 0.5, 0);
    assert_eq!(wet[1], voxel::WATER);
    assert_eq!(wet[4], 0);
    assert_eq!(wet[14], voxel::WATER);
    let mut world = iter_worldgen::World::open(doc.clone()).unwrap();
    let win = Window {
        origin: at,
        size: [1, 24, 1],
        pitch: 0.5,
    };
    world.seek(16).unwrap();
    let after = world.voxels(win).unwrap();
    world.seek(0).unwrap();
    assert_eq!(world.voxels(win).unwrap(), wet);
    world.seek(16).unwrap();
    assert_eq!(world.voxels(win).unwrap(), after);
}

#[test]
fn beach_deposits_sand_on_a_shore_between_four_survey_points() {
    let mut doc = json!({"recipe":{"model":"workbench","revision":1,"variation":1,"width":17,"height":17,"pitch":8,
        "passes":[{"kind":"beach","cycles":2,"strength":4,"x":0,"z":0,"radius":40,"bearing":0}]},
        "substrate":{"elevation":protocol::floats(&[1.;289])}});
    let survey = |d: &Value| project::sample(json!({"project":d,"cycles":2})).unwrap();
    assert_eq!(survey(&doc)["budgets"][0]["added_m3"], 0.);
    doc["voxel_bricks"] = json!([{"origin":[0.25,-1.5,0.25],"extent_m":3,"octree":0}]);
    let frame = survey(&doc);
    assert!(frame["budgets"][0]["added_m3"].as_f64().unwrap() > 0.1);
    assert!(frame["budgets"][0]["balance_m3"].as_f64().unwrap().abs() < 0.001);
    let at = [1., -1.49, 1.];
    assert_eq!(window(&doc, at, [1; 3], 0.01, 0), [voxel::WATER]);
    assert_eq!(window(&doc, at, [1; 3], 0.01, 2), [2]);
}

#[test]
fn artist_refinement_runs_through_every_pass_and_preserves_a_failed_seek() {
    let mut doc = json!({"recipe":{"model":"workbench","revision":1,"variation":13,"width":17,"height":17,"pitch":8,
        "passes":[{"kind":"fault","cycles":2,"strength":4,"x":0,"z":0,"radius":40,"bearing":0,"resolution_m":1.9}]},
        "substrate":{"elevation":protocol::floats(&[50.;289])}});
    let detailed = project::sample(json!({"project":doc,"cycles":2})).unwrap();
    assert_eq!(detailed["budgets"][0]["local_pitch_m"], 1.);
    assert!(detailed["terrain_detail"].is_string());
    let probe = Window {
        origin: [-2.5, 46., 0.],
        size: [12, 18, 1],
        pitch: 0.5,
    };
    let mut world = iter_worldgen::World::open(doc.clone()).unwrap();
    world.seek(2).unwrap();
    let warped = world.voxels(probe).unwrap();
    world.seek(0).unwrap();
    let flat = world.voxels(probe).unwrap();
    assert_ne!(warped, flat);
    assert!(warped
        .chunks_exact(12)
        .any(|row| row.contains(&0) && row.iter().any(|m| *m != 0)));
    for kind in [
        "vent",
        "talus",
        "runoff",
        "wind",
        "resonance",
        "ward",
        "fault",
        "convergence",
        "rift",
        "transform",
        "roots",
        "mycelium",
        "giant_tree",
        "giant_mushroom",
        "forest",
        "herbs",
        "beach",
        "flood",
        "karst",
    ] {
        let pass = &mut doc["recipe"]["passes"][0];
        pass["kind"] = json!(kind);
        pass["resolution_m"] = json!(4.);
        let frame = project::sample(json!({"project":doc,"cycles":2})).unwrap();
        assert_eq!(frame["budgets"][0]["local_pitch_m"], 4., "{kind}");
        assert!(frame["budgets"][0]["balance_m3"]
            .as_f64()
            .unwrap()
            .is_finite());
    }
    doc["recipe"]["passes"][0]["resolution_m"] = json!(1e-8);
    let mut world = iter_worldgen::World::open(doc).unwrap();
    for _ in 0..2 {
        assert!(world.seek(2).is_err());
        world.seek(0).unwrap();
        assert_eq!(world.voxels(probe).unwrap(), flat);
    }
}
