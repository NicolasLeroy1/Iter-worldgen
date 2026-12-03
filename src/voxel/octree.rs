//! An octant stores one material until its eight children disagree. Child bits
//! run east (1), up (2), and south (4). Positions are relative to the root.
use serde::Deserialize;

pub(crate) const INHERIT: u8 = 255;

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Node {
    Leaf(u8),
    Branch(Box<[Node; 8]>),
}

impl Node {
    pub fn compact(self) -> Self {
        match self {
            Self::Branch(nodes) => Self::children(nodes.map(Self::compact)),
            leaf => leaf,
        }
    }
    pub fn children(children: [Self; 8]) -> Self {
        if let Self::Leaf(first) = children[0] {
            if children
                .iter()
                .all(|c| matches!(c, Self::Leaf(m) if *m == first))
            {
                return Self::Leaf(first);
            }
        }
        Self::Branch(Box::new(children))
    }

    /// Convert legacy X-fastest material runs without building a dense cube.
    /// Outside a non-cubic brick the caller clips the root to the authored extent.
    pub fn from_runs(
        size: [usize; 3],
        runs: &[(usize, u8)],
        origin: [usize; 3],
        side: usize,
    ) -> Self {
        if (0..3).any(|k| origin[k] >= size[k]) {
            return Self::Leaf(INHERIT);
        }
        let index = |p: [usize; 3]| (p[2] * size[1] + p[1]) * size[0] + p[0];
        let first = index(std::array::from_fn(|k| origin[k].min(size[k] - 1)));
        let last = index(std::array::from_fn(|k| {
            (origin[k] + side - 1).min(size[k] - 1)
        }));
        let (end, material) = runs[runs.partition_point(|(end, _)| *end <= first)];
        if last < end {
            return Self::Leaf(material);
        }
        let half = side / 2;
        Self::children(std::array::from_fn(|octant| {
            let at = std::array::from_fn(|k| origin[k] + ((octant >> k) & 1) * half);
            Self::from_runs(size, runs, at, half)
        }))
    }

    pub fn column(
        &self,
        x: f64,
        z: f64,
        bottom: f64,
        side: f64,
        visit: &mut impl FnMut(f64, f64, u8),
    ) {
        match self {
            Self::Leaf(m) => {
                if *m != INHERIT {
                    visit(bottom, bottom + side, *m);
                }
            }
            Self::Branch(children) => {
                let h = side * 0.5;
                let (east, south) = (x >= h, z >= h);
                let idx = usize::from(east) | (usize::from(south) << 2);
                let (px, pz) = (if east { x - h } else { x }, if south { z - h } else { z });
                children[idx].column(px, pz, bottom, h, visit);
                children[idx | 2].column(px, pz, bottom + h, h, visit);
            }
        }
    }

    pub fn contains(&self, material: u8) -> bool {
        match self {
            Self::Leaf(m) => *m == material,
            Self::Branch(c) => c.iter().any(|n| n.contains(material)),
        }
    }

    pub fn validate(&self, count: &mut usize) -> Result<u32, String> {
        self.validate_depth(count, 0)
    }

    fn validate_depth(&self, count: &mut usize, depth: u32) -> Result<u32, String> {
        if depth > 52 {
            return Err("Octree depth exceeds coordinate precision".into());
        }
        *count += 1;
        if *count > 4 * 1024 * 1024 {
            return Err("Substrate exceeds the authored voxel budget".into());
        }
        match self {
            Self::Leaf(m) if *m <= super::WATER || *m == INHERIT => Ok(0),
            Self::Leaf(_) => Err("Invalid octree material".into()),
            Self::Branch(children) => {
                let mut child_depth = 0;
                for child in children.iter() {
                    child_depth = child_depth.max(child.validate_depth(count, depth + 1)?);
                }
                Ok(child_depth + 1)
            }
        }
    }

    /// Project only branches intersecting this Z slice when finding its X contacts.
    pub fn planes(
        &self,
        x: f64,
        z: f64,
        side: f64,
        slice: Option<f64>,
        visit: &mut impl FnMut(f64, f64),
    ) {
        if let Self::Branch(children) = self {
            if slice.is_some_and(|s| s < z || s >= z + side) {
                return;
            }
            let h = side * 0.5;
            visit(x + h, z + h);
            for (i, c) in children.iter().enumerate() {
                c.planes(
                    x + h * (i & 1) as f64,
                    z + h * (i >> 2) as f64,
                    h,
                    slice,
                    visit,
                );
            }
        }
    }
}
