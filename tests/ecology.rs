use iter_worldgen::{
    grid::Grid,
    process::replay,
    recipe::{Form, Kind, Pass},
};
use serde_json::Value;

const CENTER: usize = 28 * 57 + 28;

fn soil() -> Grid {
    let mut grid = Grid::empty(57, 57, 4.);
    grid.bed.fill(10.);
    grid.rain.fill(1.);
    grid.cohesion.fill(0.35);
    grid.seal_rim();
    grid
}

fn run(grid: &mut Grid, kind: Kind, ticks: usize, seed: u32) -> Value {
    let pass = Pass::new(kind, 40, 4., 0, 0, 96, 90);
    replay(grid, &[pass], seed, ticks, "cpu").unwrap().remove(0)
}

#[test]
fn compositional_brushes_preserve_open_ground_and_rotate_with_the_bearing() {
    let brush = |kind, form, spread, bearing| {
        let mut op = Pass::new(kind, 25, 3., 0, 0, 96, bearing);
        op.form = form;
        op.spread = spread;
        op.flowering = kind == Kind::Herbs;
        assert!(op.valid());
        let mut g = soil();
        replay(&mut g, &[op], 41, 25, "cpu").unwrap();
        g
    };
    let glade = brush(Kind::Forest, Form::Glade, 1.4, 0);
    assert!(glade.ecology.plants.len() > 5);
    assert!(glade.ecology.plants.iter().all(|(&i, p)| {
        let (x, z) = glade.pos(i);
        (x + p.offset_m[0]).hypot(z + p.offset_m[1]) > 0.56 * 96.
    }));
    for (heading, east_west) in [(0, false), (90, true)] {
        let trees = brush(Kind::Forest, Form::Avenue, 1., heading);
        let sides: Vec<_> = trees
            .ecology
            .plants
            .iter()
            .map(|(&i, p)| {
                let (x, z) = trees.pos(i);
                let (x, z) = (x + p.offset_m[0], z + p.offset_m[1]);
                if east_west {
                    z
                } else {
                    x
                }
            })
            .collect();
        assert!(sides.iter().any(|&v| v < 0.) && sides.iter().any(|&v| v > 0.));
        assert!(sides.iter().all(|v| (25. ..55.).contains(&v.abs())));
    }
    let narrow = brush(Kind::Herbs, Form::Ring, 0.6, 90);
    let wide = brush(Kind::Herbs, Form::Ring, 1.6, 90);
    assert_eq!(wide.ecology.herbs[CENTER], 0.);
    assert_eq!(wide.ecology.flowers[CENTER], 0.);
    assert!(
        wide.ecology.flowers.iter().copied().sum::<f32>()
            > 2. * narrow.ecology.flowers.iter().copied().sum::<f32>()
    );
    assert!(wide
        .ecology
        .flowers
        .iter()
        .zip(&wide.ecology.herbs)
        .all(|(&f, &h)| f >= 0. && f <= h));
    let ribbon = brush(Kind::Herbs, Form::Ribbon, 1., 90);
    assert!(ribbon.ecology.flowers[CENTER] > 0.2);
}

#[test]
fn directed_stems_keep_their_shape_and_shore_forms_carry_real_sediment() {
    let mut op = Pass::new(Kind::GiantTree, 20, 4., 0, 0, 96, 123);
    op.form = Form::Windswept;
    let mut narrow = soil();
    replay(&mut narrow, &[op.clone()], 41, 20, "cpu").unwrap();
    let mut wide = soil();
    op.spread = 1.5;
    replay(&mut wide, &[op.clone()], 41, 20, "cpu").unwrap();
    let plant = &wide.ecology.plants[&CENTER];
    assert_eq!((plant.form, plant.bearing), (Form::Windswept, 237));
    assert_eq!(plant.height, narrow.ecology.plants[&CENTER].height);
    assert!((plant.radius / narrow.ecology.plants[&CENTER].radius - 1.5).abs() < 0.001);
    let mut coast = soil();
    for i in 0..coast.bed.len() {
        coast.bed[i] = coast.pos(i).0 * 0.045;
    }
    let mut deposits = Vec::new();
    op.kind = Kind::Beach;
    op.bearing = 0;
    for form in [Form::Natural, Form::Bars, Form::Crescent] {
        let mut g = coast.clone();
        op.form = form;
        let result = replay(&mut g, &[op.clone()], 41, 5, "cpu").unwrap();
        let added = result[0]["added_m3"].as_f64().unwrap();
        let volume: f64 = g.ecology.sand.iter().map(|&v| f64::from(v) * 16.).sum();
        assert!(added > 0. && (volume - added).abs() < 0.01);
        deposits.push(g.ecology.sand);
    }
    assert_ne!(deposits[1], deposits[2]);
    assert!(
        deposits[1].iter().filter(|&&d| d > 0.).count()
            < deposits[0].iter().filter(|&&d| d > 0.).count()
    );
    op.form = Form::Weeping;
    assert!(!op.valid());
}

