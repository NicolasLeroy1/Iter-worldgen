//! Ground access follows grades, protected ground and existing footprints. Water
//! enters the graph only as an entire bank-to-bank span, never a floating road.
mod bends;
mod profile;
use super::{
    cell, direction, ordinate, position, terrain_gradient, Domain, Route, Structure, ROAD_SURFACE_M,
};
use glam::DVec2;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

pub(super) struct Span {
    pub bridge: bool,
    pub points: Vec<[f64; 3]>,
}

const PREFERRED_GRADE: f64 = 0.09;
pub(super) const DEFAULT_MAX_GRADE: f64 = 0.16;

impl Domain<'_> {
    pub(super) fn preferred_grade(&self) -> f64 {
        PREFERRED_GRADE.min(self.max_road_grade * PREFERRED_GRADE / DEFAULT_MAX_GRADE)
    }
}

fn link_cost(distance: f64, climb: f64, bridge: bool, preferred: f64) -> f64 {
    if bridge {
        distance * 2.7 + 12.
    } else {
        // For constant rise this haul cost favours a 1:11 traverse.
        let grade = climb / distance.max(1e-8);
        distance * (1. + (grade / preferred).powi(2))
    }
}

pub(super) fn path_cost(path: &[Span], preferred: f64) -> f64 {
    path.iter()
        .map(|span| {
            let distance = |p: &[[f64; 3]]| ordinate(p[0]).distance(ordinate(p[1]));
            if span.bridge {
                link_cost(
                    span.points.windows(2).map(distance).sum(),
                    0.,
                    true,
                    preferred,
                )
            } else {
                span.points
                    .windows(2)
                    .map(|p| link_cost(distance(p), (p[1][1] - p[0][1]).abs(), false, preferred))
                    .sum()
            }
        })
        .sum()
}

/// Keep the artist's heading on gentle terrain. On a hillside retain its
/// uphill/downhill sense, but traverse the contour to gain height gradually.
pub(super) fn street_bearing(d: &Domain, start: DVec2, requested: f64) -> f64 {
    let desired = direction(requested);
    let gradient = terrain_gradient(d.g, start);
    let grade = desired.dot(gradient);
    if grade.abs() <= d.preferred_grade() {
        return requested;
    }
    let uphill = gradient.normalize();
    let contour = uphill.perp();
    let climb = grade.signum() * d.preferred_grade() / gradient.length();
    let traverse = desired.dot(contour).signum() * (1. - climb * climb).sqrt();
    let axis = contour * traverse + uphill * climb;
    axis.x.atan2(-axis.y).to_degrees()
}

fn obstructed(
    g: &crate::grid::Grid,
    buildings: &[Structure],
    at: DVec2,
    clearance: f64,
    ground: f64,
) -> bool {
    if buildings.iter().any(|b| {
        !matches!(b.kind, "quay" | "pier")
            && b.contains(at, clearance)
            && (b.kind != "refuge" || b.base_m + b.height_m + 0.3 >= ground)
    }) {
        return true;
    }
    let [wx, wz] = g.world_origin(false);
    g.ecology.stems().any(|(i, p)| {
        if p.crown.is_none() {
            return false;
        }
        let (px, pz) = g.pos(i);
        let trunk = DVec2::new(
            wx + f64::from(px - g.origin[0] + p.offset_m[0]),
            wz + f64::from(pz - g.origin[1] + p.offset_m[1]),
        );
        let trunk_r = (f64::from(p.height) * 0.04).clamp(1.2, 18.0);
        trunk.distance(at) < trunk_r + clearance
    })
}

