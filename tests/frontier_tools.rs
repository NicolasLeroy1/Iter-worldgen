use iter_worldgen::{
    grid::Grid,
    process::replay,
    recipe::{Form, Kind, Pass},
    voxel::{sample, Window},
};

fn plain() -> Grid {
    let mut g = Grid::empty(41, 41, 8.);
    g.bed.fill(20.);
    g.rain.fill(1.);
    g.seal_rim();
    g
}

#[test]
fn a_dune_moves_the_existing_sand_in_the_authored_direction() {
    let mut g = plain();
    let centre = 20 * g.width + 20;
    g.ecology.sand = vec![0.; g.bed.len()];
    g.ecology.sand[centre] = 4.;
    g.sediment[centre] = 4.;
    let brush = Pass::new(Kind::Dune, 7, 3., 0, 0, 155, 90);
    let report = replay(&mut g, &[brush], 9, 7, "cpu").unwrap();
    assert!(report[0]["transport_m3_m"].as_f64().unwrap() > 0.);
    assert!((g.ecology.sand.iter().sum::<f32>() - 4.).abs() < 0.0001);
    let moment: f32 = g
        .ecology
        .sand
        .iter()
        .enumerate()
        .map(|(i, d)| g.pos(i).0 * d)
        .sum();
    assert!(moment > 4. * g.pitch);
}

#[test]
fn a_crystal_in_the_host_horizon_samples_as_the_same_material_at_finer_pitch() {
    let mut g = plain();
    let brush = Pass::new(Kind::Crystal, 12, 4., 0, 0, 100, 90);
    let report = replay(&mut g, &[brush], 9, 12, "cpu").unwrap();
    assert!(report[0]["mineral_cells"].as_u64().unwrap() > 2);
    let y = 19.;
    let at = g.voxel(20 * g.width + 20, y);
    assert_eq!(at, 22);
    for pitch in [1., 0.125] {
        assert_eq!(
            sample(
                &g,
                Window {
                    origin: [0., f64::from(y), 0.],
                    size: [1; 3],
                    pitch
                }
            )
            .unwrap(),
            [at]
        );
    }
}

#[test]
fn succession_needs_a_seed_source_and_preserves_established_trees() {
    let mut g = plain();
    let regrow = Pass::new(Kind::Succession, 18, 3., 0, 0, 145, 0);
    let empty = replay(&mut g, std::slice::from_ref(&regrow), 19, 18, "cpu").unwrap();
    assert_eq!(empty[0]["plants_established"], 0);
    let forest = Pass::new(Kind::Forest, 15, 3., 0, 0, 75, 0);
    replay(&mut g, &[forest], 19, 15, "cpu").unwrap();
    let old: Vec<_> = g
        .ecology
        .plants
        .iter()
        .map(|(&i, p)| (i, p.id.clone()))
        .collect();
    let grown = replay(&mut g, &[regrow], 19, 18, "cpu").unwrap();
    assert!(grown[0]["plants_established"].as_u64().unwrap() > 0);
    for (i, id) in old {
        assert_eq!(g.ecology.plants[&i].id, id);
    }
}

#[test]
fn a_shoaled_harbour_retains_its_mooring_and_reports_lost_access() {
    let mut g = plain();
    for i in 0..g.bed.len() {
        g.bed[i] = g.pos(i).1 * 0.1;
    }
    let port = Pass::new(Kind::Port, 32, 3., 8, 24, 136, 0);
    replay(&mut g, &[port], 19, 32, "cpu").unwrap();
    let open = g.settlements.berths.iter().find(|b| b.navigable).unwrap();
    let id = open.vessel_id.clone();
    assert!(open.depth_m > open.draft_m);
    // Intertidal deposition raises the navigable channel to a shallow shoal.
    for bed in &mut g.bed {
        *bed = bed.max(-0.2);
    }
    let weather = Pass::new(Kind::Wind, 1, 0.1, 0, 0, 120, 0);
    replay(&mut g, &[weather], 19, 1, "cpu").unwrap();
    let shut = g
        .settlements
        .berths
        .iter()
        .find(|b| b.vessel_id == id)
        .unwrap();
    assert!(!shut.navigable && shut.depth_m < shut.draft_m);
}

#[test]
fn vine_benches_grade_real_ground_and_flooded_rows_lose_cover() {
    let mut g=plain();
    for i in 0..g.bed.len() {g.bed[i]=35.+0.10*g.pos(i).0;}
    let mut op=Pass::new(Kind::Farm,24,3.,0,0,130,35);
    op.form=Form::Vineyard;
    let budget=replay(&mut g,&[op],77,24,"cpu").unwrap().remove(0);
    assert!(budget["moved_m3"].as_f64().unwrap()>0.);
    assert!(budget["balance_m3"].as_f64().unwrap().abs()<0.02);
    assert!(budget["local_pitch_m"].as_f64().unwrap()<=2.);
    let field=g.settlements.structures.iter().find(|f| f.kind=="field").unwrap();
    let id=field.id.clone();
    let flood=Pass::new(Kind::Flood,12,6.,field.x.round() as i32,field.z.round() as i32,80,0);
    replay(&mut g,&[flood],77,12,"cpu").unwrap();
    let after=g.settlements.structures.iter().find(|f|f.id==id).unwrap().crop.as_ref().unwrap();
    assert_eq!(after.kind,"vine");
    assert!(after.health.iter().any(|&v|v<0.7));
}
