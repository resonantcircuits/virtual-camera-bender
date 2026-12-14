//! Lateral chromatic aberration: the red and blue images scaled about the optical axis.
//!
//! The model and its formulas are documented in the [`scene`](super) module header.

use std::f64::consts::PI;

use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::{ParallelSlice, ParallelSliceMut};

use crate::plane::Plane;
use crate::preset::OpticsBend;
use crate::{Camera, Scene, math};

/// Half-width of the Lanczos window in samples: six taps per output sample.
///
/// Three lobes keep a shift of a fraction of a pixel sharp: at a half-pixel shift the
/// response at half the Nyquist frequency is 1.02, where a cubic convolution gives 0.88
/// and linear interpolation 0.71. Fewer lobes soften the shifted channels against
/// green; more cost taps for no visible gain.
const LOBES: i64 = 3;

/// Taps of one output sample: `2 * LOBES`.
const TAPS: usize = 2 * LOBES as usize;

/// The lens's lateral colour on the sensor, resolved: each image's magnification about the axis.
///
/// Built by [`Params::resolve`](super::Params::resolve) from the camera's `[lens]
/// lateral_ca_frac`, which the preset's `[bend.optics]` may replace, and the bend's
/// `decentre_frac`; absent where neither red nor blue is displaced. The model is
/// described in the [`scene`](super) module header.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LateralCa {
    /// Radial displacement of the red and blue images against green at the corner.
    ///
    /// As fractions of the half diagonal, positive outward; each image is scaled by
    /// `1 + frac` about the axis.
    pub frac: [f64; 2],
    /// Optical axis off the frame's centre, in fractions of the half width and height.
    pub decentre_frac: [f64; 2],
}

impl LateralCa {
    /// Resolves the lens of `camera` as `bend` leaves it; `None` without lateral colour.
    pub(super) fn resolve(camera: &Camera, bend: Option<&OpticsBend>) -> Option<Self> {
        let frac = bend
            .and_then(|bend| bend.lateral_ca_frac)
            .unwrap_or(camera.lens.lateral_ca_frac);
        let decentre_frac = bend.map_or([0.0, 0.0], |bend| bend.decentre_frac);
        frac.iter().any(|&f| f != 0.0).then_some(Self {
            frac,
            decentre_frac,
        })
    }

    /// Returns the magnification of the red and blue images against green, `1 + frac`.
    #[must_use]
    pub fn magnification(&self) -> [f64; 2] {
        self.frac.map(|f| 1.0 + f)
    }

    /// Scales the red and blue planes of `scene` about the axis, in place.
    ///
    /// Green stays where it is; a channel without displacement is left untouched. The
    /// result is clipped at zero, since the interpolation's lobes may undershoot next to
    /// a bright edge. `taps` and `tmp` are working memory.
    pub(super) fn apply(&self, scene: &mut Scene, taps: &mut Taps, tmp: &mut Plane<f32>) {
        let [red, _, blue] = scene.planes_mut();
        for ((plane, frac), magnification) in [red, blue]
            .into_iter()
            .zip(self.frac)
            .zip(self.magnification())
        {
            if frac != 0.0 {
                self.scale(plane, magnification, taps, tmp);
            }
        }
    }

