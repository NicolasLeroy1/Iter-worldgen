//! Permanent openings in fractured rock. Each host parcel owns a sparse stack
//! of cubic roots. Geometry is stored in the undeformed rock frame so a later
//! fault, root strain or plate translation transports the split with its host.
use super::octree::{Node, INHERIT};
use crate::grid::Grid;
use glam::DVec3;
use std::collections::BTreeMap;

#[derive(Clone, Default)]
pub(crate) struct Fractures {
    blocks: BTreeMap<i64, Node>,
    axes: [Vec<f64>; 2],
}

impl Node {
    fn excavate(&mut self, origin: DVec3, side: f64, lo: DVec3, hi: DVec3, spacing: f64) -> bool {
        let end = origin + side;
        if matches!(self, Node::Leaf(0)) || origin.cmpge(hi).any() || end.cmple(lo).any() {
            return false;
        }
        if (origin.cmpge(lo).all() && end.cmple(hi).all()) || side <= spacing {
            *self = Node::Leaf(0);
            return true;
        }
        if let Node::Leaf(m) = self {
            *self = Node::Branch(Box::new(std::array::from_fn(|_| Node::Leaf(*m))));
        }
        let Node::Branch(children) = self else {
            unreachable!()
        };
        let half = side * 0.5;
        let mut changed = false;
        for (i, c) in children.iter_mut().enumerate() {
            let at = DVec3::new((i & 1) as f64, ((i >> 1) & 1) as f64, (i >> 2) as f64);
            changed |= c.excavate(origin + half * at, half, lo, hi, spacing);
        }
        if children.iter().all(|c| matches!(c, Node::Leaf(0))) {
            *self = Node::Leaf(0);
        }
        changed
    }
}

impl Fractures {
    pub fn carve(&mut self, lo: DVec3, hi: DVec3, spacing: f64, pitch: f64) {
        let mut changed = false;
        for level in (lo.y / pitch).floor() as i64..(hi.y / pitch).ceil() as i64 {
            let origin = DVec3::new(0., level as f64 * pitch, 0.);
            let node = self.blocks.entry(level).or_insert(Node::Leaf(INHERIT));
            changed |= node.excavate(origin, pitch, lo, hi, spacing);
        }
        if changed {
            self.axes = [vec![], vec![]];
            for block in self.blocks.values() {
                block.planes(0., 0., pitch, None, &mut |x, z| {
                    self.axes[0].push(x);
                    self.axes[1].push(z);
                });
            }
            for a in &mut self.axes {
                super::column::sorted(a);
            }
        }
    }
    pub fn slice_x(&self, z: f64, pitch: f64, xs: &mut Vec<f64>) {
        for b in self.blocks.values() {
            b.planes(0., 0., pitch, Some(z), &mut |x, _| xs.push(x));
        }
    }
    pub fn axes(&self) -> &[Vec<f64>; 2] {
        &self.axes
    }
    pub fn intervals(&self, g: &Grid, i: usize, x: f64, z: f64) -> Vec<[f64; 2]> {
        let pitch = f64::from(g.pitch);
        let reference = g.rock_reference(i);
        let world = |y| {
            g.root_strain
                .get(&i)
                .map_or(y + reference, |s| s.warp(y + reference, reference))
        };
        let mut out: Vec<[f64; 2]> = Vec::new();
        for (&level, block) in &self.blocks {
            block.column(x, z, level as f64 * pitch, pitch, &mut |lo, hi, _| {
                let (lo, hi) = (world(lo), world(hi));
                if let Some(last) = out.last_mut().filter(|v| v[1] == lo) {
                    last[1] = hi;
                } else {
                    out.push([lo, hi]);
                }
            });
        }
        out
    }
}