fn line(
    d: &Domain,
    buildings: &[Structure],
    a: DVec2,
    b: DVec2,
    bridge: bool,
    width: f64,
) -> Option<Vec<[f64; 3]>> {
    let delta = b - a;
    let length = delta.length();
    let normal = delta.try_normalize().unwrap_or(DVec2::X).perp() * (width * 0.5);
    let interval = (f64::from(d.g.pitch) / 2.).clamp(0.8, 5.);
    let count = (length / interval).ceil().max(1.) as usize;
    let mut surface = Vec::with_capacity(count + 1);
    let mut deck = f64::NEG_INFINITY;
    let mut wet = false;
    let mut old: Option<(usize, f64)> = None;
    for k in 0..=count {
        let p = if k == count {
            b
        } else {
            a + delta * (k as f64 / count as f64)
        };
        let s = d.open(p)?;
        for side in [p - normal, p + normal] {
            let edge = d.open(side)?;
            if !bridge && (edge.wet() || !d.g.sea_dry(edge.ground)) {
                return None;
            }
        }
        if obstructed(d.g, buildings, p, width * 0.5, s.ground) {
            return None;
        }
        if s.wet() || !d.g.sea_dry(s.ground) {
            if !bridge || k == 0 || k == count || s.head - s.ground > 20. {
                return None;
            }
            wet = true;
            deck = deck.max(s.head + 1.6);
        } else {
            if !bridge
                && old.is_some_and(|(previous, h)| {
                    // Coarse survey columns represent a full cell of climbing distance.
                    // Detail within one column retains the finer lane-sampling distance.
                    let step = if previous == s.cell {
                        length / count as f64
                    } else {
                        f64::from(d.g.pitch).max(length / count as f64)
                    };
                    (s.ground - h).abs() > 0.6 + step * 0.46
                })
            {
                return None;
            }
            deck = deck.max(s.ground + 0.20);
        }
        old = Some((s.cell, s.ground));
        surface.push([p.x, s.ground + ROAD_SURFACE_M, p.y]);
    }
    if bridge {
        if !wet || deck - surface[0][1] > 4. || deck - surface[count][1] > 4. {
            return None;
        }
        // A straight, level deck retains the shore anchors and a wet midspan.
        return Some(vec![
            [a.x, deck, a.y],
            [(a.x + b.x) * 0.5, deck, (a.y + b.y) * 0.5],
            [b.x, deck, b.y],
        ]);
    }
    Some(surface)
}

pub(super) fn street(
    d: &Domain,
    buildings: &[Structure],
    roads: &[Route],
    a: DVec2,
    b: DVec2,
    width: f64,
) -> Option<Span> {
    let points = line(d, buildings, a, b, false, width)?;
    Some(Span {
        bridge: false,
        points: profile::fit(&points, roads, width, d, None, None)?,
    })
}

/// Survey direct and two-leg traverses. Reuse this for landings so the
/// approach can follow a contour independently of the course of the bridge.
fn traverse(
    d: &Domain,
    buildings: &[Structure],
    roads: &[Route],
    ends: [DVec2; 2],
    ties: [Option<f64>; 2],
    radius: f64,
) -> Option<(f64, Span)> {
    let [start, end] = ends;
    let delta = end - start;
    let side = delta.try_normalize()?.perp();
    let reach = radius.min(delta.length() * 1.8);
    let mut best = None;
    for offset in [0., 0.25, -0.25, 0.55, -0.55, 1., -1.] {
        let raw = if offset == 0. {
            line(d, buildings, start, end, false, 4.5)
        } else {
            let bend = (end + start) * 0.5 + side * (reach * offset);
            line(d, buildings, start, bend, false, 4.5).and_then(|mut raw| {
                raw.extend(
                    line(d, buildings, bend, end, false, 4.5)?
                        .into_iter()
                        .skip(1),
                );
                Some(raw)
            })
        };
        let Some(fit) = raw.and_then(|v| bends::align(&v, d, buildings, roads, 4.5, ties)) else {
            continue;
        };
        let span = Span {
            bridge: false,
            points: fit,
        };
        let cost = path_cost(std::slice::from_ref(&span), d.preferred_grade());
        if best.as_ref().is_none_or(|(price, _)| cost < *price) {
            best = Some((cost, span));
        }
        if cost <= delta.length() * 1.12 {
            break;
        }
    }
    best
}

#[derive(Clone, Copy)]
struct Banks {
    from: DVec2,
    axis: DVec2,
    length: f64,
    near: f64,
    far: f64,
}

impl Banks {
    /// A single, continuous wet channel between two dry landings.
    fn survey(d: &Domain, from: DVec2, axis: DVec2, length: f64) -> Option<Self> {
        let count = (length / (f64::from(d.g.pitch) * 0.4).clamp(1., 5.)).ceil() as usize;
        let step = length / count.max(1) as f64;
        let mut wet = None;
        let mut far = None;
        for k in 0..=count {
            let at = k as f64 * step;
            let s = d.open(from + axis * at)?;
            if s.wet() || !d.g.sea_dry(s.ground) {
                if k == 0 || far.is_some() {
                    return None;
                }
                wet.get_or_insert(at - step);
            } else if wet.is_some() {
                far.get_or_insert(at);
            }
        }
        Some(Self {
            from,
            axis,
            length,
            near: wet?,
            far: far?,
        })
    }
    fn middle(self) -> DVec2 {
        self.from + self.axis * ((self.near + self.far) * 0.5)
    }
}

