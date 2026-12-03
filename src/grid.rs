use crate::recipe::{hash, noise, smooth, Recipe, Weather, HARDNESS, MATERIALS};
use std::f32::consts::PI;

/// Procedural physical scatter prop positioned in world metres.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Prop {
    pub id: String,
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub radius_m: f32,
    pub height_m: f32,
    pub bearing: f32,
    pub seed: u32,
}

/// Cell-centred columns in metres. Stratigraphy and dissolved intervals travel with the bed.
#[derive(Clone)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
    pub pitch: f32,
    pub origin: [f32; 2],
    // Solver coordinates stay near the raster even for georeferenced imports.
    world_offset: [f64; 2],
    pub active: Vec<bool>,
    pub floor: f32,
    pub sea_level: Option<f32>,
    pub displacement: Vec<f32>,
    pub bed: Vec<f32>,
    pub lava: Vec<f32>,
    pub sediment: Vec<f32>,
    pub ash: Vec<f32>,
    pub initial_ash: Vec<f32>,
    pub(crate) strata: Vec<Vec<(u8, f32)>>,
    pub rain: Vec<f32>,
    pub water: Vec<f32>,
    pub snow: Vec<f32>,
    pub water_table: Vec<f32>,
    pub props: Vec<Prop>,
    pub(crate) pools: crate::water::compartments::WaterField,
    /// Equivalent embedded organic thickness in metres, carried by the ground column.
    pub roots: Vec<f32>,
    pub mycelium: Vec<f32>,
    pub(crate) refinement: std::collections::BTreeMap<usize, usize>,
    pub(crate) detail:
        std::collections::BTreeMap<usize, std::sync::Arc<crate::voxel::detail::Patch>>,
    pub(crate) substrate: Option<crate::voxel::substrate::Substrate>,
    pub(crate) fractures:
        std::collections::BTreeMap<usize, std::sync::Arc<crate::voxel::fracture::Fractures>>,
    pub(crate) dissolution: std::collections::BTreeMap<
        usize,
        std::sync::Arc<crate::voxel::surface::Cell<Vec<[f64; 2]>>>,
    >,
    pub(crate) root_strain: std::collections::BTreeMap<usize, crate::tree::RockStrain>,
    pub(crate) minerals: crate::minerals::Deposit,
    pub ecology: crate::ecology::Ecology,
    pub settlements: crate::settlement::Settlements,
    pub change: Vec<f32>,
    pub original: Vec<f32>,
    pub rock: Vec<u8>,
    pub cohesion: Vec<f32>,
    pub weathering: Vec<f32>,
    pub caves: Vec<Vec<[f32; 2]>>,
    pub ash_emitted: f64,
    pub ash_exported: f64,
    pub(crate) transform_accum: std::collections::BTreeMap<String, f64>,
}
impl Grid {
    pub fn empty(w: usize, h: usize, p: f32) -> Self {
        let n = w * h;
        Self {
            world_offset: [0.; 2],
            origin: [-(w as f32 - 1.) * p / 2., -(h as f32 - 1.) * p / 2.],
            active: vec![true; n],
            floor: -100.,
            sea_level: Some(0.),
            displacement: vec![0.; n],
            width: w,
            height: h,
            pitch: p,
            bed: vec![0.; n],
            lava: vec![0.; n],
            sediment: vec![0.; n],
            ash: vec![0.; n],
            initial_ash: vec![0.; n],
            strata: vec![Vec::new(); n],
            rain: vec![0.; n],
            water: vec![0.; n],
            snow: vec![0.; n],
            water_table: vec![0.; n],
            props: Vec::new(),
            pools: Default::default(),
            roots: vec![0.; n],
            mycelium: vec![0.; n],
            detail: Default::default(),
            refinement: Default::default(),
            substrate: None,
            root_strain: Default::default(),
            dissolution: Default::default(),
            fractures: Default::default(),
            minerals: Default::default(),
            ecology: Default::default(),
            settlements: Default::default(),
            change: vec![0.; n],
            original: vec![],
            rock: vec![0; n],
            cohesion: vec![0.; n],
            weathering: vec![1.; n],
            caves: vec![Vec::new(); n],
            ash_emitted: 0.,
            ash_exported: 0.,
            transform_accum: Default::default(),
        }
    }
    pub fn new(r: &Recipe) -> Self {
        let mut grid = Self::substrate(r);
        grid.initialize_weather(&r.events);
        grid
    }

