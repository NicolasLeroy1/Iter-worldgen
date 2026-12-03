//! Contact geometry shared by fluid faces, mesh export and volumetric edits.
use super::detail::Column;
use crate::grid::Grid;

pub(crate) fn corner(g: &Grid, i: usize) -> [f64; 2] {
    let [x, z] = g.world_origin(true);
    let p = f64::from(g.pitch);
    [x + (i % g.width) as f64 * p, z + (i / g.width) as f64 * p]
}

pub(crate) fn sorted(values: &mut Vec<f64>) {
    values.sort_unstable_by(f64::total_cmp);
    values.dedup();
}

pub(crate) fn detailed(g: &Grid, i: usize) -> bool {
    g.refinement.contains_key(&i)
        || g.fractures.contains_key(&i)
        || g.dissolution.contains_key(&i)
        || g.detail.contains_key(&i)
        || g.substrate.as_ref().is_some_and(|s| s.touches(i))
}

/// Keep a requested dyadic level as a lazy rule. Homogeneous rock at depth
/// incurs no per-voxel allocation. Refining a different brush preserves detail.
pub(crate) fn refine(g: &mut Grid, cells: &[usize], target: f32) -> Result<f32, String> {
    let ratio = f64::from(g.pitch) / f64::from(target);
    let divisions = (ratio.ceil().max(1.) as usize)
        .checked_next_power_of_two()
        .ok_or("Resolution exceeds the addressable terrain")?;
    let error="This brush exceeds one million local footprints. Reduce its radius or increase resolution_m.";
    if divisions == 1 {
        return Ok(g.pitch);
    }
    let count = divisions.checked_mul(divisions).ok_or(error)?;
    let mut total = g.refinement.values().map(|n| n * n).sum::<usize>();
    for i in cells {
        let old = g.refinement.get(i).copied().unwrap_or(0);
        total = total
            .checked_add(count.saturating_sub(old * old))
            .filter(|n| *n <= 1_048_576)
            .ok_or(error)?;
    }
    for &i in cells {
        let rule = g.refinement.entry(i).or_insert(1);
        *rule = (*rule).max(divisions);
    }
    Ok(g.pitch / divisions as f32)
}
fn levels(g: &Grid, i: usize) -> impl Iterator<Item = f64> {
    let count = g.refinement.get(&i).copied().unwrap_or(1);
    let step = f64::from(g.pitch) / count as f64;
    (1..count).map(move |k| k as f64 * step)
}
pub(crate) fn axes(g: &Grid, i: usize) -> [Vec<f64>; 2] {
    let mut axes = [vec![0., g.pitch.into()], vec![0., g.pitch.into()]];
    if let Some(sub) = &g.substrate {
        sub.partition(g, i, &mut axes);
    }
    for extra in g
        .detail
        .get(&i)
        .map(|p| &p.axes)
        .into_iter()
        .chain(g.fractures.get(&i).map(|f| f.axes()))
    {
        for (values, src) in axes.iter_mut().zip(extra) {
            values.extend_from_slice(src);
        }
    }
    for values in &mut axes {
        values.extend(levels(g, i));
        sorted(values);
    }
    axes
}

/// Each strip subdivides independently. A refined branch in one corner
/// contributes no X planes to a distant strip in the same regional parcel.
pub(crate) fn strips(g: &Grid, i: usize) -> (Vec<f64>, Vec<Vec<f64>>) {
    let [_, zs] = axes(g, i);
    let rows = zs
        .windows(2)
        .map(|p| row(g, i, (p[0] + p[1]) * 0.5))
        .collect();
    (zs, rows)
}

pub(crate) fn row(g: &Grid, i: usize, z: f64) -> Vec<f64> {
    let pitch = f64::from(g.pitch);
    let mut xs = vec![0., pitch];
    if let Some(s) = &g.substrate {
        s.slice_x(g, i, z, &mut xs);
    }
    if let Some(f) = g.fractures.get(&i) {
        f.slice_x(z, pitch, &mut xs);
    }
    if let Some(p) = g.detail.get(&i) {
        xs.extend_from_slice(p.offsets.x_planes(z));
    }
    xs.extend(levels(g, i));
    sorted(&mut xs);
    xs
}

/// Exact occupied intervals for the local stratigraphy. The first interval extends
/// into the basement, even where an authored cavity is below the simulation floor.
pub(crate) fn solid(g: &Grid, i: usize, column: &Column<'_>) -> Vec<[f64; 2]> {
    let mut cuts = Vec::new();
    column.boundaries(g, i, |y| cuts.push(y));
    sorted(&mut cuts);
    let mut spans = vec![[f64::NEG_INFINITY, cuts[0]]];
    for contact in cuts.windows(2) {
        if column.material(g, i, (contact[0] + contact[1]) * 0.5) > 0 {
            let last = spans.last_mut().unwrap();
            if last[1] == contact[0] {
                last[1] = contact[1];
            } else {
                spans.push([contact[0], contact[1]]);
            }
        }
    }
    spans
}

