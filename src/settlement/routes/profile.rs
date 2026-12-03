//! Vertical alignment of a surveyed lane. Endpoints, junctions and deck
//! landings are load-bearing ties to the rest of the access network.
use super::{ordinate, Domain, Route, ROAD_SURFACE_M};
use crate::voxel::column;
use glam::DVec2;
use std::collections::BTreeMap;

/// The horizontal survey will assign each leaf to the nearest centreline
/// segment. A switchback may therefore try to pave one voxel at two heights.
/// Predict the support at the station on the requested roadbed grid.
fn compatible(points: &[[f64; 3]], stations: &[Station], width: f64, d: &Domain) -> bool {
    let mut segments: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, pair) in points.windows(2).enumerate() {
        let a = ordinate(pair[0]);
        let b = ordinate(pair[1]);
        let low = ((a.min(b) - width * 0.5) / width).floor().as_i64vec2();
        let high = ((a.max(b) + width * 0.5) / width).floor().as_i64vec2();
        for z in low.y..=high.y {
            for x in low.x..=high.x {
                segments.entry((x, z)).or_default().push(i);
            }
        }
    }
    let pitch = f64::from(d.g.pitch);
    let divisions = (pitch / d.road_resolution_m)
        .ceil()
        .max(1.)
        .log2()
        .ceil()
        .exp2();
    let spacing = pitch / divisions;
    for (i, &point) in points.iter().enumerate() {
        let at = ordinate(point);
        let bin = (at / width).floor().as_i64vec2();
        let nearby = &segments[&(bin.x, bin.y)];
        if nearby.iter().all(|&j| j == i || j + 1 == i) {
            continue;
        }
        let Some(cell) = crate::settlement::cell(d.g, at) else {
            return false;
        };
        let corner = DVec2::from_array(column::corner(d.g, cell));
        let offset = at - corner;
        let mut low = (offset / spacing).floor() * spacing;
        let mut high = low + spacing;
        if column::detailed(d.g, cell) {
            for (k, axis) in column::axes(d.g, cell).iter().enumerate() {
                let edge = axis
                    .partition_point(|v| *v <= offset[k])
                    .clamp(1, axis.len() - 1);
                low[k] = low[k].max(axis[edge - 1]);
                high[k] = high[k].min(axis[edge]);
            }
        }
        let leaf = corner + (low + high) * 0.5;
        let mut nearest = (f64::INFINITY, i, point[1], stations[i].distance);
        for &j in nearby {
            let a = ordinate(points[j]);
            let axis = ordinate(points[j + 1]) - a;
            let t = project(leaf, a, axis);
            let error = leaf.distance_squared(a + axis * t);
            if error < nearest.0 {
                nearest = (
                    error,
                    j,
                    points[j][1] + t * (points[j + 1][1] - points[j][1]),
                    stations[j].distance + t * axis.length(),
                );
            }
        }
        if nearest.1 == i
            || nearest.1 + 1 == i
            || (stations[i].distance - nearest.3).abs() <= width * 0.5
        {
            continue;
        }
        let grade = points[i.saturating_sub(1)..=(i + 1).min(points.len() - 1)]
            .iter()
            .map(|&q| (q[1] - point[1]).abs() / ordinate(q).distance(at).max(1e-8))
            .fold(0., f64::max);
        if (point[1] - nearest.2).abs() > 0.08 + grade * leaf.distance(at) {
            return false;
        }
    }
    true
}

struct Station {
    p: [f64; 3],
    distance: f64,
    tie: Option<f64>,
}

fn project(p: DVec2, a: DVec2, v: DVec2) -> f64 {
    ((p - a).dot(v) / v.length_squared().max(1e-12)).clamp(0., 1.)
}

fn stations(points: &[[f64; 3]], roads: &[Route]) -> Vec<Station> {
    let (low, high) = points.iter().map(|&p| ordinate(p)).fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(p), hi.max(p)),
    );
    let segments: Vec<_> = roads
        .iter()
        .filter(|r| r.kind == "road" && r.damage < 0.65)
        .flat_map(|r| r.points.windows(2).map(move |seg| (seg, r.width_m * 0.5)))
        .filter(|(seg, half)| {
            let (a, b) = (ordinate(seg[0]), ordinate(seg[1]));
            !low.cmpgt(a.max(b) + DVec2::splat(*half)).any()
                && !high.cmplt(a.min(b) - DVec2::splat(*half)).any()
        })
        .collect();
    let mut result = Vec::new();
    let mut distance = 0.;
    for (index, pair) in points.windows(2).enumerate() {
        let a = ordinate(pair[0]);
        let b = ordinate(pair[1]);
        let v = b - a;
        let length = v.length();
        if length < 1e-8 {
            continue;
        }
        let mut stops = vec![(0., None)];
        if index + 2 == points.len() {
            stops.push((1., None));
        }
        let mut nearest = [(f64::INFINITY, None); 2];
        for &(segment, half) in &segments {
            let c = ordinate(segment[0]);
            let d = ordinate(segment[1]);
            if a.min(b).cmpgt(c.max(d) + DVec2::splat(half)).any()
                || a.max(b).cmplt(c.min(d) - DVec2::splat(half)).any()
            {
                continue;
            }
            let u = d - c;
            let height = |s: f64| segment[0][1] + s * (segment[1][1] - segment[0][1]);
            for (end, p) in [a, b].into_iter().enumerate() {
                let fraction = project(p, c, u);
                let dist = p.distance_squared(c + fraction * u);
                if dist <= half * half && dist < nearest[end].0 {
                    nearest[end] = (dist, Some(height(fraction)));
                }
            }
            let cross = v.perp_dot(u);
            if cross.abs() > 1e-8 {
                let t = (c - a).perp_dot(u) / cross;
                let s = (c - a).perp_dot(v) / cross;
                if (-1e-7..=1.0000001).contains(&t) && (-1e-7..=1.0000001).contains(&s) {
                    stops.push((t.clamp(0., 1.), Some(height(s.clamp(0., 1.)))));
                }
            } else if (c - a).perp_dot(v).abs() <= 1e-5 * length {
                // Collinear overlap also has to keep the older lane's grade.
                for p in [a, b, c, d] {
                    let t = project(p, a, v);
                    let s = project(p, c, u);
                    if (a + v * t).distance_squared(c + u * s) < 1e-9 {
                        stops.push((t, Some(height(s))));
                    }
                }
            }
        }
        if nearest[0].1.is_some() {
            stops.push((0., nearest[0].1));
        }
        if index + 2 == points.len() && nearest[1].1.is_some() {
            stops.push((1., nearest[1].1));
        }
        stops.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        for (t, tie) in stops {
            let at = distance + t * length;
            if let Some(last) = result
                .last_mut()
                .filter(|s: &&mut Station| (s.distance - at).abs() < 1e-5)
            {
                last.tie = tie.or(last.tie);
                continue;
            }
            let p = if t == 1. { b } else { a + v * t };
            result.push(Station {
                p: [p.x, pair[0][1] + t * (pair[1][1] - pair[0][1]), p.y],
                distance: at,
                tie,
            });
        }
        distance += length;
    }
    result
}