    pub(crate) fn substrate(r: &Recipe) -> Self {
        let (w, h, p) = r.domain();
        let n = w * h;
        let mut g = Self::empty(w, h, p);
        g.sea_level = r.sea_level;
        let seed = r.variation;
        for i in 0..n {
            let (x, z) = g.pos(i);
            let f = 0.68 * noise(x / 280., z / 280., seed)
                + 0.23 * noise(x / 100., z / 100., seed ^ 32)
                + 0.09 * noise(x / 34., z / 34., seed ^ 71);
            let (height, material, wet) = if r.model == "massif" {
                let along = 0.94 * x + 0.34 * z;
                let across = 0.94 * z - 0.34 * x;
                let warp = 180. * noise(along / 430., z / 640., seed ^ 11);
                let ridge = |offset: f32, spread: f32| {
                    (1. - ((across - offset - warp) / spread).abs())
                        .max(0.)
                        .powf(1.45)
                };
                let crest = (330. * ridge(-1540., 720.))
                    .max(420. * ridge(-2220., 620.))
                    .max(230. * ridge(1730., 760.));
                (
                    (38. + 20. * f + crest * (0.62 + 0.23 * (along / 310.).cos() + 0.20 * f))
                        * r.uplift.unwrap_or(100) as f32
                        / 100.,
                    8,
                    1.,
                )
            } else {
                match r.substrate {
                    1 => {
                        let shelf = z + 0.20 * x + 115. * (x / 310.).sin() + 52. * f;
                        let layer = ((shelf + 0.36 * x) / 78. + f).sin();
                        (
                            48. * (shelf / 190.).tanh() + 12. * f + 5. * layer,
                            if layer > 0. { 5 } else { 7 },
                            0.6,
                        )
                    }
                    2 => {
                        let d = (x - 150. * (z / 340.).sin() - 48. * f).abs();
                        let t = smooth(48., 225., d);
                        (
                            -5. + 48. * smooth(44., 315., d) + 0.012 * z + 9. * f,
                            if t > 0.55 { 8 } else { 2 },
                            1.2 - 0.6 * t,
                        )
                    }
                    3 => (0., 0, 0.6),
                    4 => {
                        let span = ((w.min(h) as f32) * p * 0.5).max(64.);
                        let r_norm = x.hypot(z) / span + 0.14 * f;
                        let plateau = 1. - smooth(0.36, 0.58, r_norm);
                        (8. + 16. * plateau + 2.5 * f, 5, 0.55)
                    }
                    _ => (-12. + 2. * f, 6, 0.6),
                }
            };
            g.bed[i] = height;
            g.rock[i] = material as u8;
            g.rain[i] = wet;
            let mat = r.materials.get(MATERIALS[material]);
            g.cohesion[i] = mat.map_or((HARDNESS[material] + 0.12 * f).clamp(0., 1.), |m| {
                m.cohesion
            });
            g.weathering[i] = mat.map_or(1., |m| m.weathering);
            if r.model != "massif" && r.substrate == 4 {
                let span = ((w.min(h) as f32) * p * 0.5).max(64.);
                let r_norm = x.hypot(z) / span + 0.14 * f;
                let plateau = 1. - smooth(0.36, 0.58, r_norm);
                if plateau > 0.05 {
                    g.deposit_layer(i, 5, 6. * plateau);
                    g.deposit_layer(i, 7, 10. * plateau);
                }
            }
        }
        g
    }

