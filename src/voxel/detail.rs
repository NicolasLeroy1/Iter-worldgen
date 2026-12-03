//! Sparse subcolumns retain excavated rock contacts and the overlying material layers.
//! Horizontal coordinates are relative to the parent cell, so shearing carries the edit.
use super::substrate::Ray;
use crate::grid::Grid;

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Layers {
    pub bed: f64,
    pub shift: f64, // Local rock translation relative to the regional sample.
    pub lava: f64,
    pub sediment: f64,
    pub ash: f64,
    pub sand: f64,
    pub roots: f64,
    pub mycelium: f64,
}
impl Layers {
    pub fn parent(g: &Grid, i: usize) -> Self {
        Self {
            bed: g.bed[i].into(),
            shift: 0.,
            lava: g.lava[i].into(),
            sediment: g.sediment[i].into(),
            ash: g.ash[i].into(),
            roots: g.roots[i].into(),
            mycelium: g.mycelium[i].into(),
            sand: g.ecology.sand.get(i).copied().unwrap_or(0.).into(),
        }
    }
    pub fn difference(self, base: Self) -> Self {
        Self {
            bed: self.bed - base.bed,
            shift: self.shift - base.shift,
            lava: self.lava - base.lava,
            sediment: self.sediment - base.sediment,
            ash: self.ash - base.ash,
            sand: self.sand - base.sand,
            roots: self.roots - base.roots,
            mycelium: self.mycelium - base.mycelium,
        }
    }
    fn apply(self, diff: Self) -> Self {
        let sediment = (self.sediment + diff.sediment).max(0.);
        let ash = (self.ash + diff.ash).clamp(0., sediment);
        Self {
            bed: self.bed + diff.bed,
            shift: self.shift + diff.shift,
            lava: (self.lava + diff.lava).max(0.),
            sediment,
            ash,
            roots: (self.roots + diff.roots).max(0.),
            mycelium: (self.mycelium + diff.mycelium).max(0.),
            sand: (self.sand + diff.sand).clamp(0., sediment - ash),
        }
    }
    pub fn detach_tissue(&mut self, rock: f64) {
        let total = self.roots + self.mycelium;
        if total > 0. {
            let retained = (1. - rock / total).max(0.);
            self.roots *= retained;
            self.mycelium *= retained;
        }
    }
    pub fn top(self) -> f64 {
        self.bed + self.lava + self.sediment
    }
}

pub(crate) type Strata = Vec<(u8, f64)>;

pub(crate) fn default_strata(l: Layers) -> Strata {
    let mut stack = Vec::new();
    if l.lava > 0. {
        stack.push((7, l.lava));
    }
    let gravel = (l.sediment - l.ash - l.sand).max(0.);
    if gravel > 0. {
        stack.push((5, gravel));
    }
    if l.sand > 0. {
        stack.push((2, l.sand));
    }
    if l.ash > 0. {
        stack.push((11, l.ash));
    }
    stack
}

pub(crate) fn push_stratum(stack: &mut Strata, mat: u8, thickness: f64) {
    if thickness <= 0. {
        return;
    }
    if let Some(last) = stack.last_mut().filter(|(m, _)| *m == mat) {
        last.1 += thickness;
    } else {
        stack.push((mat, thickness));
    }
}

/// Strip top deposits from `stack` while preserving buried stratigraphy.
/// `total_demand` bounds total thickness stripped; `crust_demand` bounds basalt/lava layers
/// (when `None`, lava is stripped without weathering limit, e.g. excavation).
/// Returns `[sediment, ash, sand, lava]` removed.
pub(crate) fn strip_strata(
    stack: &mut Strata,
    total_demand: f64,
    crust_demand: Option<f64>,
) -> [f64; 4] {
    let mut sed = 0.;
    let mut ash = 0.;
    let mut sand = 0.;
    let mut lava = 0.;
    let mut rem_total = total_demand;
    let mut rem_crust = crust_demand.unwrap_or(f64::INFINITY);
    while rem_total > 0. {
        let Some(&(mat, thick)) = stack.last() else {
            break;
        };
        let cap = if mat == 7 {
            rem_total.min(rem_crust)
        } else {
            rem_total
        };
        if cap <= 0. {
            break;
        }
        let take = cap.min(thick);
        rem_total -= take;
        if mat == 7 {
            rem_crust -= take;
            lava += take;
        } else {
            sed += take;
            if mat == 11 {
                ash += take;
            } else if mat == 2 {
                sand += take;
            }
        }
        if take >= thick {
            stack.pop();
        } else {
            stack.last_mut().unwrap().1 -= take;
        }
    }
    [sed, ash, sand, lava]
}

pub(crate) fn stratum_material(stack: &[(u8, f64)], bed: f64, y: f64) -> Option<u8> {
    if stack.is_empty() {
        return None;
    }
    let mut h = bed;
    for &(mat, thick) in stack {
        h += thick;
        if y <= h {
            return Some(mat);
        }
    }
    stack.last().map(|&(mat, _)| mat)
}

