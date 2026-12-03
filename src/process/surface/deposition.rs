//! External material supplies on the exposed faces of the terrain.
use super::{Budget, Terrain};
use crate::{
    grid::Grid,
    recipe::{hash, smooth, Pass},
};
use glam::DVec2;
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    f64::consts::{PI, TAU},
};

impl Terrain {
    pub(super) fn neighbors(&self) -> Vec<Vec<(usize, usize)>> {
        let mut neighbors = vec![Vec::new(); self.sites.len()];
        for (f, e) in self.faces.iter().enumerate() {
            neighbors[e.a].push((e.b, f));
            neighbors[e.b].push((e.a, f));
        }
        neighbors
    }

    pub(super) fn beach(&mut self, g: &Grid, op: &Pass, budget: &mut Budget) {
        let reach = f64::from(op.radius)
            * 0.09
            * if op.form.natural() {
                f64::from(op.spread)
            } else {
                1.
            };
        let (ax, az) = op.axis();
        let axis = DVec2::new(f64::from(ax), f64::from(az));
        let mut distance = vec![f64::INFINITY; self.sites.len()];
        let mut exposure = vec![0.; self.sites.len()];
        let mut datum = vec![0.; self.sites.len()];
        let mut queue = BinaryHeap::new();
        let sea = g.sea_level.map(f64::from);
        let site_water = |s: &super::Site| {
            let [u, v] = s.rect.center();
            let top = s.layers.top();
            (crate::water::surface_head(g, s.cell, u, v, top) - top).max(0.)
        };
        for e in &self.faces {
            let sa = &self.sites[e.a];
            let sb = &self.sites[e.b];
            let a = sa.layers.top();
            let b = sb.layers.top();
            let (shore_level, orientation, across) = if let Some(sl) = sea.filter(|&sl| (a > sl) != (b > sl)) {
                (sl, if a > sl { 1. } else { -1. }, e.distance * ((a - sl) / (a - b)))
            } else {
                let wa = site_water(sa);
                let wb = site_water(sb);
                let wet_a = wa > 0.05;
                let wet_b = wb > 0.05;
                if wet_a == wet_b {
                    continue;
                }
                let level = if wet_a { a + wa } else { b + wb };
                let orient = if !wet_a { 1. } else { -1. };
                (level, orient, e.distance * 0.5)
            };
            let facing = 0.7 + 0.3 * orientation * axis.dot(e.normal);
            for (i, d) in [(e.a, across), (e.b, e.distance - across)] {
                if d < distance[i] {
                    distance[i] = d;
                    exposure[i] = facing;
                    datum[i] = shore_level;
                    queue.push(Reverse((d.to_bits(), i)));
                }
            }
        }
        let neighbors = self.neighbors();
        while let Some(Reverse((bits, i))) = queue.pop() {
            let d = f64::from_bits(bits);
            if d != distance[i] || d >= reach {
                continue;
            }
            for &(j, f) in &neighbors[i] {
                let next = d + self.faces[f].distance;
                if next < distance[j] && next < reach {
                    distance[j] = next;
                    exposure[j] = exposure[i];
                    datum[j] = datum[i];
                    queue.push(Reverse((next.to_bits(), j)));
                }
            }
            let s = &mut self.sites[i];
            let h = s.layers.top() - datum[i];
            let thickness = 0.20
                * f64::from(op.strength)
                * s.weight
                * exposure[i]
                * (1. - f64::from(smooth(0., reach as f32, d as f32)))
                * (1. - h.abs() / 3.5).max(0.);
            s.deposit(2, thickness);
            budget.added += thickness * s.rect.area();
        }
    }