    /// Scales one plane by `magnification` about the axis, in place, clipped at zero.
    ///
    /// The scaling about a point is separable: rows are resampled across, then columns
    /// down, each with weights that depend only on the output column or row.
    pub(super) fn scale(
        &self,
        plane: &mut Plane<f32>,
        magnification: f64,
        taps: &mut Taps,
        tmp: &mut Plane<f32>,
    ) {
        let (width, height) = (plane.width(), plane.height());
        if width == 0 || height == 0 {
            return;
        }
        if tmp.width() != width || tmp.height() != height {
            *tmp = Plane::new(width, height);
        }
        let axis = self.axis(width, height);
        taps.across.fill(width, axis[0], magnification);
        taps.down.fill(height, axis[1], magnification);
        let across = &taps.across;
        let row_len = width as usize;
        tmp.data_mut()
            .par_chunks_mut(row_len)
            .zip(plane.data().par_chunks(row_len))
            .for_each(|(out, row)| {
                for (x, value) in out.iter_mut().enumerate() {
                    let (start, weights) = across.at(x);
                    *value = (0i64..)
                        .zip(weights)
                        .map(|(k, &w)| w * row[across.index(start, k)])
                        .sum();
                }
            });
        let down = &taps.down;
        let source = &*tmp;
        plane
            .data_mut()
            .par_chunks_mut(row_len)
            .enumerate()
            .for_each(|(y, out)| {
                let (start, weights) = down.at(y);
                out.fill(0.0);
                for (k, &w) in (0i64..).zip(weights) {
                    let row = source.row(down.index(start, k) as u32);
                    for (value, &sample) in out.iter_mut().zip(row) {
                        *value = w.mul_add(sample, *value);
                    }
                }
                for value in out.iter_mut() {
                    *value = value.max(0.0);
                }
            });
    }

    /// Returns the optical axis on a `width` by `height` sensor, in pixels from the top left.
    fn axis(&self, width: u32, height: u32) -> [f64; 2] {
        let half = [0.5 * f64::from(width), 0.5 * f64::from(height)];
        [0, 1].map(|i| half[i] * (1.0 + self.decentre_frac[i]))
    }
}

/// The resampling weights of both axes, reused across frames.
#[derive(Debug, Clone, Default)]
pub(super) struct Taps {
    across: Axis,
    down: Axis,
}

/// The Lanczos taps of every output sample along one axis.
#[derive(Debug, Clone, Default)]
struct Axis {
    /// Source index of each output sample's first tap, before clamping to the axis.
    start: Vec<i64>,
    /// The taps' normalised weights.
    weights: Vec<[f32; TAPS]>,
    /// Samples along the axis.
    len: i64,
}

impl Axis {
    /// Computes the taps of `len` output samples scaled by `magnification` about `axis`.
    ///
    /// Output sample `i`, centred at `i + 1/2` pixels, reads the source at
    /// `axis + (i + 1/2 - axis) / magnification`: the image there is magnified about the
    /// axis. Each tap weighs `sinc(t) sinc(t / 3)` at its distance `t` from that point,
    /// normalised to sum to one, so a flat field stays flat.
    fn fill(&mut self, len: u32, axis: f64, magnification: f64) {
        self.len = i64::from(len);
        self.start.clear();
        self.weights.clear();
        for i in 0..len {
            let centre = f64::from(i) + 0.5;
            // The source position in sample coordinates, sample k centred at k + 1/2.
            let source = axis + (centre - axis) / magnification - 0.5;
            let base = source.floor();
            let start = base as i64 - (LOBES - 1);
            let mut weights = [0.0f64; TAPS];
            for (k, weight) in (0i64..).zip(weights.iter_mut()) {
                *weight = lanczos(source - (start + k) as f64);
            }
            let total: f64 = weights.iter().sum();
            self.start.push(start);
            self.weights.push(weights.map(|w| (w / total) as f32));
        }
    }

    /// Returns the first tap's source index and the weights of output sample `i`.
    fn at(&self, i: usize) -> (i64, &[f32; TAPS]) {
        (self.start[i], &self.weights[i])
    }

    /// Returns the source index of tap `k` from `start`, the edge sample repeated beyond the axis.
    fn index(&self, start: i64, k: i64) -> usize {
        (start + k).clamp(0, self.len - 1) as usize
    }
}

/// Returns the Lanczos-3 kernel at the distance `t` in samples.
fn lanczos(t: f64) -> f64 {
    if t == 0.0 {
        return 1.0;
    }
    let lobes = LOBES as f64;
    if t.abs() >= lobes {
        return 0.0;
    }
    let x = PI * t;
    lobes * math::sin(x) * math::sin(x / lobes) / (x * x)
}