    pub(crate) fn add_rain(&mut self, event: &Weather, influence: Option<&[u8]>) -> f64 {
        let angle = (event.bearing as f32).to_radians();
        let radius = event.radius as f32;
        let [cx, cz] = self.local_point(event.x, event.z);
        let mut change = 0.;
        for i in 0..self.bed.len() {
            if !self.active[i] {
                continue;
            }
            let (x, z) = self.pos(i);
            let rain = crate::recipe::area_average(self.pitch, 0.12 * radius, |u, v| {
                let (dx, dz) = ((x + u - cx) / radius, (z + v - cz) / radius);
                let along = dx * angle.sin() - dz * angle.cos();
                let across = dx * angle.cos() + dz * angle.sin();
                let spread = 0.46 + 0.16 * along.max(0.);
                event.strength as f32
                    * 0.28
                    * smooth(-1., 0., along)
                    * (1. - smooth(4., 6., along))
                    * (-along.max(0.) - 0.5 * (across / spread).powi(2)).exp()
                    * 0.46
                    / spread
            });
            let previous = self.rain[i];
            self.rain[i] += rain * influence.map_or(1., |mask| f32::from(mask[i]) / 255.);
            change += f64::from(self.rain[i]) - f64::from(previous);
        }
        change
    }

    pub(crate) fn ashfall(
        event: &Weather,
        source: [f32; 2],
        width: usize,
        origin: [f32; 2],
        pitch: f32,
        field: &mut [f32],
        exported: &mut f64,
    ) -> f64 {
        let angle = (event.bearing as f32).to_radians();
        let radius = event.radius as f32;
        let volume =
            std::f64::consts::PI * f64::from(radius).powi(2) * f64::from(event.strength) * 0.65;
        for (fraction, reach) in [(0.38, 0.55), (0.62, 2.4)] {
            let plume = crate::environment::Plume {
                source,
                direction: [angle.sin(), -angle.cos()],
                volume: volume * fraction,
                length: radius * reach,
            };
            *exported += crate::environment::deposit(field, width, origin, pitch, &plume);
        }
        volume
    }

    pub(crate) fn initialize_weather(&mut self, events: &[Weather]) {
        for event in events.iter().filter(|e| !e.muted) {
            if event.kind == "ash" {
                self.ash_emitted += Self::ashfall(
                    event,
                    self.local_point(event.x, event.z),
                    self.width,
                    self.origin,
                    self.pitch,
                    &mut self.ash,
                    &mut self.ash_exported,
                );
            } else {
                self.add_rain(event, None);
            }
        }
        self.initial_ash.clone_from(&self.ash);
        for (i, &ash) in self.ash.iter().enumerate() {
            if ash > 0. {
                self.sediment[i] += ash;
                self.strata[i].push((11, ash));
            }
        }
        self.original = self.heights();
    }
    pub fn seal_rim(&mut self) {
        for x in 0..self.width {
            self.active[x] = false;
            self.active[(self.height - 1) * self.width + x] = false;
        }
        for row in self.active.chunks_mut(self.width) {
            row[0] = false;
            row[self.width - 1] = false;
        }
    }
    pub(crate) fn inside_rim(&self, i: usize) -> bool {
        let x = i % self.width;
        let z = i / self.width;
        x > 0 && x + 1 < self.width && z > 0 && z + 1 < self.height
    }
    pub(crate) fn set_world_corner(&mut self, corner: [f64; 2]) {
        self.world_offset = corner;
        self.origin = [self.pitch * 0.5; 2];
    }

    pub(crate) fn local_point(&self, x: impl Into<f64>, z: impl Into<f64>) -> [f32; 2] {
        [
            (x.into() - self.world_offset[0]) as f32,
            (z.into() - self.world_offset[1]) as f32,
        ]
    }

    pub(crate) fn world_origin(&self, corner: bool) -> [f64; 2] {
        let shift = if corner {
            f64::from(self.pitch) / 2.
        } else {
            0.
        };
        std::array::from_fn(|i| self.world_offset[i] + (f64::from(self.origin[i]) - shift))
    }

