use iter_worldgen::{
    grid::Grid,
    process::replay,
    recipe::{Kind, Pass},
};

fn soil() -> Grid {
    let mut g = Grid::empty(57, 57, 4.);
    g.bed.fill(10.);
    g.sediment.fill(1.);
    g.rain.fill(1.);
    g.cohesion.fill(0.35);
    g.original = g.heights();
    g.seal_rim();
    g
}

fn run(g: &mut Grid, kind: Kind, bearing: u32, ticks: usize) -> serde_json::Value {
    let pass = Pass::new(kind, 18, 2., 0, 0, 96, bearing);
    replay(g, &[pass], 41, ticks, "cpu").unwrap().remove(0)
}

fn tissue(g: &Grid, kind: Kind) -> &[f32] {
    if kind == Kind::Roots {
        &g.roots
    } else {
        &g.mycelium
    }
}

#[test]
fn planted_networks_advance_then_lift_the_surface_and_buried_contacts() {
    for kind in [Kind::Roots, Kind::Mycelium] {
        let mut initial = soil();
        let center = 28 * initial.width + 28;
        initial.caves[center] = vec![[2., 4.]];
        initial.lava[center] = 0.5;
        initial.water[center] = 3.;
        let mut early = initial.clone();
        run(&mut early, kind, 15, 1);
        let mut late = initial.clone();
        let budget = run(&mut late, kind, 15, 18);
        let grown = tissue(&late, kind);
        let occupied = |g: &Grid| {
            tissue(g, kind)
                .iter()
                .filter(|&&height| height > 0.01)
                .count()
        };
        assert!(occupied(&late) > 3 * occupied(&early));
        assert!(grown[center] > 1.);
        assert!(tissue(
            &late,
            if kind == Kind::Roots {
                Kind::Mycelium
            } else {
                Kind::Roots
            }
        )
        .iter()
        .all(|&h| h == 0.));
        assert!(budget["uplift_m3"].as_f64().unwrap() > 0.);
        assert!(budget["balance_m3"].as_f64().unwrap().abs() < 0.1);
        assert!((late.caves[center][0][0] - grown[center] - 2.).abs() < 0.001);
        assert!((late.caves[center][0][1] - grown[center] - 4.).abs() < 0.001);
        assert_eq!(late.water, initial.water);
        assert_eq!(late.lava, initial.lava);
        assert_eq!(late.sediment, initial.sediment);
        for (i, &h) in grown.iter().enumerate() {
            assert!((late.top(i) - initial.top(i) - h).abs() < 0.001);
            let (x, z) = late.pos(i);
            if x.hypot(z) >= 96. {
                assert_eq!(h, 0.);
            }
        }
    }
}

#[test]
fn protection_blocks_both_colonization_and_transmission() {
    for kind in [Kind::Roots, Kind::Mycelium] {
        let mut grid = soil();
        for row in 0..grid.height {
            grid.active[row * grid.width + 34] = false;
        }
        run(&mut grid, kind, 90, 18);
        assert!(tissue(&grid, kind)
            .chunks_exact(grid.width)
            .all(|row| row[34..].iter().all(|&h| h == 0.)));
        assert!(tissue(&grid, kind).iter().copied().sum::<f32>() > 10.);
        let mut unmasked = soil();
        run(&mut unmasked, kind, 90, 18);
        assert!(tissue(&unmasked, kind)
            .chunks_exact(grid.width)
            .any(|row| row[35..].iter().any(|&h| h > 0.01)));
    }
}

#[test]
fn root_heave_and_fungal_mat_have_distinct_footprints_and_respond_to_substrate() {
    let mut footprints = Vec::new();
    for kind in [Kind::Roots, Kind::Mycelium] {
        let mut moist = soil();
        run(&mut moist, kind, 0, 9);
        let mut dry = soil();
        dry.rain.fill(0.);
        run(&mut dry, kind, 0, 9);
        let mut hard = soil();
        hard.cohesion.fill(0.95);
        run(&mut hard, kind, 0, 9);
        let total = |g: &Grid| tissue(g, kind).iter().copied().sum::<f32>();
        assert!(total(&moist) > 1.25 * total(&dry));
        assert!(total(&moist) > 1.25 * total(&hard));
        let mut rotated = soil();
        run(&mut rotated, kind, 38, 9);
        assert_ne!(tissue(&moist, kind), tissue(&rotated, kind));
        footprints.push(
            tissue(&moist, kind)
                .iter()
                .map(|&h| h > 0.01)
                .collect::<Vec<_>>(),
        );
    }
    assert!(
        footprints[0]
            .iter()
            .zip(&footprints[1])
            .filter(|(root, mat)| root != mat)
            .count()
            > 150
    );
}

#[test]
fn removing_the_bed_removes_embedded_tissue_once() {
    let mut grid = iter_worldgen::grid::Grid::empty(17, 17, 4.);
    grid.roots[144] = 3.;
    grid.mycelium[144] = 1.;
    grid.roots[145] = 2.;
    assert_eq!(grid.detach_bed(144, 2.), 2.);
    assert_eq!((grid.roots[144], grid.mycelium[144]), (1.5, 0.5));
    assert_eq!(grid.detach_bed(144, 200.), 98.);
    assert_eq!(
        (grid.roots[144], grid.mycelium[144], grid.roots[145]),
        (0., 0., 2.)
    );
}
