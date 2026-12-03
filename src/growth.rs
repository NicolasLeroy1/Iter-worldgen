//! Select the structural tree or the near-surface tissue model at the planting site.
use crate::{
    grid::Grid,
    recipe::{Kind, Pass},
};
pub(crate) fn advance(
    g: &mut Grid,
    op: &Pass,
    weights: &[f32],
    tick: usize,
    seed: u32,
) -> (f64, f64, f64) {
    let [cx, cz] = g.local_point(op.x, op.z);
    let col = ((cx - g.origin[0]) / g.pitch).round() as isize;
    let row = ((cz - g.origin[1]) / g.pitch).round() as isize;
    if col < 0 || row < 0 || col as usize >= g.width || row as usize >= g.height {
        return (0., 0., 0.);
    }
    let source = row as usize * g.width + col as usize;
    if !g.active[source] || weights[source] <= 0. {
        return (0., 0., 0.);
    }

    let woody = matches!(op.kind, Kind::Roots | Kind::GiantTree);
    let plant = matches!(op.kind, Kind::GiantTree | Kind::GiantMushroom);
    let species = if woody {
        crate::ecology::Species::Tree
    } else {
        crate::ecology::Species::Mushroom
    };
    if plant {
        let (x, z) = g.pos(source);
        let offset = [cx - x, cz - z];
        let Some(stem) = g
            .ecology
            .at(source, offset)
            .filter(|p| p.species == species)
        else {
            return (0., 0., 0.);
        };
        if crate::ecology::habitat_at(g, source, offset) == 0. {
            return (0., 0., 0.);
        }
        if op.kind == Kind::GiantTree && stem.crown.is_some() {
            let (heave, voids) = crate::tree::deform(g, source, offset, weights);
            return (heave, voids, 0.);
        }
    }
    let area = f64::from(g.pitch).powi(2);
    let b = crate::process::surface::advance(g, op, weights, tick, seed);
    (b.heave / area, 0., b.projection)
}
