use base64::{engine::general_purpose::STANDARD, Engine};
use iter_worldgen::{
    grid::Grid,
    protocol::{bank, floats, sample, simulate, volume},
    recipe::{Kind, Pass, Recipe},
};
use serde_json::{json, Value};

fn recipe(passes: &[Pass]) -> Value {
    json!({"model":"workbench","revision":1,"variation":41,"substrate":2,"width":31,"height":25,"pitch":8,"passes":passes})
}

#[test]
fn studio_and_host_bank_replay_the_same_substrate() {
    let passes = [
        Pass::new(Kind::Vent, 6, 2., 0, 0, 85, 12),
        Pass::new(Kind::Fault, 4, 1.3, 0, 0, 70, 30),
        Pass::new(Kind::Runoff, 2, 1., 0, 0, 0, 0),
    ];
    let recipe = recipe(&passes);
    let g = Grid::new(&serde_json::from_value::<Recipe>(recipe.clone()).unwrap());
    let bed: Vec<_> = (0..g.bed.len())
        .flat_map(|i| [g.bed[i], g.cohesion[i], g.rain[i]])
        .collect();
    for cycles in [0, 5, 12] {
        let study = sample(json!({"recipe":recipe,"cycles":cycles})).unwrap();
        let host=bank(json!({"origin":g.origin,"pitch":g.pitch,"width":g.width,"height":g.height,"floor":g.floor,"bed":floats(&bed),
            "mask":STANDARD.encode(vec![1;g.bed.len()]),"ash":floats(&g.ash),"variation":41,"passes":passes,"cycles":cycles})).unwrap();
        assert_eq!(study["elevation"], host["surface"]);
        assert_eq!(study["budgets"], host["budgets"]);
    }
}
#[test]
fn fresh_water_is_accounted_for_at_closed_boundaries() {
    let (_, g, b, _) =
        simulate(json!({"recipe":recipe(&[Pass::new(Kind::Flood,12,2.,-50,30,100,0)])})).unwrap();
    assert!(g.water.iter().all(|v| *v >= 0.));
    assert!(b[0]["water_added_m3"].as_f64().unwrap() > 1000.);
    assert!(b[0]["water_balance_m3"].as_f64().unwrap().abs() < 0.1);
}
#[test]
fn voxel_export_preserves_air_inside_solid_rock() {
    let request = json!({"recipe":recipe(&[Pass::new(Kind::Karst,2,3.,0,0,100,0)]),"bottom":-32,"top":32,"vertical_pitch":0.5});
    let (_, g, _, _) = simulate(request.clone()).unwrap();
    let (i, interval) = g
        .caves
        .iter()
        .enumerate()
        .find_map(|(i, v)| v.first().filter(|v| v[1] - v[0] > 1.).map(|v| (i, v)))
        .unwrap();
    let blob = volume(request).unwrap();
    let at = blob.windows(2).position(|w| w == b"\n\n").unwrap() + 2;
    let offset = |y: f32| {
        at + (i / g.width * 128 + ((y + 32.) / 0.5).floor() as usize) * g.width + i % g.width
    };
    assert_eq!(blob.len() - at, g.width * g.height * 128);
    assert!(blob[offset(interval[0] - 1.)] > 0);
    assert_eq!(blob[offset((interval[0] + interval[1]) / 2.)], 0);
    assert!(blob[offset(interval[1] + 1.)] > 0);
}
#[test]
fn reject_oversized_domain_before_allocating() {
    let mut r = recipe(&[]);
    r["width"] = json!(1000000);
    assert!(simulate(json!({"recipe":r})).is_err());
}

#[test]
fn an_eroded_roof_exposes_the_floor_without_creating_sediment() {
    let mut g = Grid::empty(3, 3, 1.);
    g.bed[4] = 10.;
    g.caves[4] = vec![[2., 8.]];
    assert_eq!(g.detach_bed(4, 3.), 3.);
    assert_eq!(g.bed[4], 1.);
    assert!(g.caves[4].is_empty());
}