#[derive(Clone)]
pub(crate) struct Patch {
    pub axes: [Vec<f64>; 2],
    pub offsets: super::surface::Cell<Layers>,
    // Dissolved contacts that opened at the parent centre can remain roofed elsewhere.
    pub old_voids: Vec<[f64; 2]>,
    pub strata: Option<super::surface::Cell<Strata>>,
}

pub(crate) struct Column<'a> {
    pub ray: Option<Ray<'a>>,
    pub layers: Layers,
    pub patch: Option<&'a Patch>,
    pub strata: Strata,
    fractures: Vec<[f64; 2]>,
}
impl<'a> Column<'a> {
    pub fn at(g: &'a Grid, i: usize, x: f64, z: f64) -> Self {
        let ray = g.substrate.as_ref().and_then(|s| s.ray(g, i, x, z));
        let patch = g.detail.get(&i).map(AsRef::as_ref);
        let mut layers = Layers::parent(g, i);
        let mut strata = Vec::new();
        if let Some(p) = patch {
            let [ox, oz] = super::column::corner(g, i);
            let (u, v) = (x - ox, z - oz);
            layers = layers.apply(*p.offsets.get(u, v));
            if let Some(s) = &p.strata {
                strata = s.get(u, v).clone();
            }
        } else {
            layers.bed += ray.as_ref().map_or(0., |r| r.relief);
        }
        if strata.is_empty() && (layers.lava > 0. || layers.sediment > 0.) {
            if !g.strata[i].is_empty() && patch.is_none() {
                strata = g.strata[i]
                    .iter()
                    .map(|&(m, t)| (m, f64::from(t)))
                    .collect();
            } else {
                strata = default_strata(layers);
            }
        }
        let mut fractures = g.fractures.get(&i).map_or_else(Vec::new, |field| {
            let [cx, cz] = super::column::corner(g, i);
            field.intervals(g, i, x - cx, z - cz)
        });
        if let Some(field) = g.dissolution.get(&i) {
            let [cx, cz] = super::column::corner(g, i);
            let reference = g.rock_reference(i);
            let world = |y: f64| {
                g.root_strain
                    .get(&i)
                    .map_or(y + reference, |s| s.warp(y + reference, reference))
            };
            fractures.extend(field.get(x - cx, z - cz).iter().map(|band| band.map(world)));
        }
        Self {
            ray,
            layers,
            patch,
            strata,
            fractures,
        }
    }
    pub fn material(&self, g: &Grid, i: usize, y: f64) -> u8 {
        if y <= self.layers.bed
            && self
                .fractures
                .iter()
                .any(|b| b[0] <= y - self.layers.shift && y - self.layers.shift < b[1])
        {
            return 0;
        }
        let Some(patch) = self.patch else {
            return super::geology(g, i, y, self.ray.as_ref());
        };
        let l = self.layers;
        if y > l.top() {
            return 0;
        }
        if y > l.bed {
            if let Some(mat) = stratum_material(&self.strata, l.bed, y) {
                return mat;
            }
            if y > l.bed + l.lava {
                return if y > l.top() - l.ash {
                    11
                } else if y > l.top() - l.ash - l.sand {
                    2
                } else {
                    5
                };
            }
            return 7;
        }
        let y = y - l.shift;
        if !self.ray.as_ref().is_some_and(|r| r.reference_air(y))
            && patch.old_voids.iter().any(|v| {
                let y = y - f64::from(g.displacement[i]);
                v[0] <= y && y < v[1]
            })
        {
            return 0;
        }
        if let Some(r) = &self.ray {
            return r.rock(g, i, y);
        }
        if g.caves[i]
            .iter()
            .any(|v| f64::from(v[0]) <= y && y < f64::from(v[1]))
        {
            0
        } else {
            g.rock[i] + 1
        }
    }
    pub fn boundaries(&self, g: &Grid, i: usize, mut visit: impl FnMut(f64)) {
        for b in &self.fractures {
            visit(b[0] + self.layers.shift);
            visit(b[1] + self.layers.shift);
        }
        let l = self.layers;
        for y in [
            l.bed,
            l.bed + l.lava,
            l.top(),
            l.top() - l.ash,
            l.top() - l.ash - l.sand,
        ] {
            visit(y);
        }
        if !self.strata.is_empty() {
            let mut h = l.bed;
            for &(_, thick) in &self.strata {
                h += thick;
                visit(h);
            }
        }
        if let Some(r) = &self.ray {
            r.boundaries(|y| visit(y + l.shift));
        }
        for v in &g.caves[i] {
            for &y in v {
                visit(f64::from(y) + l.shift);
            }
        }
        if let Some(p) = self.patch {
            for v in &p.old_voids {
                for &y in v {
                    visit(y + f64::from(g.displacement[i]) + l.shift);
                }
            }
        }
    }
}
