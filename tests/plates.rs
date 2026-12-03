use iter_worldgen::{
    ecology::{Plant, Species},
    grid::Grid,
    process::replay,
    recipe::{Kind, Pass},
};

fn substrate() -> Grid {
    let mut grid = Grid::empty(51, 51, 4.);
    grid.original = grid.heights();
    grid.seal_rim();
    grid
}

fn cell(x: i32, z: i32) -> usize {
    ((25 + z) * 51 + 25 + x) as usize
}

#[test]
fn convergent_contact_lifts_one_block_and_subsides_the_other() {
    let mut grid = substrate();
    let ridge = cell(4, 0);
    let trench = cell(-3, 0);
    grid.caves[ridge] = vec![[-9., -5.]];
    grid.sediment[ridge] = 2.;
    grid.lava[ridge] = 1.;
    let op = Pass::new(Kind::Convergence, 12, 3., 0, 0, 80, 0);
    let result = replay(&mut grid, &[op], 1, 12, "cpu").unwrap();
    assert!(grid.bed[ridge] > 15. && grid.bed[trench] < -10.);
    assert!((grid.caves[ridge][0][0] - (-9. + grid.bed[ridge])).abs() < 0.00002);
    assert!((grid.caves[ridge][0][1] - (-5. + grid.bed[ridge])).abs() < 0.00002);
    assert_eq!((grid.sediment[ridge], grid.lava[ridge]), (2., 1.));
    assert_eq!(grid.bed[cell(25, 0)], 0.);
    assert!(result[0]["uplift_m3"].as_f64().unwrap() > 0.);
    assert!(result[0]["subsidence_m3"].as_f64().unwrap() > 0.);
    assert!(result[0]["balance_m3"].as_f64().unwrap().abs() < 0.02);
}

#[test]
fn rifting_opens_a_central_graben_between_two_uplifted_shoulders() {
    let mut grid = substrate();
    let blocked = cell(1, 0);
    grid.active[blocked] = false;
    let op = Pass::new(Kind::Rift, 12, 3., 0, 0, 80, 90);
    replay(&mut grid, &[op], 1, 12, "cpu").unwrap();
    assert!(grid.bed[cell(0, 0)] < -20.);
    assert!(grid.bed[cell(0, -6)] > 8. && grid.bed[cell(0, 6)] > 8.);
    assert_eq!(grid.bed[blocked], 0.);
}

#[test]
fn transform_offsets_both_flanks_and_preserves_a_complete_geological_column() {
    let mut grid = substrate();
    let east = cell(1, 0);
    let west = cell(-1, 0);
    grid.bed[east] = 15.;
    grid.rock[east] = 6;
    grid.rock[west] = 7;
    grid.lava[east] = 2.;
    grid.sediment[east] = 3.;
    grid.ash[east] = 0.75;
    grid.roots[east] = 0.1;
    grid.mycelium[east] = 0.2;
    grid.ecology.sand = vec![0.; grid.bed.len()];
    grid.ecology.sand[east] = 0.5;
    grid.ecology.herbs = vec![0.; grid.bed.len()];
    grid.ecology.herbs[east] = 0.8;
    grid.ecology.plants.insert(
        east,
        Plant {
            id: "test-stem".into(),
            offset_m: [0.; 2],
            cap_profile: Vec::new(),
            crown: None,
            collar_ground_m: None,
            form: iter_worldgen::recipe::Form::Natural,
            biome_type: None,
            species: Species::Tree,
            height: 23.,
            radius: 5.,
            bearing: 9,
            variant: 1,
            stage: 2,
        },
    );
    grid.caves[east] = vec![[1., 4.], [8., 10.]];
    grid.original = grid.heights();
    grid.water[east] = 6.;
    grid.rain[east] = 1.7;
    grid.initial_ash[east] = 1.;
    let op = Pass::new(Kind::Transform, 4, 4., 0, 0, 80, 0);
    let result = replay(&mut grid, &[op], 1, 4, "cpu").unwrap();
    let north = cell(1, -4);
    assert_eq!(grid.rock[north], 6);
    assert_eq!(grid.rock[cell(-1, 4)], 7);
    assert_eq!(grid.bed[north], 15.);
    assert_eq!(grid.lava[north], 2.);
    assert_eq!(grid.sediment[north], 3.);
    assert_eq!(grid.ash[north], 0.75);
    assert_eq!(grid.roots[north], 0.1);
    assert_eq!(grid.mycelium[north], 0.2);
    assert_eq!(grid.ecology.plants[&north].height, 23.);
    assert!(!grid.ecology.plants.contains_key(&east));
    assert_eq!(grid.ecology.herbs[north], 0.8);
    assert_eq!(grid.ecology.sand[north], 0.5);
    assert_eq!(grid.caves[north], [[1., 4.], [8., 10.]]);
    assert_eq!(grid.original[north] + grid.displacement[north], 20.);
    assert_eq!(
        (grid.water[east], grid.rain[east], grid.initial_ash[east]),
        (6., 1.7, 1.)
    );
    assert_eq!(grid.heights().iter().sum::<f32>(), 20.);
    assert_eq!(grid.caves.iter().filter(|v| !v.is_empty()).count(), 1);
    assert!(result[0]["shifted_column_steps"].as_u64().unwrap() > 0);
    assert!(result[0]["balance_m3"].as_f64().unwrap().abs() < 0.01);
}

#[test]
fn oblique_transform_keeps_protected_columns_and_closed_mass_balance() {
    let mut grid = substrate();
    for (i, bed) in grid.bed.iter_mut().enumerate() {
        *bed = (i % 23) as f32;
    }
    let blocked = cell(0, 1);
    grid.active[blocked] = false;
    let frozen = grid.bed[blocked];
    let mut initial = grid.bed.clone();
    let op = Pass::new(Kind::Transform, 12, 6., 0, 0, 80, 124);
    let metrics = replay(&mut grid, &[op], 1, 12, "cpu").unwrap();
    assert_ne!(grid.bed, initial);
    assert_eq!(grid.bed[blocked], frozen);
    initial.sort_by(f32::total_cmp);
    grid.bed.sort_by(f32::total_cmp);
    assert_eq!(grid.bed, initial);
    assert!(metrics[0]["balance_m3"].as_f64().unwrap().abs() < 0.01);
}