/// Wet midspan with both landings on surveyed ground. A longer deck can
/// reach higher shoulders and save two long descending approaches.
fn crossing(
    d: &Domain,
    buildings: &[Structure],
    roads: &[Route],
    ends: [DVec2; 2],
    radius: f64,
    banks: Banks,
) -> Option<(f64, Vec<Span>)> {
    let [start, end] = ends;
    let Banks {
        from,
        axis,
        length,
        near,
        far,
    } = banks;
    let spare = radius.min(110.) - (far - near);
    if spare < 0. {
        return None;
    }
    let mut best = None;
    for left in [0., 0.25, 0.5, 0.75, 1.] {
        for right in [0., 0.25, 0.5, 0.75, 1.] {
            if left + right > 1. {
                continue;
            }
            let a = from + axis * (near - left * spare).max(0.);
            let b = from + axis * (far + right * spare).min(length);
            let Some(deck) = line(d, buildings, a, b, true, 4.5) else {
                continue;
            };
            let y = deck[0][1];
            let mut path = Vec::new();
            if start.distance(a) > 0.01 {
                let Some((_, r)) =
                    traverse(d, buildings, roads, [start, a], [None, Some(y)], radius)
                else {
                    continue;
                };
                path.push(r);
            }
            path.push(Span {
                bridge: true,
                points: deck,
            });
            if end.distance(b) > 0.01 {
                let Some((_, r)) = traverse(d, buildings, roads, [b, end], [Some(y), None], radius)
                else {
                    continue;
                };
                path.push(r);
            }
            let cost = path_cost(&path, d.preferred_grade());
            if best.as_ref().is_none_or(|(p, _)| cost < *p) {
                best = Some((cost, path));
            }
        }
    }
    best
}

pub(super) fn connect(
    d: &Domain,
    buildings: &[Structure],
    roads: &[Route],
    start: DVec2,
    end: DVec2,
    radius: u32,
) -> Option<Vec<Span>> {
    let reach = f64::from(radius);
    let mut best =
        traverse(d, buildings, roads, [start, end], [None, None], reach).map(|(_, s)| vec![s]);
    let mut best_cost = best
        .as_deref()
        .map_or(f64::INFINITY, |s| path_cost(s, d.preferred_grade()));
    if best_cost <= start.distance(end) * 1.12 {
        return best;
    }
    let length = start.distance(end);
    let axis = (end - start).try_normalize()?;
    // Only survey adjacent sites if these endpoints really straddle water.
    if let Some(chord) = Banks::survey(d, start, axis, length) {
        let sweep = (length * 0.5).min(reach * 0.5);
        let sections: Vec<_> = [-1., -0.5, -0.25, 0., 0.25, 0.5, 1.]
            .into_iter()
            .filter_map(|offset| {
                if offset == 0. {
                    Some(chord)
                } else {
                    Banks::survey(d, start + axis.perp() * (sweep * offset), axis, length)
                }
            })
            .collect();
        for (i, &section) in sections.iter().enumerate() {
            let tangent = sections[(i + 1).min(sections.len() - 1)].middle()
                - sections[i.saturating_sub(1)].middle();
            let normal = tangent
                .try_normalize()
                .map(|t| t.perp() * t.perp().dot(axis).signum());
            let perpendicular = normal
                .filter(|n| n.dot(axis) < 0.995)
                .and_then(|n| Banks::survey(d, section.middle() - n * (length * 0.5), n, length));
            for banks in Some(section).into_iter().chain(perpendicular) {
                if let Some((cost, path)) =
                    crossing(d, buildings, roads, [start, end], reach, banks)
                {
                    if cost < best_cost {
                        best_cost = cost;
                        best = Some(path);
                    }
                }
            }
        }
    }
    let search = |constrain_turn| {
        graph(
            d,
            buildings,
            roads,
            [start, end],
            radius,
            best_cost,
            constrain_turn,
        )
    };
    if let Some(spans) = search(false).or_else(|| search(true)) {
        if path_cost(&spans, d.preferred_grade()) < best_cost {
            return Some(spans);
        }
    }
    best
}