#[test]
fn giants_develop_from_a_single_seed_and_keep_canopies_above_ground() {
    for kind in [Kind::GiantTree, Kind::GiantMushroom] {
        let mut early = soil();
        let mut mature = early.clone();
        run(&mut early, kind, 2, 17);
        let report = run(&mut mature, kind, 40, 17);
        let young = &early.ecology.plants[&CENTER];
        let old = &mature.ecology.plants[&CENTER];
        assert_eq!((young.stage, old.stage), (0, 2));
        assert!(old.height > young.height * 5.);
        assert!(old.radius / old.height > young.radius / young.height);
        let count = if kind == Kind::GiantTree { 1 } else { 6 };
        assert_eq!(early.ecology.plants.len(), 1);
        assert_eq!(report["plants_established"], count);
        let total_height: f64 = mature
            .ecology
            .plants
            .values()
            .map(|p| f64::from(p.height))
            .sum();
        assert!((report["stem_height_gain_m"].as_f64().unwrap() - total_height).abs() < 0.0001);
        let tissue = if kind == Kind::GiantTree {
            &mature.roots
        } else {
            &mature.mycelium
        };
        assert!(tissue[CENTER] > 0.);
        assert!((mature.top(CENTER) - 10. - tissue[CENTER]).abs() < 1e-5);
        assert_eq!(
            mature.voxel(CENTER, mature.top(CENTER) + old.height * 0.5),
            0
        );

        let mut masked = soil();
        masked.active[CENTER] = false;
        run(&mut masked, kind, 40, 17);
        assert!(masked.ecology.plants.is_empty());
        let mut flooded = soil();
        flooded.water[CENTER] = 2.;
        run(&mut flooded, kind, 40, 17);
        assert!(flooded.ecology.plants.is_empty());
    }
}

#[test]
fn forests_establish_in_cohorts_and_herbs_respond_to_the_crown_and_substrate() {
    let mut initial = soil();
    for i in 0..initial.bed.len() {
        if initial.pos(i).0 < -20. {
            initial.bed[i] = -1.;
        }
    }
    let mut forest = initial.clone();
    let mut early = initial.clone();
    let mut repeat = initial.clone();
    let mut other = initial.clone();
    run(&mut early, Kind::Forest, 1, 41);
    run(&mut forest, Kind::Forest, 30, 41);
    run(&mut repeat, Kind::Forest, 30, 41);
    run(&mut other, Kind::Forest, 30, 42);
    let plants = |g: &Grid| serde_json::to_value(&g.ecology.plants).unwrap();
    assert_eq!(plants(&forest), plants(&repeat));
    assert_ne!(plants(&forest), plants(&other));
    assert!(forest.ecology.plants.len() > early.ecology.plants.len());
    assert!(forest.ecology.plants.keys().all(|&i| initial.bed[i] > 0.));
    assert_eq!(forest.heights(), initial.heights());

    let mut sunny = initial.clone();
    let mut shady = initial.clone();
    run(&mut shady, Kind::GiantTree, 40, 41);
    run(&mut shady, Kind::Herbs, 3, 41);
    let report = run(&mut sunny, Kind::Herbs, 3, 41);
    assert!(sunny.ecology.herbs[CENTER + 1] > 1.5 * shady.ecology.herbs[CENTER + 1]);
    let cover = &sunny.ecology.herbs;
    assert!(cover
        .iter()
        .enumerate()
        .all(|(i, h)| (0. ..=1.).contains(h) && (initial.bed[i] > 0. || *h == 0.)));
    let area: f64 = cover.iter().map(|&v| f64::from(v) * 16.).sum();
    assert!((area - report["cover_gain_m2"].as_f64().unwrap()).abs() < 0.001);
}

#[test]
fn shore_deposition_and_wind_conserve_the_mobile_sand_tracer() {
    let mut coast = soil();
    for i in 0..coast.bed.len() {
        coast.bed[i] = (i % coast.width) as f32 * 0.25 - 7.;
        if i / coast.width == 26 {
            coast.active[i] = false;
        }
    }
    let report = run(&mut coast, Kind::Beach, 5, 41);
    let volume = |g: &Grid| {
        g.ecology
            .sand
            .iter()
            .map(|&v| f64::from(v) * 16.)
            .sum::<f64>()
    };
    let supplied = volume(&coast);
    assert!(supplied > 0.);
    assert!((supplied - report["added_m3"].as_f64().unwrap()).abs() < 0.001);
    assert_eq!(coast.ecology.sand[26 * coast.width + 28], 0.);
    let sand = coast.ecology.sand.clone();
    let i = sand.iter().position(|&s| s > 0.1).unwrap();
    assert_eq!(coast.surface_material(i), 1);
    assert_eq!(coast.voxel(i, coast.top(i) - 0.05), 2);
    run(&mut coast, Kind::Wind, 10, 41);
    assert_ne!(coast.ecology.sand, sand);
    assert!((volume(&coast) - supplied).abs() < 0.01);
    assert!(coast
        .ecology
        .sand
        .iter()
        .enumerate()
        .all(|(i, &v)| v >= 0. && v <= coast.sediment[i] - coast.ash[i]));
    for height in [-0.5, 0.5] {
        let mut plain = soil();
        plain.bed.fill(height);
        run(&mut plain, Kind::Beach, 20, 41);
        assert!(plain.ecology.sand.is_empty());
    }
}