    pub fn pos(&self, i: usize) -> (f32, f32) {
        (
            self.origin[0] + (i % self.width) as f32 * self.pitch,
            self.origin[1] + (i / self.width) as f32 * self.pitch,
        )
    }
    pub fn top(&self, i: usize) -> f32 {
        self.bed[i] + self.lava[i] + self.sediment[i]
    }
    pub fn is_below_sea(&self, y: f64) -> bool {
        self.sea_level.is_some_and(|sl| y <= f64::from(sl))
    }
    pub fn sea_dry(&self, y: f64) -> bool {
        self.sea_level.is_none_or(|sl| y > f64::from(sl) + 0.1)
    }
    pub fn sea_head(&self, ground: f64, head: f64) -> f64 {
        match self.sea_level {
            Some(sl) => head.max(f64::from(sl)),
            None => head.max(ground),
        }
    }
    pub(crate) fn translate_rock(&mut self, i: usize, metres: f32) -> f32 {
        let before = self.bed[i];
        self.bed[i] += metres;
        let delta = self.bed[i] - before;
        self.displacement[i] += delta;
        for interval in &mut self.caves[i] {
            interval[0] += delta;
            interval[1] += delta;
        }
        if let Some(p) = self.ecology.plants.get_mut(&i) {
            if let Some(c) = &mut p.collar_ground_m {
                *c += delta;
            }
        }
        if let Some(cs) = self.ecology.companions.get_mut(&i) {
            for p in cs.values_mut() {
                if let Some(c) = &mut p.collar_ground_m {
                    *c += delta;
                }
            }
        }
        delta
    }
    pub fn heights(&self) -> Vec<f32> {
        (0..self.bed.len()).map(|i| self.top(i)).collect()
    }
    pub fn void_thickness(&self, i: usize) -> f32 {
        self.caves[i].iter().map(|v| v[1] - v[0]).sum()
    }
    /// When erosion reaches the roof of a void the next grain comes from its floor.
    pub fn detach_bed(&mut self, i: usize, demand: f32) -> f32 {
        let removed = self.detach_solid(i, demand);
        self.remove_tissue(i, removed);
        if removed > 0. {
            self.refresh_bed_material(i);
        }
        removed
    }

    pub(crate) fn refresh_bed_material(&mut self, i: usize) {
        let Some(substrate) = &self.substrate else {
            return;
        };
        let [x, z] = crate::voxel::column::corner(self, i);
        let half = f64::from(self.pitch) * 0.5;
        let column = crate::voxel::detail::Column::at(self, i, x + half, z + half);
        let m = column.material(self, i, column.layers.bed.next_down());
        if m > 0 && self.rock[i] != m - 1 {
            self.rock[i] = m - 1;
            self.cohesion[i] = substrate.cohesion(m);
            self.weathering[i] = substrate.weathering(m);
        }
    }

    fn remove_tissue(&mut self, i: usize, thickness: f32) {
        let layer = self.roots[i] + self.mycelium[i];
        if layer > 0. && thickness > 0. {
            let remaining = (1. - thickness / layer).max(0.);
            self.roots[i] *= remaining;
            self.mycelium[i] *= remaining;
        }
    }