fn graph(
    d: &Domain,
    buildings: &[Structure],
    roads: &[Route],
    ends: [DVec2; 2],
    radius: u32,
    best_cost: f64,
    constrain_turn: bool,
) -> Option<Vec<Span>> {
    let [start, end] = ends;
    let (a, b) = (cell(d.g, start)?, cell(d.g, end)?);
    if a == b {
        return None;
    }
    let pitch = f64::from(d.g.pitch);
    let margin = (start.distance(end) * 1.25 + pitch * 2.).min(f64::from(radius)) + pitch;
    let min = start.min(end) - DVec2::splat(margin);
    let max = start.max(end) + DVec2::splat(margin);
    let at = |i| {
        if i == a {
            start
        } else if i == b {
            end
        } else {
            position(d.g, i)
        }
    };
    let mut open = BinaryHeap::from([Reverse((0_u64, 0_u64, a))]);
    let mut visited = HashMap::from([(a, (0_u64, a, false))]);
    let bearing = [
        (1, 0),
        (0, 1),
        (-1, 0),
        (0, -1),
        (1, 1),
        (-1, 1),
        (-1, -1),
        (1, -1),
        (1, 2),
        (-1, 2),
        (1, -2),
        (-1, -2),
        (2, 1),
        (-2, 1),
        (2, -1),
        (-2, -1),
    ];
    let max_span = f64::from(radius).min(110.);
    while let Some(Reverse((estimate, cost, i))) = open.pop() {
        if estimate as f64 >= 100. * best_cost {
            break;
        }
        if visited[&i].0 != cost {
            continue;
        }
        if i == b {
            break;
        }
        let from = at(i);
        let incoming = (constrain_turn && i != a).then(|| from - at(visited[&i].1));
        for &(dx, dz) in &bearing {
            let mut wet = false;
            for step in 1..=(max_span / pitch).ceil().max(1.) as isize + 1 {
                let col = (i % d.g.width) as isize + dx * step;
                let row = (i / d.g.width) as isize + dz * step;
                if col < 0 || row < 0 || col >= d.g.width as isize || row >= d.g.height as isize {
                    break;
                }
                let j = row as usize * d.g.width + col as usize;
                let to = at(j);
                if to.cmplt(min).any() || to.cmpgt(max).any() {
                    break;
                }
                let Some(s) = d.open(to) else { break };
                if s.wet() || !d.g.sea_dry(s.ground) {
                    if dx.abs() > 1 || dz.abs() > 1 || from.distance(to) > max_span {
                        break;
                    }
                    wet = true;
                    continue;
                }
                let distance = from.distance(to);
                // A short graph edge cannot be a hairpin on a full-width
                // carriageway. Both adjoining legs must have room for at
                // least the inner edge of the tangent arc at the corner.
                let mut steering = 0.;
                if let Some(incoming) = incoming {
                    let outgoing = to - from;
                    let turn = incoming
                        .perp_dot(outgoing)
                        .atan2(incoming.dot(outgoing))
                        .abs();
                    let tangent = 2.25 * (turn * 0.5).tan();
                    if tangent > incoming.length().min(distance) * 0.7 {
                        break;
                    }
                    steering = 4.5 * (1. - turn.cos());
                }
                if wet && distance > max_span {
                    break;
                }
                let Some(points) = line(d, buildings, from, to, wet, 4.5) else {
                    break;
                };
                let grade = (points.last()?[1] - points.first()?[1]).abs();
                let price = link_cost(distance, grade, wet, d.preferred_grade()) + steering;
                let next = cost + (100. * price).round().max(1.) as u64;
                if visited.get(&j).is_none_or(|v| next < v.0) {
                    visited.insert(j, (next, i, wet));
                    open.push(Reverse((next + (100. * to.distance(end)) as u64, next, j)));
                }
                break;
            }
        }
    }
    let mut trace = Vec::new();
    let mut i = b;
    while i != a {
        let &(_, prev, wet) = visited.get(&i)?;
        trace.push((prev, i, wet));
        i = prev;
    }
    let mut spans: Vec<Span> = vec![];
    for (from, to, bridge) in trace.into_iter().rev() {
        let mut points = line(d, buildings, at(from), at(to), bridge, 4.5)?;
        if let Some(previous) = spans.last_mut() {
            if !previous.bridge && !bridge {
                previous.points.extend(points.into_iter().skip(1));
                continue;
            }
            if bridge {
                previous.points.last_mut()?[1] = points[0][1];
            } else {
                points[0][1] = previous.points.last()?[1];
            }
        }
        spans.push(Span { bridge, points });
    }
    for i in 0..spans.len() {
        if spans[i].bridge {
            continue;
        }
        let entry = i.checked_sub(1).map(|j| spans[j].points.last().unwrap()[1]);
        let exit = spans.get(i + 1).map(|s| s.points[0][1]);
        let fit = bends::align(&spans[i].points, d, buildings, roads, 4.5, [entry, exit])?;
        spans[i].points = fit;
    }
    Some(spans)
}