pub(super) fn fit(
    points: &[[f64; 3]],
    roads: &[Route],
    width: f64,
    d: &Domain,
    entry: Option<f64>,
    exit: Option<f64>,
) -> Option<Vec<[f64; 3]>> {
    let mut samples = stations(points, roads);
    if samples.len() < 2 {
        return None;
    }
    let last = samples.len() - 1;
    for (i, deck) in [(0, entry), (last, exit)] {
        let s = &mut samples[i];
        if deck.zip(s.tie).is_some_and(|(a, b)| (a - b).abs() > 1e-4) {
            return None;
        }
        s.tie = Some(deck.or(s.tie).unwrap_or(s.p[1]));
    }
    // Clip the allowed elevation interval backwards from all fixed ties.
    // A forward pass then chooses the smoothed survey height within it.
    let capacity = (width * 0.50).max(f64::from(d.g.pitch) * 0.25);
    let mut limits = Vec::with_capacity(samples.len());
    for s in &samples {
        limits.push(
            s.tie
                .map(|y| (y, y))
                .unwrap_or((s.p[1] - capacity, s.p[1] + capacity)),
        );
    }
    for i in (0..last).rev() {
        let rise = d.max_road_grade * (samples[i + 1].distance - samples[i].distance);
        limits[i].0 = limits[i].0.max(limits[i + 1].0 - rise);
        limits[i].1 = limits[i].1.min(limits[i + 1].1 + rise);
        if limits[i].0 > limits[i].1 + 1e-7 {
            return None;
        }
    }
    let window = (f64::from(d.g.pitch) * 1.5).max(width * 2.);
    let mut result = Vec::with_capacity(samples.len());
    let mut previous = samples[0].tie?;
    for (i, s) in samples.iter().enumerate() {
        let low = samples.partition_point(|p| p.distance < s.distance - window);
        let high = samples.partition_point(|p| p.distance <= s.distance + window);
        let (sum, weight) =
            samples[low..high]
                .iter()
                .enumerate()
                .fold((0., 0.), |(sum, weight), (k, p)| {
                    let j = low + k;
                    let span = (samples[(j + 1).min(last)].distance
                        - samples[j.saturating_sub(1)].distance)
                        * 0.5;
                    let w = span * (1. - (p.distance - s.distance).abs() / window).max(0.);
                    (sum + w * p.p[1], weight + w)
                });
        let rise = d.max_road_grade * (s.distance - samples[i.saturating_sub(1)].distance);
        let (lo, hi) = (
            limits[i].0.max(previous - rise),
            limits[i].1.min(previous + rise),
        );
        if lo > hi + 1e-7 {
            return None;
        }
        previous = s
            .tie
            .unwrap_or_else(|| (sum / weight.max(1e-12)).clamp(lo, hi.max(lo)));
        result.push([s.p[0], previous, s.p[2]]);
    }
    for pair in result.windows(2) {
        let a = ordinate(pair[0]);
        let b = ordinate(pair[1]);
        let lateral = (b - a).try_normalize()?.perp() * (width * 0.5);
        for endpoint in pair {
            let bed = endpoint[1] - ROAD_SURFACE_M;
            if bed <= 0.1 {
                return None;
            }
            for across in [-1., 0., 1.] {
                let p = ordinate(*endpoint) + across * lateral;
                let site = d.dry(p)?;
                if bed < site.ground
                    && (column::detailed(d.g, site.cell) || !d.g.caves[site.cell].is_empty())
                {
                    let [x, z] = column::corner(d.g, site.cell);
                    let solid = column::spans(d.g, site.cell, p.x - x, p.y - z);
                    if bed < solid.last()?[0] + 0.3 {
                        return None;
                    }
                }
            }
        }
    }
    compatible(&result, &samples, width, d).then_some(result)
}