    fn detach_solid(&mut self, i: usize, demand: f32) -> f32 {
        if self.caves[i].is_empty() {
            let removed = demand.min((self.bed[i] - self.floor).max(0.));
            self.bed[i] -= removed;
            return removed;
        }
        let mut left = demand;
        while left > 0. && self.bed[i] > self.floor {
            let contact = self.caves[i]
                .last()
                .map_or(self.floor, |v| v[1].max(self.floor));
            let available = (self.bed[i] - contact).max(0.);
            let removed = left.min(available);
            self.bed[i] -= removed;
            left -= removed;
            if removed < available || self.bed[i] <= self.floor {
                break;
            }
            if let Some([bottom, _]) = self.caves[i].pop() {
                self.bed[i] = bottom;
            }
        }
        demand - left
    }
    /// Expand the existing passage by this cycle's dissolution on both contacts.
    pub fn dissolve_seam(&mut self, i: usize, centre: f32, cut: f32) -> f32 {
        if cut <= 0. || self.bed[i] <= self.floor {
            return 0.;
        }
        let before = self.bed[i] - self.void_thickness(i);
        if centre >= self.bed[i] {
            return self.detach_bed(i, cut);
        }
        let tissue_base = self.bed[i] - self.roots[i] - self.mycelium[i];
        let intervals = &mut self.caves[i];
        let (mut lo, mut hi) = intervals
            .iter()
            .find(|v| v[0] <= centre && centre <= v[1])
            .map_or((centre, centre), |v| (v[0], v[1]));
        lo = (lo - cut).max(self.floor);
        hi = (hi + cut).min(self.bed[i]);
        if lo >= hi {
            return 0.;
        }
        let first = intervals.partition_point(|v| v[1] < lo);
        let mut end = first;
        while end < intervals.len() && intervals[end][0] <= hi {
            lo = lo.min(intervals[end][0]);
            hi = hi.max(intervals[end][1]);
            end += 1;
        }
        let already_void: f32 = intervals[first..end]
            .iter()
            .map(|&[a, b]| (b - a.max(tissue_base)).max(0.))
            .sum();
        let dissolved_tissue = (hi - lo.max(tissue_base)).max(0.) - already_void;
        if hi >= self.bed[i] {
            self.bed[i] = lo;
            intervals.drain(first..end);
        } else {
            intervals.splice(first..end, [[lo, hi]]);
        }
        self.remove_tissue(i, dissolved_tissue);
        if hi >= self.bed[i] {
            self.refresh_bed_material(i);
        }
        (before - self.bed[i] + self.void_thickness(i)).max(0.)
    }
    fn ensure_strata(&mut self, i: usize) {
        if self.strata[i].is_empty() && (self.lava[i] > 0. || self.sediment[i] > 0.) {
            if self.lava[i] > 0. {
                self.strata[i].push((7, self.lava[i]));
            }
            let sand = self.ecology.sand.get(i).copied().unwrap_or(0.);
            let gravel = (self.sediment[i] - self.ash[i] - sand).max(0.);
            if gravel > 0. {
                self.strata[i].push((5, gravel));
            }
            if sand > 0. {
                self.strata[i].push((2, sand));
            }
            if self.ash[i] > 0. {
                self.strata[i].push((11, self.ash[i]));
            }
        }
    }

    pub(crate) fn deposit_layer(&mut self, i: usize, mat: u8, thickness: f32) {
        if thickness <= 0. {
            return;
        }
        self.ensure_strata(i);
        if let Some(last) = self.strata[i].last_mut().filter(|(m, _)| *m == mat) {
            last.1 += thickness;
        } else {
            self.strata[i].push((mat, thickness));
        }
        match mat {
            11 => {
                self.sediment[i] += thickness;
                self.ash[i] += thickness;
            }
            2 => {
                self.sediment[i] += thickness;
                if self.ecology.sand.is_empty() {
                    self.ecology.sand.resize(self.bed.len(), 0.);
                }
                self.ecology.sand[i] += thickness;
            }
            5 => self.sediment[i] += thickness,
            7 => self.lava[i] += thickness,
            _ => {}
        }
    }

    /// Strip material from the top of the deposit stack, preserving underlying strata.
    /// Returns `(sediment, ash, sand, lava)` removed.
    pub(crate) fn strip_top(&mut self, i: usize, demand: f32, include_lava: bool) -> (f32, f32, f32, f32) {
        if demand <= 0. {
            return (0., 0., 0., 0.);
        }
        self.ensure_strata(i);
        let mut left = demand;
        let (mut sed, mut ash, mut sand, mut lava) = (0., 0., 0., 0.);
        while left > 0. {
            let Some(&(mat, thick)) = self.strata[i].last() else {
                break;
            };
            if mat == 7 && !include_lava {
                break;
            }
            let take = left.min(thick);
            left -= take;
            match mat {
                11 => {
                    sed += take;
                    ash += take;
                }
                2 => {
                    sed += take;
                    sand += take;
                }
                5 => sed += take,
                7 => lava += take,
                _ => {}
            }
            if take >= thick {
                self.strata[i].pop();
            } else {
                self.strata[i].last_mut().unwrap().1 -= take;
            }
        }
        self.sediment[i] = (self.sediment[i] - sed).max(0.);
        self.ash[i] = (self.ash[i] - ash).max(0.);
        if let Some(s) = self.ecology.sand.get_mut(i) {
            *s = (*s - sand).max(0.);
        }
        self.lava[i] = (self.lava[i] - lava).max(0.);
        (sed, ash, sand, lava)
    }

