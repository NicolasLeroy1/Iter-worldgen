use super::{line, ordinate, profile, Domain, Route, Structure};
use glam::DVec2;

/// Douglas–Peucker within the corridor. This removes isolated lattice jogs
/// that would otherwise consume the tangent distance of a real switchback.
fn simplify(points: &[DVec2], tolerance: f64) -> Vec<DVec2> {
    let last = points.len() - 1;
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[last] = true;
    let mut spans = vec![(0, last)];
    while let Some((a, b)) = spans.pop() {
        let axis = points[b] - points[a];
        let length2 = axis.length_squared().max(1e-12);
        let mut largest = tolerance * tolerance;
        let mut split = None;
        for i in a + 1..b {
            let t = ((points[i] - points[a]).dot(axis) / length2).clamp(0., 1.);
            let distance = (points[a] + axis * t).distance_squared(points[i]);
            if distance > largest {
                largest = distance;
                split = Some(i);
            }
        }
        if let Some(i) = split {
            keep[i] = true;
            spans.extend([(a, i), (i, b)]);
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(&p, keep)| keep.then_some(p))
        .collect()
}

/// Fit tangent arcs in road-width units. Re-survey their full width and
/// vertical alignment; a blocked corner keeps its original surveyed path.
pub(super) fn align(
    points: &[[f64; 3]],
    d: &Domain,
    buildings: &[Structure],
    roads: &[Route],
    width: f64,
    ties: [Option<f64>; 2],
) -> Option<Vec<[f64; 3]>> {
    let fit = |raw: &[[f64; 3]]| profile::fit(raw, roads, width, d, ties[0], ties[1]);
    let mut corners = vec![ordinate(*points.first()?)];
    for window in points.windows(3) {
        let incoming = ordinate(window[1]) - ordinate(window[0]);
        let outgoing = ordinate(window[2]) - ordinate(window[1]);
        if incoming.dot(outgoing) > 0.
            && incoming.perp_dot(outgoing).abs() < 1e-6 * incoming.length() * outgoing.length()
        {
            continue;
        }
        corners.push(ordinate(window[1]));
    }
    if corners.len() == 1 {
        return fit(points);
    }
    corners.push(ordinate(*points.last()?));
    let simpler = simplify(&corners, width);
    if simpler.len() < corners.len() {
        if let Some(fit) = curve(d, buildings, width, &simpler).and_then(|v| fit(&v)) {
            return Some(fit);
        }
    }
    curve(d, buildings, width, &corners)
        .and_then(|v| fit(&v))
        .or_else(|| fit(points))
}

fn curve(
    d: &Domain,
    buildings: &[Structure],
    width: f64,
    corners: &[DVec2],
) -> Option<Vec<[f64; 3]>> {
    let mut path = vec![corners[0]];
    let mut demands = vec![0.; corners.len()];
    for (i, bend) in corners.windows(3).enumerate() {
        let u = bend[1] - bend[0];
        let v = bend[2] - bend[1];
        let angle = u.perp_dot(v).atan2(u.dot(v)).abs();
        demands[i + 1] = (2. * width * (angle * 0.5).tan()).min(u.length().min(v.length()));
    }
    for (i, bend) in corners.windows(3).enumerate() {
        let (a, b) = (bend[1] - bend[0], bend[2] - bend[1]);
        let (Some(u), Some(v)) = (a.try_normalize(), b.try_normalize()) else {
            continue;
        };
        let turn = u.perp_dot(v).atan2(u.dot(v));
        let tan = (turn.abs() / 2.).tan();
        // Neighbouring fillets share their common tangent in proportion to
        // each turn's sweep. A shallow bend need not consume half the block.
        let desire = demands[i + 1];
        let tangent = desire
            .min(a.length() * desire / (demands[i] + desire).max(1e-10))
            .min(b.length() * desire / (demands[i + 2] + desire).max(1e-10));
        if tan < 0.015 || tangent < 0.10 || tangent / tan < width * 0.52 {
            path.push(bend[1]);
            continue;
        }
        let radius = tangent / tan;
        let first = bend[1] - u * tangent;
        let center = first + u.perp() * radius * turn.signum();
        let radial = first - center;
        let divisions = (turn.abs() / 15_f64.to_radians()).ceil() as usize;
        for i in 0..=divisions {
            let (s, c) = (turn * i as f64 / divisions as f64).sin_cos();
            path.push(center + radial * c + radial.perp() * s);
        }
    }
    path.push(*corners.last()?);
    let mut raw = Vec::new();
    for pair in path.windows(2) {
        if pair[0].distance_squared(pair[1]) < 1e-8 {
            continue;
        }
        let part = line(d, buildings, pair[0], pair[1], false, width)?;
        raw.extend(part.into_iter().skip(usize::from(!raw.is_empty())));
    }
    Some(raw)
}
