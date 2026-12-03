use super::{habitat_at, unit, Plant, Species};
use crate::{
    grid::Grid,
    recipe::{hash, noise, smooth, Form, Pass},
};
use std::collections::BTreeMap;

// Keep competition in metres so two seedlings on opposite sides of a column
// boundary compete in exactly the same way as two sharing a terrain column.
const NEIGHBORHOOD: f32 = 12.;
fn bucket(x: f32, z: f32) -> (i32, i32) {
    (
        (x / NEIGHBORHOOD).floor() as i32,
        (z / NEIGHBORHOOD).floor() as i32,
    )
}

/// Establish a new cohort only within seed dispersal range of existing trees.
pub(crate) fn advance(g: &mut Grid, op: &Pass, weights: &[f32], seed: u32) -> (usize, f64) {
    let year = g.ecology.succession_year;
    g.ecology.succession_year = year.wrapping_add(1);
    let parents: Vec<_> = g
        .ecology
        .stems()
        .filter(|(i, p)| weights[*i] > 0. && p.species == Species::Tree && p.height > 7.)
        .map(|(i, p)| (i, p.offset_m, p.height, p.radius, p.variant))
        .collect();
    let mut seeds = Vec::new();
    let mut occupied: BTreeMap<_, Vec<(f32, f32, f32)>> = BTreeMap::new();
    for (i, p) in g.ecology.stems() {
        let (x, z) = g.pos(i);
        let (x, z) = (x + p.offset_m[0], z + p.offset_m[1]);
        occupied.entry(bucket(x, z)).or_default().push((
            x,
            z,
            (0.65 * p.radius).clamp(5., NEIGHBORHOOD),
        ));
    }
    let [ox, oz] = g.world_origin(false);
    for (i, offset, height, radius, variant) in parents {
        let (x, z) = g.pos(i);
        let key = hash(
            (x + offset[0]).round() as i32,
            (z + offset[1]).round() as i32,
            seed ^ variant,
        );
        let sample = hash(year as i32, height.to_bits() as i32, key);
        let angle = unit(sample) * std::f32::consts::TAU;
        let (wx, wz) = op.axis();
        let reach = (radius + height.sqrt() * 5. + 3.) * (0.55 + unit(sample.rotate_left(13)));
        let px = x + offset[0] + reach * (angle.cos() + 0.3 * wx);
        let pz = z + offset[1] + reach * (angle.sin() + 0.3 * wz);
        let col = ((px - g.origin[0]) / g.pitch).round() as isize;
        let row = ((pz - g.origin[1]) / g.pitch).round() as isize;
        if col < 0 || row < 0 || col >= g.width as isize || row >= g.height as isize {
            continue;
        }
        let j = row as usize * g.width + col as usize;
        if weights[j] <= 0. {
            continue;
        }
        let (cx, cz) = g.pos(j);
        let offset = [px - cx, pz - cz];
        let point = glam::DVec2::new(
            ox + f64::from(px - g.origin[0]),
            oz + f64::from(pz - g.origin[1]),
        );
        if g.settlements
            .structures
            .iter()
            .any(|b| b.damage < 0.7 && b.contains(point, 1.))
        {
            continue;
        }
        // Differences in exposed seedbeds persist across years. Lightly stocked
        // patches remain visible while the older cohorts begin to seed the gap.
        let seedbed = 0.08 + 0.34 * smooth(-0.65, 0.65, noise(px / 54., pz / 54., seed));
        let chance = habitat_at(g, j, offset)
            * weights[j]
            * op.strength.sqrt()
            * seedbed
            * smooth(7., 16., height);
        if unit(sample.rotate_left(21)) < chance.min(0.75) {
            let (bx, bz) = bucket(px, pz);
            if (bz - 1..=bz + 1).any(|z| {
                (bx - 1..=bx + 1).any(|x| {
                    occupied.get(&(x, z)).is_some_and(|crowns| {
                        crowns.iter().any(|&(x, z, r)| (x - px).hypot(z - pz) < r)
                    })
                })
            }) {
                continue;
            }
            occupied.entry((bx, bz)).or_default().push((px, pz, 5.));
            seeds.push((j, offset, sample));
        }
    }
    let mut gain = 0.;
    let juveniles: Vec<_> = g
        .ecology
        .stems()
        .filter(|(i, p)| weights[*i] > 0. && p.id.starts_with("regrowth-"))
        .map(|(i, p)| (i, p.id.clone(), p.offset_m))
        .collect();
    for (i, id, offset) in juveniles {
        let vitality = habitat_at(g, i, offset) * weights[i];
        let tree = g.ecology.by_id_mut(i, &id);
        let mut id_hash = seed;
        for b in id.as_bytes() {
            id_hash = hash(id_hash as i32, i32::from(*b), seed);
        }
        let variation = hash(id_hash as i32, tree.bearing as i32, seed);
        let mature = 12. + unit(variation) * 14.;
        let increment = (mature - tree.height).max(0.) * 0.12 * op.strength.sqrt() * vitality;
        tree.height += increment;
        tree.radius = tree
            .radius
            .max(tree.height * (0.25 + 0.12 * unit(variation.rotate_left(7))));
        tree.stage = u8::from(tree.height > mature * 0.18) + u8::from(tree.height > mature * 0.58);
        gain += f64::from(increment);
    }
    let mut planted = 0;
    for (cell, offset, key) in seeds {
        let ground = g.local_surface(cell, offset);
        let plant = Plant {
            species: Species::Tree,
            id: format!("regrowth-{cell}-{key}"),
            offset_m: offset,
            cap_profile: Vec::new(),
            crown: None,
            collar_ground_m: Some(ground),
            form: Form::Natural,
            biome_type: Some(super::classify_tree_biome(g, cell, ground)),
            height: 0.85,
            radius: 0.25,
            bearing: key % 360,
            variant: (key >> 12) % 2,
            stage: 0,
        };
        if let std::collections::btree_map::Entry::Vacant(slot) = g.ecology.plants.entry(cell) {
            slot.insert(plant);
        } else {
            g.ecology
                .companions
                .entry(cell)
                .or_default()
                .insert(plant.id.clone(), plant);
        }
        planted += 1;
    }
    (planted, gain)
}