    /// Strip loose deposits from the top of a column, including their tracers.
    pub(crate) fn strip_sediment(&mut self, i: usize, demand: f32) -> (f32, f32) {
        let (sed, ash, _, _) = self.strip_top(i, demand, false);
        (sed, ash)
    }

    pub(crate) fn top_deposit_material(&self, i: usize) -> Option<u8> {
        let mut depth = 0.;
        for &(mat, thick) in self.strata[i].iter().rev() {
            depth += thick;
            if depth > 0.02 || thick > 0.02 {
                return Some(mat);
            }
        }
        None
    }

    pub fn surface_material(&self, i: usize) -> u8 {
        if let Some(mat) = self.top_deposit_material(i) {
            match mat {
                11 if self.ash[i] > 0.26 => return 10,
                2 if self.ecology.sand.get(i).is_some_and(|s| *s > 0.02) => return 1,
                5 if self.sediment[i] > 1. => return 4,
                7 if self.lava[i] > 0.4 => return 6,
                _ => {}
            }
        }
        if self.ash[i] > 0.26 {
            10
        } else if self
            .ecology
            .sand
            .get(i)
            .is_some_and(|s| *s > 0.02 && *s >= 0.5 * self.sediment[i])
        {
            1
        } else if self.sediment[i] > 1. {
            4
        } else if self.lava[i] > 0.4 {
            6
        } else {
            self.rock[i]
        }
    }
    /// Air is 0, solid material is its stable palette index plus one.
    pub fn voxel(&self, i: usize, y: f32) -> u8 {
        let [x, z] = crate::voxel::column::corner(self, i);
        let half = f64::from(self.pitch) / 2.;
        let material = if crate::voxel::column::detailed(self, i) {
            crate::voxel::detail::Column::at(self, i, x + half, z + half).material(
                self,
                i,
                f64::from(y),
            )
        } else {
            self.column_voxel(i, f64::from(y))
        };
        self.minerals.seams.get(&i).and_then(|s| s.profile(self,i)
            .material(glam::DVec3::new(x+half,f64::from(y),z+half),material)).unwrap_or(material)
    }
    pub(crate) fn column_voxel(&self, i: usize, y: f64) -> u8 {
        if y > f64::from(self.top(i))
            || self.caves[i]
                .iter()
                .any(|&[a, b]| f64::from(a) <= y && y < f64::from(b))
        {
            0
        } else if y > f64::from(self.bed[i]) {
            if !self.strata[i].is_empty() {
                let mut h = f64::from(self.bed[i]);
                for &(mat, thick) in &self.strata[i] {
                    h += f64::from(thick);
                    if y <= h {
                        return mat;
                    }
                }
                return self.strata[i].last().map_or(self.rock[i] + 1, |&(m, _)| m);
            }
            if y > f64::from(self.bed[i] + self.lava[i]) {
                if self.ash[i] > 0. && y > f64::from(self.top(i) - self.ash[i]) {
                    11
                } else if y > f64::from(
                    self.top(i) - self.ash[i] - self.ecology.sand.get(i).copied().unwrap_or(0.),
                ) {
                    2
                } else {
                    5
                }
            } else {
                7
            }
        } else {
            self.rock[i] + 1
        }
    }
    pub fn offset(&self, i: usize, dx: isize, dz: isize) -> Option<usize> {
        let x = (i % self.width).checked_add_signed(dx)?;
        let z = (i / self.width).checked_add_signed(dz)?;
        (x < self.width && z < self.height).then_some(z * self.width + x)
    }
    pub fn variation_phase(seed: u32) -> f32 {
        hash(0, 0, seed) as f32 / u32::MAX as f32 * 2. * PI
    }
}

pub(crate) fn swap_sparse<T>(field: &mut std::collections::BTreeMap<usize, T>, a: usize, b: usize) {
    let first = field.remove(&a);
    if let Some(second) = field.remove(&b) {
        field.insert(a, second);
    }
    if let Some(first) = first {
        field.insert(b, first);
    }
}