    pub(super) fn vent(
        &mut self,
        g: &Grid,
        op: &Pass,
        tick: usize,
        seed: u32,
        budget: &mut Budget,
    ) {
        let (ax, az) = op.axis();
        let strike = DVec2::new(f64::from(ax), f64::from(az));
        let radius = f64::from(op.radius);
        let phase = (tick as f64 + 0.5) / op.cycles as f64;
        let bend = (phase * TAU + f64::from(Grid::variation_phase(seed))).sin() * radius * 0.12;
        let start = DVec2::from_array(g.local_point(op.x, op.z).map(f64::from))
            + strike * ((phase - 0.5) * radius * 0.95)
            + DVec2::new(-strike.y, strike.x) * bend;
        let feed = radius * (0.32 + 0.15 * (PI * phase).sin());
        let streams = ((TAU * 0.14 * radius / f64::from(g.pitch)).ceil() as usize).max(24);
        let load = 0.5 * PI * feed.powi(2) * f64::from(op.strength) / streams as f64;
        let neighbors = self.neighbors();
        let pitch = f64::from(g.pitch);
        let origin = DVec2::from_array(g.origin.map(f64::from)) - pitch * 0.5;
        let mut lava = vec![0.; self.sites.len()];
        for stream in 0..streams {
            let mut rng = hash(stream as i32, tick as i32, seed ^ op.bearing);
            let mut random = || {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                f64::from(rng) / f64::from(u32::MAX)
            };
            let angle = TAU * (stream as f64 + random()) / streams as f64;
            let mut dir = DVec2::new(angle.sin(), angle.cos());
            let emitter = start + dir * (random().sqrt() * radius * 0.14);
            let local = emitter - origin;
            let col = (local.x / pitch).floor();
            let row = (local.y / pitch).floor();
            if col < 0. || row < 0. || col >= g.width as f64 || row >= g.height as f64 {
                continue;
            }
            let Some(cell_sites) = &self.cells[row as usize * g.width + col as usize] else {
                continue;
            };
            let mut i = *cell_sites.get(local.x - col * pitch, local.y - row * pitch);
            let mut left = load * self.sites[i].weight;
            if left == 0. {
                continue;
            }
            budget.added += left;
            let limit = (0.17 + 0.42 * strike.dot(dir).abs()) * radius * (0.7 + 0.55 * random());
            let mut previous = usize::MAX;
            let mut travel = 0.;
            while travel < limit {
                let site = &self.sites[i];
                let mut best = -0.15;
                let mut target = None;
                for &(k, f) in &neighbors[i] {
                    let e = &self.faces[f];
                    let heading = if i == e.a { e.normal } else { -e.normal };
                    let align = heading.dot(dir);
                    if k == previous || self.sites[k].weight == 0. || align < -0.5 {
                        continue;
                    }
                    let slope = (site.layers.top() - self.sites[k].layers.top()) / e.distance;
                    let score = 1.8 * slope + 0.5 * align + 0.3 * (random() - 0.5);
                    if score > best {
                        best = score;
                        target = Some((k, e.distance, heading));
                    }
                }
                let Some((k, step, heading)) = target else {
                    break;
                };
                if travel + step > limit {
                    break;
                }
                travel += step;
                let loss = 1. - (1. - (0.06 + 0.42 * travel / limit)).powf(step / 8.);
                lava[i] += left * loss;
                left *= 1. - loss;
                previous = i;
                i = k;
                dir = (dir + heading).normalize_or_zero();
            }
            lava[i] += left;
        }
        for _ in 0..3 {
            let mut requests = vec![0.; self.faces.len()];
            let mut out = vec![0.; lava.len()];
            for (i, e) in self.faces.iter().enumerate() {
                let (a, b) = (&self.sites[e.a], &self.sites[e.b]);
                let drop = a.layers.top() + lava[e.a] / a.rect.area()
                    - b.layers.top()
                    - lava[e.b] / b.rect.area();
                let (from, to) = if drop > 0. { (e.a, e.b) } else { (e.b, e.a) };
                if lava[from] <= 0. || self.sites[to].weight <= 0. {
                    continue;
                }
                let request = (drop.abs() - 0.2 * e.distance).max(0.) * e.width * e.distance * 0.12;
                requests[i] = request.copysign(drop);
                out[from] += request;
            }
            let supply = lava.clone();
            for (e, v) in self.faces.iter().zip(requests) {
                if v == 0. {
                    continue;
                }
                let (from, to) = if v > 0. { (e.a, e.b) } else { (e.b, e.a) };
                let moved = v.abs() * (0.45 * supply[from] / out[from]).min(1.);
                lava[from] -= moved;
                lava[to] += moved;
            }
        }
        for (s, m3) in self.sites.iter_mut().zip(lava) {
            s.deposit(7, m3 / s.rect.area());
        }
    }
}
