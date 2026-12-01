use crate::recipe::{hash, noise, smooth, Recipe, Weather, HARDNESS, MATERIALS};
use std::f32::consts::PI;

/// Cell-centred columns in metres. Stratigraphy and dissolved intervals travel with the bed.
#[derive(Clone)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
    pub pitch: f32,
    pub origin: [f32; 2],
    pub active: Vec<bool>,
    pub floor: f32,
    pub displacement: Vec<f32>,
    pub bed: Vec<f32>,
    pub lava: Vec<f32>,
    pub sediment: Vec<f32>,
    pub ash: Vec<f32>,
    pub initial_ash: Vec<f32>,
    pub rain: Vec<f32>,
    pub water: Vec<f32>,
    /// Equivalent embedded organic thickness in metres, carried by the ground column.
    pub roots: Vec<f32>,
    pub mycelium: Vec<f32>,
    pub change: Vec<f32>,
    pub original: Vec<f32>,
    pub rock: Vec<u8>,
    pub cohesion: Vec<f32>,
    pub weathering: Vec<f32>,
    pub caves: Vec<Vec<[f32; 2]>>,
    pub ash_emitted: f64,
    pub ash_exported: f64,
}
impl Grid {
    pub fn empty(w: usize, h: usize, p: f32) -> Self {
        let n = w * h;
        Self {
            origin: [-(w as f32 - 1.) * p / 2., -(h as f32 - 1.) * p / 2.],
            active: vec![true; n],
            floor: -100.,
            displacement: vec![0.; n],
            width: w,
            height: h,
            pitch: p,
            bed: vec![0.; n],
            lava: vec![0.; n],
            sediment: vec![0.; n],
            ash: vec![0.; n],
            initial_ash: vec![0.; n],
            rain: vec![0.; n],
            water: vec![0.; n],
            roots: vec![0.; n],
            mycelium: vec![0.; n],
            change: vec![0.; n],
            original: vec![],
            rock: vec![0; n],
            cohesion: vec![0.; n],
            weathering: vec![1.; n],
            caves: vec![Vec::new(); n],
            ash_emitted: 0.,
            ash_exported: 0.,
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
        }
        g
    }

    pub(crate) fn add_rain(&mut self, event: &Weather, influence: Option<&[u8]>) -> f64 {
        let angle = (event.bearing as f32).to_radians();
        let radius = event.radius as f32;
        let mut change = 0.;
        for i in 0..self.bed.len() {
            if !self.active[i] {
                continue;
            }
            let (x, z) = self.pos(i);
            let (dx, dz) = ((x - event.x as f32) / radius, (z - event.z as f32) / radius);
            let along = dx * angle.sin() - dz * angle.cos();
            let across = dx * angle.cos() + dz * angle.sin();
            let spread = 0.46 + 0.16 * along.max(0.);
            let rain = event.strength as f32
                * 0.28
                * smooth(-1., 0., along)
                * (1. - smooth(4., 6., along))
                * (-along.max(0.) - 0.5 * (across / spread).powi(2)).exp()
                * 0.46
                / spread;
            let previous = self.rain[i];
            self.rain[i] += rain * influence.map_or(1., |mask| f32::from(mask[i]) / 255.);
            change += f64::from(self.rain[i]) - f64::from(previous);
        }
        change
    }

    pub(crate) fn ashfall(
        event: &Weather,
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
                source: [event.x as f32, event.z as f32],
                direction: [angle.sin(), -angle.cos()],
                volume: volume * fraction,
                length: radius * reach,
            };
            *exported += crate::environment::deposit(field, width, origin, pitch, &plume);
        }
        volume
    }

    pub(crate) fn initialize_weather(&mut self, events: &[Weather]) {
        for event in events {
            if event.kind == "ash" {
                self.ash_emitted += Self::ashfall(
                    event,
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
        self.sediment.clone_from(&self.ash);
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
    pub fn pos(&self, i: usize) -> (f32, f32) {
        (
            self.origin[0] + (i % self.width) as f32 * self.pitch,
            self.origin[1] + (i / self.width) as f32 * self.pitch,
        )
    }
    pub fn top(&self, i: usize) -> f32 {
        self.bed[i] + self.lava[i] + self.sediment[i]
    }
    pub fn heights(&self) -> Vec<f32> {
        (0..self.bed.len()).map(|i| self.top(i)).collect()
    }
    pub fn void_thickness(&self, i: usize) -> f32 {
        self.caves[i].iter().map(|v| v[1] - v[0]).sum()
    }
    /// When erosion reaches the roof of a void the next grain comes from its floor.
    pub fn detach_bed(&mut self, i: usize, demand: f32) -> f32 {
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
        if hi >= self.bed[i] {
            self.bed[i] = lo;
            intervals.drain(first..end);
        } else {
            intervals.splice(first..end, [[lo, hi]]);
        }
        (before - self.bed[i] + self.void_thickness(i)).max(0.)
    }
    pub fn surface_material(&self, i: usize) -> u8 {
        if self.ash[i] > 0.26 {
            10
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
        if y > self.top(i) || self.caves[i].iter().any(|&[a, b]| a <= y && y < b) {
            0
        } else if y > self.bed[i] + self.lava[i] {
            if self.ash[i] > 0. && y > self.top(i) - self.ash[i] {
                11
            } else {
                5
            }
        } else if y > self.bed[i] {
            7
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