pub(crate) fn spans(g: &Grid, i: usize, x: f64, z: f64) -> Vec<[f64; 2]> {
    let [ox, oz] = corner(g, i);
    solid(g, i, &Column::at(g, i, ox + x, oz + z))
}

pub(crate) fn centre_voids(g: &Grid, i: usize) -> Vec<[f32; 2]> {
    if !detailed(g, i) {
        return g.caves[i].clone();
    }
    let half = f64::from(g.pitch) * 0.5;
    spans(g, i, half, half)
        .windows(2)
        .map(|p| [p[0][1] as f32, p[1][0] as f32])
        .collect()
}
/// Packed rectangles, relative to their parent corner. Each header is followed
/// by bottom/top pairs for all enclosed voids, in ascending elevation.
pub(crate) fn survey(g: &Grid) -> Vec<f32> {
    let mut out = Vec::new();
    for i in 0..g.bed.len() {
        if !detailed(g, i) {
            continue;
        }
        let centre = centre_voids(g, i);
        let (zs, rows) = strips(g, i);
        for (z, xs) in zs.windows(2).zip(rows) {
            for x in xs.windows(2) {
                let bands = spans(g, i, (x[0] + x[1]) / 2., (z[0] + z[1]) / 2.);
                let top = bands.last().unwrap()[1] as f32;
                let holes = bands.windows(2).map(|w| [w[0][1] as f32, w[1][0] as f32]);
                if top == g.top(i) && holes.clone().eq(centre.iter().copied()) {
                    continue;
                }
                out.extend([
                    i as f32,
                    x[0] as f32,
                    z[0] as f32,
                    x[1] as f32,
                    z[1] as f32,
                    top,
                    (bands.len() - 1) as f32,
                ]);
                out.extend(holes.flatten());
            }
        }
    }
    out
}

/// First solid on a horizontal growth ray, as a fraction of its proposed length.
pub(crate) fn horizontal_reach(g: &Grid, start: glam::DVec3, end: glam::DVec3) -> f64 {
    use super::substrate::grid_planes;
    let [ox, oz] = g.world_origin(true);
    let pitch = f64::from(g.pitch);
    let mut cells = vec![0., 1.];
    grid_planes(&mut cells, start.x, end.x, ox, pitch, g.width);
    grid_planes(&mut cells, start.z, end.z, oz, pitch, g.height);
    sorted(&mut cells);
    for range in cells.windows(2) {
        let a = start.lerp(end, range[0]);
        let b = start.lerp(end, range[1]);
        let mid = (a + b) * 0.5;
        let (col, row) = (
            ((mid.x - ox) / pitch).floor() as isize,
            ((mid.z - oz) / pitch).floor() as isize,
        );
        if col < 0 || row < 0 || col >= g.width as isize || row >= g.height as isize {
            continue;
        }
        let i = row as usize * g.width + col as usize;
        if !detailed(g, i) {
            if g.column_voxel(i, mid.y) > 0 {
                return range[0];
            }
            continue;
        }
        let mut cuts = vec![0., 1.];
        crossings(g, i, a, b, &mut cuts);
        sorted(&mut cuts);
        for u in cuts.windows(2) {
            let at = a.lerp(b, (u[0] + u[1]) * 0.5);
            if Column::at(g, i, at.x, at.z).material(g, i, at.y) > 0 {
                return range[0] + u[0] * (range[1] - range[0]);
            }
        }
    }
    1.
}

pub(crate) fn crossings(g: &Grid, i: usize, p: glam::DVec3, q: glam::DVec3, cuts: &mut Vec<f64>) {
    if let Some(sub) = &g.substrate {
        sub.crossings(g, i, p, q, cuts);
    }
    for axes in g
        .detail
        .get(&i)
        .map(|p| &p.axes)
        .into_iter()
        .chain(g.fractures.get(&i).map(|f| f.axes()))
    {
        let [x, z] = corner(g, i);
        for (axis, origin, start, end) in [(&axes[0], x, p.x, q.x), (&axes[1], z, p.z, q.z)] {
            if start == end {
                continue;
            }
            for &cut in axis {
                let t = (origin + cut - start) / (end - start);
                if t > 0. && t < 1. {
                    cuts.push(t);
                }
            }
        }
    }
}
