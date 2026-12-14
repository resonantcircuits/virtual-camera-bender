//! Exposure: scene radiance integrated into photosite charge behind the colour filters.
//!
//! The sensor is an interline CCD with a Bayer colour filter array, on the A520 RGGB
//! (`[sensor] cfa`): photosite `(0, 0)` is red, `(1, 0)` and `(0, 1)` are green,
//! `(1, 1)` is blue, repeating every two columns and rows. [`expose`] computes the
//! electrons of every photosite in this order (research section 3 for the numbers):
//!
//! 1. Exposure: `radiance[filter] * white_fraction * full_well_e * exposure_s /
//!    nominal_exposure_s * exposure_scale`, so at the nominal exposure reference white
//!    fills `white_fraction` of the well and a longer exposure collects
//!    proportionally more charge. `exposure_scale` is auto-exposure's correction on
//!    top of the set exposure: 1 unless auto-exposure meters the scene
//!    ([`Ae::Scene`]), when it is `target / luminance`, the luminance being the
//!    prepared scene's mean times `exposure_s / nominal_exposure_s`, clamped to two
//!    stops either way (with a light leak, `(target - leak) / luminance`, below). The
//!    luminance weighs the channels as the image processor's metering of the mosaic
//!    would: with a preset's `[isp] cfa_phase` the processor takes sites for other
//!    colours, and channel `a` weighs `Σ_b w_b * share(b, a)`, `w_b` the weight of
//!    channel `b` and `share(b, a)` the fraction of the sites taken for `b` that are
//!    `a` (see [`isp`](crate::isp)). The
//!    image processor's auto-exposure servo sets it instead once it has metered a
//!    frame ([`Params::exposure_scale`]). Auto-exposure therefore compensates a changed
//!    exposure time within its two stops, as the camera's aperture would; with a fixed
//!    exposure the time alone sets the brightness. A light leak through the body adds
//!    its own charge here, which `exposure_scale` does not scale (below).
//! 2. Photo-response non-uniformity: a fixed gain `1 + prnu * N(0, 1)` per photosite.
//! 3. Dark signal: the mean dark charge `dark_e_per_s * k * exposure_s`, `k` the
//!    Arrhenius factor of the sensor's temperature (below), spread over the photosites
//!    as `max(0, 1 + dark_nonuniformity * N(0, 1))` of it, or times 50 to 500
//!    (log-uniform) at the `hot_pixels_per_mpix` hot photosites, the spread's tail;
//!    plus the output amplifier's glow, which falls off from the readout's first
//!    corner (below); plus a fixed offset `dsnu_e * N(0, 1)`, the readout chain's
//!    offset non-uniformity, which neither the temperature nor the exposure moves.
//!    PRNU, the dark spread, DSNU and hot photosites hash the photosite coordinates
//!    with the camera's `unit_seed`, so they are the same in every frame and every
//!    preset.
//! 4. Shot noise: Gaussian with variance equal to the electron count, drawn per
//!    photosite and frame from the preset seed and the frame index. The Gaussian
//!    stands in for the Poisson distribution; it is accurate above a few tens of
//!    electrons, and below that it is symmetric where Poisson is skewed, so deep
//!    shadows are slightly too dark on average after the clip at zero charge.
//! 5. Full well and anti-blooming: the vertical overflow drain under each photosite
//!    absorbs up to `antibloom_ratio` full wells of excess charge. Charge beyond the
//!    well plus the drain spills into the column, half up and half down; spilled
//!    charge fills the wells and drains it meets until it is absorbed or leaves the
//!    array. The visible charge is then clipped at the well. Well and drain are the
//!    camera's at the nominal substrate bias and move with it, the well one way and
//!    the drain the other (below).
//! 6. Interline smear, when the readout uses the electronic shutter (movie mode):
//!    light reaching the vertical register adds the same charge to every photosite
//!    of a column (below). A light leak, which no shutter blocks, smears in both
//!    modes.
//!
//! A damaged array, from a preset's `[bend.sensor]` defect densities, acts twice:
//! between steps 4 and 5 its dead photosites lose their charge and its hot ones gain
//! their dark charge with its shot noise, and after step 6 its vertical registers act
//! on the packets as they carry them out (below).
//!
//! # Temperature and substrate bias
//!
//! A preset's `[bend.sensor]` sets the sensor's temperature `T`, by default the
//! camera's `reference_temp_c`, `T_ref`, and its substrate bias `V`, by default the
//! camera's nominal `substrate_v`, `V_nom`. At the defaults every factor below is
//! exactly 1 and every term added is absent, so the charge is bit-identical to the
//! camera's without the section.
//!
//! - **Dark current.** Thermal generation in silicon follows the Arrhenius rule; near
//!   room temperature a CCD's dark current doubles every `dark_doubling_c` degrees
//!   (C: 6 to 8 °C). The factor `k = 2^((T - T_ref) / dark_doubling_c)` multiplies
//!   `dark_e_per_s`, and with it the dark current's spread over the photosites and
//!   every hot photosite, whose multiple of the mean stays its own. The spread is a
//!   fixed relative one (`dark_nonuniformity`, PROVISIONAL: tens of per cent for CCDs),
//!   so the fixed pattern of a dark frame grows in proportion to its dark charge,
//!   `k * exposure_s`: a hot long exposure turns grainy where a short one at the same
//!   heat stays nearly clean. The masked optical-black photosites share the temperature
//!   ([`readout::Params::dark_e`](crate::readout::Params::dark_e)), so the image
//!   processor's black clamp removes the mean dark: what shows is its spread and shot
//!   noise as grain, the hot photosites as crosses after the demosaic, the glow and
//!   clipping.
//! - **Read noise.** The output amplifier's noise rises `read_noise_per_c` per degree,
//!   `1 + read_noise_per_c * (T - T_ref)`, at least 0 (PROVISIONAL). The analog front
//!   end adds the read noise, so this stage reports the factor,
//!   [`Params::read_noise_scale`], and the simulator applies it to the AFE's
//!   `read_noise_e`.
//! - **Amplifier glow.** The output amplifier sits at the corner of the array that the
//!   readout samples first: the first column of the first row read, row 0 for a
//!   top-down readout and the last row for a bottom-up one, in the sensor's landscape
//!   orientation; the optical-black columns between it and the image are ignored. Its
//!   glow adds the dark charge `amp_glow_e_per_s * (k - 1) * exposure_s * e^(-d / r)`,
//!   `d` the distance from that photosite and `r = amp_glow_radius_frac`, both as
//!   fractions of the width (PROVISIONAL). The dark current at the reference
//!   temperature, `dark_e_per_s` with its non-uniformity and hot photosites, is the
//!   sensor as characterised, the amplifier's share included; heating adds to it,
//!   and near the amplifier more, so the glow grows with the dark current's rise
//!   `k - 1` and is absent at or below the reference temperature. It carries the
//!   shot noise of the dark charge it joins. Long exposures at temperature therefore
//!   glow in that corner, after short ones have shown grain and hot crosses.
//! - **Substrate bias.** On an interline CCD with a vertical overflow drain the
//!   substrate voltage sets the barrier between each photodiode and the substrate
//!   below it. Raising the bias lowers the barrier: the well holds less, and the excess
//!   drains all the more readily, so a raised bias clips without blooming. Lowering it
//!   raises the barrier: the well deepens, and before the excess reaches the drain it
//!   spills into the column, so a lowered bias blooms. The well is `full_well_e * w`
//!   with `w = clamp(1 - full_well_frac_per_v * (V - V_nom), 0.05, 2)` (PROVISIONAL:
//!   the well halves two volts above nominal). The drain absorbs `antibloom_ratio * u`
//!   nominal full wells beyond the well, with
//!   `u = clamp(1 - (V_nom - V) / drain_loss_v, 0, 1)`: all of it at the nominal bias
//!   and above, none `drain_loss_v` below it (PROVISIONAL: 2 V). Reference white's
//!   charge ([`Params::white_e`]) stays on the nominal well, so metering is unchanged
//!   and a raised bias clips reference white once the well falls below it; the image
//!   processor, which assumes the nominal well, develops the clipped highlights
//!   off-white. In movie mode the electronic shutter clears the photodiodes by pulsing
//!   the substrate; a bias more than a volt below nominal weakens the pulse, the charge
//!   it leaves behind leaks into the vertical register during the transfer, and the
//!   smear grows by the factor `1 + (V_nom - 1 - V)`, one more smear per volt
//!   (PROVISIONAL). Still mode, behind the mechanical shutter, has no smear to grow.
//!
//! The section has no state and draws no randomness of its own: the glow joins the
//! dark charge before its shot noise is drawn.
//!
//! # Light leak
//!
//! A preset's `[bend.leak]` lets light into the body behind the lens: a drilled hole,
//! an opened seam, a loosened lens mount. The light bypasses the aperture, the
//! shutter and the IR-cut filter and, unfocused and scattered by the cavity, falls on
//! the sensor as a soft glow from one edge, brightest at the opening. Each photosite
//! collects
//!
//! `leak_e = edge_e[filter] * e^(-d / spread)`,
//!
//! `d` the distance of the photosite's centre from `edge` in photosite pitches and
//! `spread` the leak's `spread_frac` of the sensor's width for a left or right leak,
//! of its height for a top or bottom one, at the virtual sensor's size, so a
//! match-input render shows the native leak downscaled (PROVISIONAL shape: a diffuse
//! opening). The edge lies in the sensor's landscape orientation, like the amplifier
//! glow's corner: when the camera is held in portrait the simulator turns the
//! developed frame back afterwards, and the leak turns with it.
//!
//! The light's colour takes the scene's path into the sensor's primaries
//! ([`scene`](crate::scene)): its linear sRGB `radiance * colour`, in multiples of
//! reference white, goes through the camera's colour matrix and the inverse of the
//! daylight white-balance gains `wb = [wb_r_gain, 1, wb_b_gain]`, and a negative
//! response clips at zero. The light also passes behind the IR-cut filter, so its
//! near infrared `radiance * nir` adds `nir_response[c]` of itself to channel `c`, in
//! the same units (reference white gives 1 in green). At the edge, over the exposure,
//!
//! `edge_e[c] = (max(0, (srgb_to_cam * radiance * colour)[c] / wb[c]) + radiance *
//! nir * nir_response[c]) * white_fraction * full_well_e * exposure_s /
//! nominal_exposure_s`.
//!
//! A white leak without near infrared therefore develops neutral under the daylight
//! balance, and daylight's near infrared, `nir = 1`, turns it pink, the full-spectrum
//! look. The charge grows with the exposure time, for the leak shines while the
//! photodiodes integrate, but not with `exposure_scale`, which stands for the
//! aperture the leak bypasses.
//!
//! The leak's charge joins the scene's photo-charge before the photo-response
//! non-uniformity, so it takes PRNU, dark charge, shot noise, the well, the drain and
//! the spill as scene light does: a bright leak clips and, on a lowered substrate
//! bias, blooms. In movie mode the vertical register sees the leak with the scene:
//! the smear's `mean_e` (below) is the column's mean charge of both. In still mode the
//! mechanical shutter blocks the scene during the transfer but not the leak, which
//! enters behind it and keeps shining: the smear formula applies to the leak's column
//! means alone, times the substrate bias's shutter factor (PROVISIONAL: the leak's
//! light reaches the vertical register as the scene's does). A bright leak thus
//! streaks every row of its columns in a still, the rows it does not reach included.
//! The masked optical-black photosites stay dark, so the black clamp leaves the leak
//! in the image.
//!
//! Scene auto-exposure meters through the sensor, so it sees the leak. With `l` the
//! leak's mean charge over the frame, its channels weighed as the scene's and divided
//! by `white_fraction * full_well_e`, the units of the scene's metered luminance `s`,
//! the scale becomes `(target - l) / s`, clamped to two stops either way as without
//! the leak, and two stops under wherever `l` alone reaches the target. The
//! auto-exposure servo meters the bent raw, the leak in it, and needs nothing new.
//!
//! Not modelled: a point hole's falloff, which from a Lambertian opening in a wall
//! square to the sensor at height `h` over it goes as `h x / (h² + x²)²` at the
//! distance `x`, rising from the wall to a peak at `x = h / √3`; light falling on the
//! photodiodes during the movie readout, beyond the smear; the leak's own flicker, the
//! light being steady. The leak has no state and draws no randomness of its own, and
//! every value of it is a knob a running camera keeps.
//!
//! # Column and cluster defects
//!
//! A clean A520 has its factory defects concealed by the processor's defect map, so
//! the camera's nominal is none; damage after the factory is in no map, and the model
//! conceals nothing. A preset's `[bend.sensor]` damages the array, as
//! static discharge, age or a fall does, with five densities, each in defects per
//! megapixel of the camera's native sensor ([`Defects`]):
//!
//! - **A blocked register** (`dead_columns_per_mpix`). An interline CCD moves each
//!   column's packets down its vertical register to the horizontal register, which
//!   lies beside the row read first: row 0 for a top-down readout, the last row for a
//!   bottom-up one. A register blocked or shorted to the substrate at row `r` passes
//!   no packet from beyond it, so the column holds nothing from `r` to the far edge,
//!   whatever the light, while the rows between the defect and the register read as
//!   usual.
//! - **A leaking register site** (`hot_columns_per_mpix`). A generation centre in the
//!   register adds its charge to every packet that crosses it during its line period,
//!   so the column is brighter by that charge from `r` to the far edge. Each leak adds
//!   2 % to 50 % of the nominal full well per packet at the reference temperature
//!   (PROVISIONAL, log-uniform), times the dark current's factor `k`, with its own shot
//!   noise; the register's capacity is taken to exceed the well, so the excess is
//!   clipped downstream by the output stage and the converter.
//! - **A trap** (`trap_columns_per_mpix`, `trap_capacity_e`). A trap at row `r` takes
//!   the first electrons of every packet that crosses it, up to its capacity `C`, and
//!   then releases the fraction `p` of everything it holds into the same packet, so
//!   for the packets `q_n` of rows `r`, `r + 1`, ... (top-down) and the charge `h`
//!   held, starting empty each frame: `t = min(q_n, C)`, `h += t`, `q_n += p h - t`,
//!   `h -= p h`. The charge is conserved, so a long flat run settles where the trap
//!   gives back what it takes; until then, over about `1 / p` rows from the trap and
//!   after every rise of the signal along the column, each packet loses up to `C`.
//!   The column is dark beyond a trap where the signal lies below its capacity and
//!   hardly touched where it lies far above it, and behind a bright run the held
//!   charge returns as a trail into the darker packets after it. Each trap's capacity
//!   is `trap_capacity_e` (default 500 electrons, 4 % of reference white at the
//!   nominal exposure) times a factor of 0.5 to 2, and its release time 20 to 200
//!   native line periods (both PROVISIONAL, log-uniform), `p = 1 - e^(-L / τ)` for the
//!   `L` native lines a virtual row stands for, so the trail keeps its share of the
//!   frame at every sensor size.
//! - **Clusters** (`dead_clusters_per_mpix`, `hot_clusters_per_mpix`). A cluster is a
//!   seed photosite and each of its eight neighbours with the chance 0.35
//!   (PROVISIONAL), 3.8 sites on average. A dead photodiode collects nothing, neither
//!   light nor dark charge; a hot one collects a dark charge of 0.1 to 2 nominal full
//!   wells at the nominal exposure and reference temperature (PROVISIONAL,
//!   log-uniform per cluster), growing with the exposure time and `k`, with its shot
//!   noise, and a cluster beyond the well blooms like scene light.
//!
//! The register defects act on the packets as they leave, after the well, the
//! bloom and the smear, in the order a packet from the far edge meets them; a dead
//! photosite's empty packet still gains a leak's charge on its way out. The demosaic
//! turns a one-column defect into a coloured pair, the processor having no defect map
//! for it.
//!
//! The defects belong to the unit. Every native column hosts a register defect of
//! each kind with the chance `density * native_height * 10^-6`, at a hashed row, and
//! every square of 32 by 32 native photosites seeds a cluster of each kind with the
//! chance `density * 1024 * 10^-6`, at a hashed site; the kinds use their own salts
//! of the camera's `unit_seed`, as the hot photosites do, so a unit keeps its defects
//! from frame to frame, through other sections' changes and the preset's seed, and a
//! higher density keeps the defects of a lower one and adds to them. The virtual
//! sensor shows each at the photosite or column whose span holds the native one's
//! centre, at full strength: the same number of defects at the same fractions of the
//! frame at every size, each one photosite or column wide, so a 300 px gallery tile
//! shows the native render's defects, larger. The hot photosites
//! (`hot_pixels_per_mpix`) are hashed per virtual photosite instead and thin out on a
//! small sensor. The defects are applied to the full array, so in the movie mode's
//! line-skipped readout a column defect stays a column. Resolved once per
//! configuration, the defects cost a pass over their own sites and columns per frame,
//! nothing without them.
//!
//! # Smear
//!
//! Sony quotes smear in decibels by the V/10 method: the smear signal relative to the
//! signal of a bright window one tenth of the image height, at standard video timing,
//! where a charge packet takes about one exposure time to cross the array. The model
//! assumes the vertical register collects light at a fixed fraction of the
//! photodiode's rate, so a packet crossing the array gathers that fraction of the
//! light along its column for the transfer time. Hence, for each column,
//!
//! `smear_e = 10^(smear_db / 20) / 0.1 * mean_e * readout_s / exposure_s`,
//!
//! times the substrate bias's shutter factor above, where `mean_e` is the mean
//! photo-charge of the column before the well limit (the
//! register sees the light, not the clipped well), `readout_s` the time the frame's
//! rows take to read on the sensor's clock, at most the processor's frame period since
//! the sensor reads until VD, and `exposure_s` the integration time. Since `mean_e`
//! grows with the exposure time, the smear charge depends only on the light and the
//! transfer time: a shorter exposure leaves the same streak on a weaker signal.
//! Assumptions: the light reaching the register is uniform along the column (one
//! streak of constant height, no gradient from the position of the packet), the
//! register does not saturate, and the smear charge carries its own shot noise. With
//! the mechanical shutter (still mode) the scene is dark during the transfer and does
//! not smear; only a light leak, behind the shutter, does, its `mean_e` alone in the
//! formula ([`Params::leak_smear_per_electron`]).
//!
//! [`expose`] writes a [`Charge`] plane in electrons at sensor resolution, which
//! [`readout::read`](crate::readout::read) transfers out of the array.

mod defects;

use std::fmt::{self, Display, Formatter};

use rayon::iter::{IndexedParallelIterator, IntoParallelRefMutIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;

use crate::math;
use crate::noise;
use crate::plane::Plane;
use crate::preset::{Edge, IspOverride, LeakBend, Mode};
use crate::readout::Direction;
use crate::scene::Channel;
use crate::validate::positive;
use crate::{Camera, Error, Preset, Scene, Timing, colour};

#[doc(inline)]
pub use defects::{ColumnDefect, ColumnKind, Defects, SiteDefect, SiteKind};

/// Salt of the sensor's temporal noise sources.
const SALT: u32 = noise::salt("sensor");

/// Salt of the unit's fixed pattern seed.
const SALT_UNIT: u32 = noise::salt("sensor.unit");

/// Salt of the photo-response non-uniformity.
const SALT_PRNU: u32 = noise::salt("sensor.prnu");

/// Salt of the dark-signal non-uniformity.
const SALT_DSNU: u32 = noise::salt("sensor.dsnu");

/// Salt of the dark current's relative spread over the photosites.
const SALT_DARK_SPREAD: u32 = noise::salt("sensor.dark.spread");

/// Salt that selects the hot photosites.
const SALT_HOT: u32 = noise::salt("sensor.hot");

/// Salt of the dark-current multiplier of each hot photosite.
const SALT_HOT_RATE: u32 = noise::salt("sensor.hot.rate");

/// Salt of the shot noise of the photosite charge.
const SALT_SHOT: u32 = noise::salt("sensor.shot");

/// Salt of the shot noise of the smear charge.
const SALT_SMEAR: u32 = noise::salt("sensor.smear");

/// Dark current of the weakest hot photosite, in multiples of the mean dark current.
///
/// Hot photosites of consumer CCDs carry 50 to 500 times the mean dark current; the
/// multiplier is drawn log-uniformly over that range.
const HOT_MIN_RATIO: f32 = 50.0;

/// Decades spanned by the hot photosites' dark-current multipliers: 50 to 500.
const HOT_DECADES: f32 = 1.0;

/// Fraction of the image height lit in the V/10 smear measurement (research section 3).
const V10_WINDOW_FRACTION: f32 = 0.1;

/// Columns after which the colour filter array repeats along a row.
///
/// The RGGB Bayer pattern of [`Cfa`]; the leak's column sums down the array are
/// computed for this many columns and shared by the rest.
const CFA_PERIOD: u32 = 2;

/// Smallest exposure scale auto-exposure applies: two stops under the set exposure.
///
/// The model scales the light, as the aperture and shutter of the A520 would within
/// their range at a fixed ISO; beyond two stops the camera would change gain instead.
pub(crate) const AE_MIN_SCALE: f32 = 0.25;

/// Largest exposure scale auto-exposure applies: two stops over the set exposure.
pub(crate) const AE_MAX_SCALE: f32 = 4.0;

/// Rec. 709 luminance weights of linear sRGB, which the exposure meter reproduces.
pub(crate) const LUMINANCE: [f64; 3] = [0.2126, 0.7152, 0.0722];

/// Coldest sensor temperature a camera or preset may give, in degrees Celsius.
///
/// The cold end of the industrial range, about where freeze spray holds a part; the
/// dark current there is a few thousandths of the room-temperature value.
pub(crate) const MIN_TEMPERATURE_C: f64 = -40.0;

/// Hottest sensor temperature a camera or preset may give, in degrees Celsius.
///
/// The usual maximum junction temperature of silicon parts; beyond it a heat gun
/// destroys the sensor rather than bending it.
pub(crate) const MAX_TEMPERATURE_C: f64 = 150.0;

/// Highest substrate bias a camera or preset may give, in volts.
///
/// PROVISIONAL: twice the 9 to 15 V range in which Sony sets the bias of its
/// interline parts; long before it the linear well loss has emptied the well.
pub(crate) const MAX_SUBSTRATE_V: f64 = 30.0;

/// Smallest accepted temperature rise per doubling of the dark current, in degrees Celsius.
///
/// Silicon doubles every 5 to 10 °C near room temperature. A camera file below 3 °C
/// is a typo, and the factor over the whole temperature range, `2^(190 / 3)`, stays
/// far inside single precision.
pub(crate) const MIN_DARK_DOUBLING_C: f64 = 3.0;

/// Largest accepted temperature rise per doubling of the dark current, in degrees Celsius.
///
/// Beyond 30 °C the dark current hardly follows the temperature, which is not silicon.
pub(crate) const MAX_DARK_DOUBLING_C: f64 = 30.0;

/// Smallest well, relative to the nominal, that a raised substrate bias leaves.
///
/// PROVISIONAL: the linear well loss stops at a twentieth of the well, so a bias far
/// above nominal holds a sliver of charge rather than none or a negative capacity.
const MIN_WELL_RATIO: f64 = 0.05;

/// Largest well, relative to the nominal, that a lowered substrate bias gives.
///
/// PROVISIONAL: the barrier cannot rise without limit; at twice the nominal well the
/// photodiode's own capacitance, not the drain's barrier, holds the charge.
const MAX_WELL_RATIO: f64 = 2.0;

/// Drop of the substrate bias below nominal, in volts, that the electronic shutter tolerates.
///
/// PROVISIONAL: the shutter pulse rides on the bias with margin to spare; only beyond
/// a volt below nominal does it stop clearing the photodiodes and the smear grow.
const SHUTTER_MARGIN_V: f64 = 1.0;

/// Layout of the colour filter array: the four phases of the Bayer pattern.
///
/// Each names the colours of the 2 by 2 quad at `(0, 0)` in raster order. The sensor's
/// layout is the camera's `[sensor] cfa`; the image processor's idea of it, which a
/// preset's `[isp] cfa_phase` can shift, is another of the four
/// ([`shifted`](Self::shifted)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Cfa {
    /// Bayer pattern with red at `(0, 0)` and blue at `(1, 1)`.
    #[default]
    #[cfg_attr(feature = "serde", serde(rename = "RGGB"))]
    Rggb,
    /// Bayer pattern with red at `(1, 0)` and blue at `(0, 1)`.
    #[cfg_attr(feature = "serde", serde(rename = "GRBG"))]
    Grbg,
    /// Bayer pattern with blue at `(1, 0)` and red at `(0, 1)`.
    #[cfg_attr(feature = "serde", serde(rename = "GBRG"))]
    Gbrg,
    /// Bayer pattern with blue at `(0, 0)` and red at `(1, 1)`.
    #[cfg_attr(feature = "serde", serde(rename = "BGGR"))]
    Bggr,
}

impl Cfa {
    /// Returns the filter colour of the photosite at column `x`, row `y`.
    #[must_use]
    pub fn channel(self, x: u32, y: u32) -> Channel {
        let [dx, dy] = self.phase();
        match ((x & 1) ^ dx, (y & 1) ^ dy) {
            (0, 0) => Channel::Red,
            (1, 1) => Channel::Blue,
            _ => Channel::Green,
        }
    }

    /// Returns the layout read `dx` columns and `dy` rows further along the pattern.
    ///
    /// Its colour at `(x, y)` is this layout's at `(x + dx, y + dy)`. An odd shift along
    /// one axis turns the greens into reds or blues and back; along both, it swaps red
    /// and blue; an even shift is the same layout.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcb_core::sensor::Cfa;
    ///
    /// assert_eq!(Cfa::Rggb.shifted(1, 1), Cfa::Bggr);
    /// assert_eq!(Cfa::Rggb.shifted(1, 0).channel(0, 0), Cfa::Rggb.channel(1, 0));
    /// assert_eq!(Cfa::Grbg.shifted(1, 0), Cfa::Rggb);
    /// ```
    #[must_use]
    pub fn shifted(self, dx: u32, dy: u32) -> Self {
        let [px, py] = self.phase();
        Self::from_phase([(px ^ dx) & 1, (py ^ dy) & 1])
    }

    /// Returns the column and row of the RGGB pattern at which this layout starts.
    fn phase(self) -> [u32; 2] {
        match self {
            Self::Rggb => [0, 0],
            Self::Grbg => [1, 0],
            Self::Gbrg => [0, 1],
            Self::Bggr => [1, 1],
        }
    }

    /// Returns the layout that starts at column `phase[0]`, row `phase[1]` of RGGB, each 0 or 1.
    fn from_phase(phase: [u32; 2]) -> Self {
        match phase {
            [0, 0] => Self::Rggb,
            [1, 0] => Self::Grbg,
            [0, 1] => Self::Gbrg,
            _ => Self::Bggr,
        }
    }
}

impl Display for Cfa {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Rggb => "RGGB",
            Self::Grbg => "GRBG",
            Self::Gbrg => "GBRG",
            Self::Bggr => "BGGR",
        })
    }
}

/// Electrons collected by every photosite, in colour filter array layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Charge {
    plane: Plane<f32>,
}

impl Charge {
    /// Creates an empty charge plane of `width` by `height` photosites.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            plane: Plane::new(width, height),
        }
    }

    /// Returns the charge in electrons per photosite.
    #[must_use]
    pub fn plane(&self) -> &Plane<f32> {
        &self.plane
    }

    /// Returns the charge plane mutably.
    pub fn plane_mut(&mut self) -> &mut Plane<f32> {
        &mut self.plane
    }
}

/// How the exposure is set for each frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ae {
    /// The light is integrated as configured.
    Fixed,
    /// The light is scaled so the frame's mean luminance, at the set exposure, lands on `target`.
    ///
    /// The frame's luminance is the scene's, which the scale multiplies, plus a light
    /// leak's, which it does not: the scale is `(target - leak) / scene` within two
    /// stops either way (see the [module documentation](self)).
    Scene {
        /// Mean linear luminance of the developed frame, reference white 1.0.
        target: f32,
        /// Luminance weights of the prepared scene's channels, in sensor primaries.
        weights: [f32; 3],
    },
}

/// Physical parameters of the photosite array for one readout mode.
#[derive(Debug, Clone, PartialEq)]
pub struct Params {
    /// Full-well capacity at the nominal substrate bias in electrons.
    ///
    /// Reference white's charge is set on it ([`white_e`](Self::white_e)); the charge
    /// clips at the well of the actual bias, [`well_e`](Self::well_e).
    pub full_well_e: f32,
    /// Fraction of the full well that reference white fills at the nominal exposure.
    pub white_fraction: f32,
    /// Exposure time at which reference white fills `white_fraction` of the well, in seconds.
    pub nominal_exposure_s: f32,
    /// Mean dark current at the sensor's temperature in electrons per second.
    ///
    /// The camera's `dark_e_per_s` times the Arrhenius factor `k`.
    pub dark_e_per_s: f32,
    /// Photo-response non-uniformity, relative gain spread (one standard deviation).
    pub prnu: f32,
    /// Dark-signal non-uniformity in electrons (one standard deviation).
    ///
    /// The readout chain's fixed offset pattern; neither temperature nor exposure moves it.
    pub dsnu_e: f32,
    /// Relative spread of the dark current over the photosites, one standard deviation.
    ///
    /// Each photosite collects `max(0, 1 + dark_nonuniformity * N(0, 1))` of the mean
    /// dark charge, so the pattern grows with it; the hot photosites are its tail.
    pub dark_nonuniformity: f32,
    /// Overexposure, in multiples of the full well, the overflow drain absorbs before spill.
    ///
    /// The camera's, at the nominal substrate bias; the bias scales it by `drain_ratio`.
    pub antibloom_ratio: f32,
    /// Interline smear relative to the signal in decibels, by the V/10 method.
    pub smear_db: f32,
    /// Hot photosites per megapixel.
    pub hot_pixels_per_mpix: f32,
    /// Extra dark current at the output amplifier's corner, in electrons per second.
    ///
    /// At the sensor's temperature: the camera's `amp_glow_e_per_s` times `k - 1`, so 0
    /// at or below the reference temperature.
    pub amp_glow_e_per_s: f32,
    /// Distance over which the amplifier's glow falls by `1/e`, as a fraction of the width.
    pub amp_glow_radius_frac: f32,
    /// Which sensor row the readout reads first; the amplifier sits at its first column.
    pub direction: Direction,
    /// Full well at the substrate bias relative to the nominal bias's.
    ///
    /// The well holds `full_well_e * well_ratio` electrons: less above the nominal
    /// bias, more below it; 1 at the nominal bias.
    pub well_ratio: f32,
    /// Overflow drain's capacity at the substrate bias relative to the nominal bias's.
    ///
    /// The drain absorbs `antibloom_ratio * drain_ratio` nominal full wells beyond the
    /// well: 1 at the nominal bias and above, falling to 0 at `drain_loss_v` below it.
    pub drain_ratio: f32,
    /// Interline smear relative to the camera's, raised by a weak electronic shutter.
    ///
    /// `1 + (V_nom - 1 - V)` for a substrate bias `V` more than a volt below the nominal
    /// `V_nom`, else 1; it scales [`smear_per_electron`](Self::smear_per_electron).
    pub smear_ratio: f32,
    /// Temperature of the sensor in degrees Celsius.
    ///
    /// The dark current and glow above are already at it; it sets
    /// [`read_noise_scale`](Self::read_noise_scale).
    pub temperature_c: f64,
    /// Temperature at which the camera's dark current and read noise hold, in degrees Celsius.
    pub reference_temp_c: f64,
    /// Relative rise of the read noise per degree above `reference_temp_c`.
    pub read_noise_per_c: f64,
    /// Colour filter array layout.
    pub cfa: Cfa,
    /// Integration time in seconds; the collected charge scales with it.
    pub exposure_s: f32,
    /// Time the vertical transfer takes to read the frame's rows, in seconds.
    ///
    /// The rows read on the sensor-side clock, capped at the processor's frame period:
    /// the timing generator reads until VD, which a slow `[bend.clock]` oscillator reaches
    /// before its last line.
    pub readout_s: f32,
    /// Whether the readout leaves the array exposed during transfer (electronic shutter).
    pub smear: bool,
    /// Exposure control.
    pub ae: Ae,
    /// Light leaking onto the sensor through the body; `None` where none enters.
    ///
    /// Resolved from the preset's `[bend.leak]`; absent without the section or where
    /// its light puts no charge on any channel, `radiance = 0` among them.
    pub leak: Option<Leak>,
    /// The unit's column and cluster defects; `None` where the sensor has none.
    ///
    /// Resolved from the preset's `[bend.sensor]` defect densities at the virtual
    /// sensor's size, with their charges at its temperature and the frame's exposure.
    pub defects: Option<Defects>,
    /// Exposure scale of the image processor's auto-exposure servo; it replaces `ae` when set.
    ///
    /// `None` when resolved. The simulator sets it before each frame from
    /// [`isp::State::servo_exposure`](crate::isp::State::servo_exposure), the servo's
    /// value after metering the previous frame.
    pub exposure_scale: Option<f32>,
    /// Seed of the sensor's temporal noise.
    pub seed: u64,
    /// Seed of this unit's fixed pattern: PRNU, the dark current's spread, DSNU and hot photosites.
    pub unit_seed: u64,
}

impl Params {
    /// Resolves the sensor parameters from the camera, preset and derived timing.
    ///
    /// The exposure time is the preset's `[sensor] exposure_s` if set, otherwise the
    /// `exposure_s` of the readout mode's camera section; the movie readout's
    /// electronic shutter integrates at most one frame period, `1 / fps`. Each mode's
    /// camera section says whether interline smear is present. Scene metering weighs
    /// the scene's channels as the image processor will see them after the daylight
    /// white balance and colour matrix.
    ///
    /// The preset's `[bend.sensor]` sets the temperature and substrate bias, which
    /// resolve into the dark current, the amplifier's glow, the well and drain and the
    /// smear as the [module documentation](self) describes; without it they are the
    /// camera's. The preset's `[bend.leak]` resolves into the [`Leak`]'s charge at its
    /// edge for this exposure and its falloff at the virtual sensor's size.
    ///
    /// # Errors
    ///
    /// Returns a configuration error if the preset's exposure time is not positive and
    /// finite, its `[bend.sensor]` or `[bend.leak]` values lie out of range, or the
    /// camera's colour matrix is not invertible.
    pub fn resolve(camera: &Camera, preset: &Preset, timing: &Timing) -> Result<Self, Error> {
        let sensor = &camera.sensor;
        let set_s = preset.sensor.and_then(|o| o.exposure_s);
        if let Some(exposure_s) = set_s {
            positive("sensor.exposure_s", exposure_s)?;
        }
        let bend = preset.bend.sensor.unwrap_or_default();
        bend.validate()?;
        let temperature_c = bend.temperature_c.unwrap_or(sensor.reference_temp_c);
        let dark_ratio = dark_ratio(sensor, temperature_c);
        let substrate_v = bend.substrate_v.unwrap_or(sensor.substrate_v);
        let well_ratio = (1.0 - sensor.full_well_frac_per_v * (substrate_v - sensor.substrate_v))
            .clamp(MIN_WELL_RATIO, MAX_WELL_RATIO);
        let drain_ratio =
            (1.0 - (sensor.substrate_v - substrate_v) / sensor.drain_loss_v).clamp(0.0, 1.0);
        // Volts by which the bias lies further below nominal than the shutter tolerates.
        let shutter_drop_v = (sensor.substrate_v - SHUTTER_MARGIN_V - substrate_v).max(0.0);
        let smear_ratio = 1.0 + shutter_drop_v;
        let (exposure_s, smear) = match timing.mode {
            Mode::Still => (set_s.unwrap_or(camera.still.exposure_s), camera.still.smear),
            Mode::Movie => (
                set_s
                    .unwrap_or(camera.movie.exposure_s)
                    .min(1.0 / camera.movie.fps),
                camera.movie.smear,
            ),
        };
        let isp = &camera.isp;
        let mode = preset
            .isp
            .as_ref()
            .and_then(|o| o.ae_mode)
            .unwrap_or(isp.ae_mode);
        let ae = match mode {
            crate::isp::AeMode::Fixed => Ae::Fixed,
            // The servo's first frame is metered on the scene.
            crate::isp::AeMode::Scene | crate::isp::AeMode::Servo => {
                let cam_to_srgb = colour::cam_to_srgb(&isp.xyz_to_cam)?;
                let wb = [isp.wb_r_gain, 1.0, isp.wb_b_gain];
                let weights = std::array::from_fn(|c| {
                    let through_matrix: f64 =
                        (0..3).map(|k| LUMINANCE[k] * cam_to_srgb[k][c]).sum();
                    (through_matrix * wb[c]) as f32
                });
                // The meter reads the sites as the processor believes their colours.
                let phase = preset.isp.as_ref().map_or([0, 0], IspOverride::phase);
                let weights = if phase == [0, 0] {
                    weights
                } else {
                    believed_weights(sensor.cfa, phase, weights)
                };
                let target = preset
                    .isp
                    .as_ref()
                    .and_then(|o| o.ae_target)
                    .unwrap_or(isp.ae_target) as f32;
                Ae::Scene { target, weights }
            }
        };
        // Reference white's charge at the set exposure, which the leak's radiance multiplies.
        let white_e =
            sensor.white_fraction * sensor.full_well_e * exposure_s / sensor.nominal_exposure_s;
        let leak = match &preset.bend.leak {
            Some(bend) => Leak::resolve(bend, camera, timing, white_e)?,
            None => None,
        };
        let exposure_ratio = exposure_s / sensor.nominal_exposure_s;
        let defects = Defects::resolve(&bend, camera, timing, dark_ratio, exposure_ratio);
        Ok(Self {
            full_well_e: sensor.full_well_e as f32,
            white_fraction: sensor.white_fraction as f32,
            nominal_exposure_s: sensor.nominal_exposure_s as f32,
            dark_e_per_s: (sensor.dark_e_per_s * dark_ratio) as f32,
            prnu: sensor.prnu as f32,
            dsnu_e: sensor.dsnu_e as f32,
            dark_nonuniformity: sensor.dark_nonuniformity as f32,
            antibloom_ratio: sensor.antibloom_ratio as f32,
            smear_db: sensor.smear_db as f32,
            hot_pixels_per_mpix: sensor.hot_pixels_per_mpix as f32,
            amp_glow_e_per_s: (sensor.amp_glow_e_per_s * (dark_ratio - 1.0).max(0.0)) as f32,
            amp_glow_radius_frac: sensor.amp_glow_radius_frac as f32,
            direction: camera.clocking(timing.mode).direction,
            well_ratio: well_ratio as f32,
            drain_ratio: drain_ratio as f32,
            smear_ratio: smear_ratio as f32,
            temperature_c,
            reference_temp_c: sensor.reference_temp_c,
            read_noise_per_c: sensor.read_noise_per_c,
            cfa: sensor.cfa,
            exposure_s: exposure_s as f32,
            readout_s: (f64::from(timing.rows_read) * timing.line_period_s)
                .min(timing.frame_period_s) as f32,
            smear,
            ae,
            leak,
            defects,
            exposure_scale: None,
            seed: noise::stage_seed(preset.seed, SALT),
            unit_seed: sensor.unit_seed,
        })
    }

    /// Returns the electrons reference white collects at the set exposure, before auto-exposure.
    ///
    /// `white_fraction * full_well_e` at the nominal exposure, scaled by
    /// `exposure_s / nominal_exposure_s`.
    #[must_use]
    pub fn white_e(&self) -> f32 {
        self.white_fraction * self.full_well_e * self.relative_exposure()
    }

    /// Returns the exposure time relative to the nominal exposure.
    fn relative_exposure(&self) -> f32 {
        self.exposure_s / self.nominal_exposure_s
    }

    /// Returns the full well at the substrate bias, in electrons; the charge clips here.
    ///
    /// `full_well_e * well_ratio`.
    #[must_use]
    pub fn well_e(&self) -> f32 {
        self.full_well_e * self.well_ratio
    }

    /// Returns the smear charge per electron of mean column photo-charge.
    ///
    /// Zero without the electronic shutter; `smear_ratio` scales it.
    #[must_use]
    pub fn smear_per_electron(&self) -> f32 {
        if !self.smear {
            return 0.0;
        }
        self.leak_smear_per_electron()
    }

    /// Returns the smear charge per electron of a light leak's mean column charge.
    ///
    /// The smear formula of the [module documentation](self) with `smear_ratio`, in
    /// either mode: the mechanical shutter of a still blocks the scene during the
    /// transfer but not the leak, which enters behind it. PROVISIONAL: the leak's light
    /// reaches the vertical register as the scene's does. Equal to
    /// [`smear_per_electron`](Self::smear_per_electron) with the electronic shutter.
    #[must_use]
    pub fn leak_smear_per_electron(&self) -> f32 {
        if self.exposure_s <= 0.0 {
            return 0.0;
        }
        math::powf(10f32, self.smear_db / 20.0) / V10_WINDOW_FRACTION * self.readout_s
            / self.exposure_s
            * self.smear_ratio
    }

    /// Returns the factor on the analog front end's read noise at the sensor's temperature.
    ///
    /// `1 + read_noise_per_c * (temperature_c - reference_temp_c)`, at least 0: exactly 1
    /// at the reference temperature. The output amplifier's read noise is added by the
    /// AFE ([`afe::Params::read_noise_e`](crate::afe::Params::read_noise_e)), which
    /// resolves the camera's `read_noise_e`; the simulator multiplies it by this factor
    /// to bring it to the sensor's temperature.
    #[must_use]
    pub fn read_noise_scale(&self) -> f64 {
        self.read_noise_per_c
            .mul_add(self.temperature_c - self.reference_temp_c, 1.0)
            .max(0.0)
    }
}

/// Returns the meter's weights of the true channels when the processor's mosaic is shifted.
///
/// The processor weighs the mean of the sites it takes for channel `b` by
/// `weights[b]`; with its mosaic shifted by `phase` against the sensor's `cfa`, those
/// sites hold other colours. Over a smooth scene the mean of a site class is the mean
/// of the true channels its sites hold, so channel `a` weighs `Σ_b weights[b] *
/// share(b, a)`, `share(b, a)` the fraction of the sites taken for `b` that are `a`.
fn believed_weights(cfa: Cfa, phase: [u32; 2], weights: [f32; 3]) -> [f32; 3] {
    let believed = cfa.shifted(phase[0], phase[1]);
    let mut counts = [[0u32; 3]; 3];
    for y in 0..CFA_PERIOD {
        for x in 0..CFA_PERIOD {
            counts[believed.channel(x, y).index()][cfa.channel(x, y).index()] += 1;
        }
    }
    std::array::from_fn(|a| {
        (0..3)
            .map(|b| {
                let sites: u32 = counts[b].iter().sum();
                weights[b] * counts[b][a] as f32 / sites.max(1) as f32
            })
            .sum()
    })
}

/// Returns the dark current at `temperature_c` relative to the reference temperature's.
///
/// The Arrhenius rule as a doubling every `dark_doubling_c` degrees,
/// `2^((temperature_c - reference_temp_c) / dark_doubling_c)`, exactly 1 at the
/// reference temperature.
fn dark_ratio(sensor: &crate::camera::Sensor, temperature_c: f64) -> f64 {
    math::exp2((temperature_c - sensor.reference_temp_c) / sensor.dark_doubling_c)
}

/// Returns the dark current of the preset's sensor temperature relative to the camera's.
///
/// The factor `k` of the [module documentation](self), for the stages that integrate
/// dark current outside this one: the masked optical-black photosites of the readout.
/// The preset's `[bend.sensor] temperature_c`, else the camera's reference.
pub(crate) fn dark_factor(camera: &Camera, preset: &Preset) -> f64 {
    let sensor = &camera.sensor;
    let temperature_c = preset
        .bend
        .sensor
        .and_then(|bend| bend.temperature_c)
        .unwrap_or(sensor.reference_temp_c);
    dark_ratio(sensor, temperature_c)
}

/// Light leaking onto the sensor from one edge, resolved for the frame's exposure.
///
/// Built by [`Params::resolve`] from the preset's `[bend.leak]`. A photosite at the
/// distance `d` from `edge`, in photosite pitches to its centre, collects
/// `edge_e[filter] * e^(-d / spread_px)` electrons; the
/// [module documentation](self) gives the model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leak {
    /// The edge the light enters from, in the sensor's landscape orientation.
    pub edge: Edge,
    /// Distance over which the leak's charge falls by `1/e`, in photosite pitches.
    ///
    /// The section's `spread_frac` of the virtual sensor's width for a left or right
    /// leak, of its height for a top or bottom one.
    pub spread_px: f32,
    /// Charge the leak puts on each channel's photosites at the edge, in electrons.
    ///
    /// In `R, G, B` order, over the frame's exposure time and unscaled by
    /// auto-exposure: the light in sensor primaries plus its near infrared through
    /// `[sensor] nir_response`, times reference white's charge at the set exposure.
    pub edge_e: [f32; 3],
}

impl Leak {
    /// Resolves `bend` for a camera and exposure; `None` where its light puts no charge.
    ///
    /// `white_e` is reference white's charge at the set exposure, in electrons.
    fn resolve(
        bend: &LeakBend,
        camera: &Camera,
        timing: &Timing,
        white_e: f64,
    ) -> Result<Option<Self>, Error> {
        bend.validate()?;
        if bend.radiance <= 0.0 {
            return Ok(None);
        }
        let isp = &camera.isp;
        let srgb_to_cam = colour::srgb_to_cam(&isp.xyz_to_cam)?;
        let wb = [isp.wb_r_gain, 1.0, isp.wb_b_gain];
        let rgb = bend.colour.map(|c| bend.radiance * c);
        let nir = bend.radiance * bend.nir;
        let edge_e: [f32; 3] = std::array::from_fn(|c| {
            // Sensor primaries as the scene's: the matrix, then the inverse daylight gains.
            let visible = (0..3).map(|k| srgb_to_cam[c][k] * rgb[k]).sum::<f64>() / wb[c];
            let charge = nir.mul_add(camera.sensor.nir_response[c], visible.max(0.0));
            (charge * white_e) as f32
        });
        if edge_e.iter().all(|&e| e <= 0.0) {
            return Ok(None);
        }
        let extent = match bend.edge {
            Edge::Left | Edge::Right => timing.sensor_width,
            Edge::Top | Edge::Bottom => timing.sensor_height,
        };
        Ok(Some(Self {
            edge: bend.edge,
            spread_px: (bend.spread_frac * f64::from(extent)) as f32,
            edge_e,
        }))
    }

    /// Returns whether the leak's charge falls along the rows, from the left or right edge.
    fn along_rows(self) -> bool {
        matches!(self.edge, Edge::Left | Edge::Right)
    }
}

/// A light leak's charge over the photosites of one frame.
#[derive(Debug, Clone, Copy)]
struct LeakMap<'a> {
    /// Charge per channel at the edge, in electrons.
    edge_e: [f32; 3],
    /// Falloff `e^(-d / spread)` of each column (left, right) or row (top, bottom).
    falloff: &'a [f32],
    /// Whether `falloff` runs over the columns, for a leak from the left or right.
    along_rows: bool,
    /// Width of the photosite array.
    width: u32,
    /// Height of the photosite array.
    height: u32,
}

impl<'a> LeakMap<'a> {
    /// Computes the falloff of `leak` over a `width` by `height` array into `falloff`.
    fn new(leak: Leak, width: u32, height: u32, falloff: &'a mut Vec<f32>) -> Self {
        let along_rows = leak.along_rows();
        let extent = if along_rows { width } else { height };
        let from_end = matches!(leak.edge, Edge::Right | Edge::Bottom);
        let per_px = 1.0 / leak.spread_px;
        falloff.clear();
        falloff.extend((0..extent).map(|i| {
            let i = if from_end { extent - 1 - i } else { i };
            // The distance of the photosite's centre from the edge.
            math::exp(-(i as f32 + 0.5) * per_px)
        }));
        Self {
            edge_e: leak.edge_e,
            falloff,
            along_rows,
            width,
            height,
        }
    }

    /// Returns the leak's charge at column `x` of row `y` behind the filter `channel`.
    fn at(&self, x: u32, y: u32, channel: usize) -> f32 {
        let i = if self.along_rows { x } else { y };
        self.edge_e[channel] * self.falloff[i as usize]
    }

    /// Returns the leak's mean charge over the array in each channel, in electrons.
    ///
    /// The mean over every photosite of the charge a filter of that channel would
    /// collect there, as the scene's planes give every channel at every photosite.
    fn mean_e(&self) -> [f64; 3] {
        let mean =
            self.falloff.iter().copied().map(f64::from).sum::<f64>() / self.falloff.len() as f64;
        self.edge_e.map(|e| f64::from(e) * mean)
    }

    /// Writes the leak's charge summed down each column into `columns`, in electrons.
    fn column_sums(&self, cfa: Cfa, columns: &mut Vec<f64>) {
        // Down a column the filters, and so the sum, depend on its phase in the pattern.
        let down = |x: u32| -> f64 {
            (0..self.height)
                .map(|y| {
                    let falloff = if self.along_rows {
                        1.0
                    } else {
                        self.falloff[y as usize]
                    };
                    f64::from(self.edge_e[cfa.channel(x, y).index()] * falloff)
                })
                .sum()
        };
        let phases: [f64; CFA_PERIOD as usize] = std::array::from_fn(|x| down(x as u32));
        columns.clear();
        columns.extend((0..self.width).map(|x| {
            let phase = phases[(x % CFA_PERIOD) as usize];
            if self.along_rows {
                f64::from(self.falloff[x as usize]) * phase
            } else {
                phase
            }
        }));
    }
}

/// Persistent state of the photosite array: the last exposure and working buffers.
///
/// An interline CCD empties every photosite at each transfer, so no charge carries
/// over between frames.
#[derive(Debug, Clone)]
pub struct State {
    exposure_scale: f32,
    rows: Vec<f64>,
    columns: Vec<f64>,
    carry: Vec<f32>,
    /// The light leak's falloff along its axis, rebuilt every frame with a leak.
    leak_falloff: Vec<f32>,
    /// The light leak's charge summed down each column, rebuilt every frame it smears.
    leak_columns: Vec<f64>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            exposure_scale: 1.0,
            rows: Vec::new(),
            columns: Vec::new(),
            carry: Vec::new(),
            leak_falloff: Vec::new(),
            leak_columns: Vec::new(),
        }
    }
}

impl State {
    /// Returns the exposure scale applied to the last frame; 1 is the set exposure.
    #[must_use]
    pub fn exposure_scale(&self) -> f32 {
        self.exposure_scale
    }
}

/// Integrates `scene` into photosite charge for frame `index`.
///
/// A light leak ([`Params::leak`]) adds its charge to the scene's and smears in
/// either mode.
///
/// # Panics
///
/// Panics if `out` does not have the size of `scene`.
pub fn expose(params: &Params, state: &mut State, scene: &Scene, index: u64, out: &mut Charge) {
    let (width, height) = (scene.width(), scene.height());
    assert!(
        out.plane.width() == width && out.plane.height() == height,
        "charge plane is {} x {} but the scene is {width} x {height}",
        out.plane.width(),
        out.plane.height()
    );
    if width == 0 || height == 0 {
        return;
    }
    let State {
        exposure_scale: applied,
        rows,
        columns,
        carry,
        leak_falloff,
        leak_columns,
    } = state;
    let leak = params
        .leak
        .map(|leak| LeakMap::new(leak, width, height, leak_falloff));
    let scale = params
        .exposure_scale
        .unwrap_or_else(|| exposure_scale(params, scene, leak.as_ref(), rows));
    *applied = scale;
    let electrons_per_unit = params.white_e() * scale;
    let full_well = params.well_e();
    // The well at the bias plus the drain's capacity, in nominal full wells.
    let spill_level = params
        .antibloom_ratio
        .mul_add(params.drain_ratio, params.well_ratio)
        * params.full_well_e;
    let mut any_spill = integrate(
        params,
        scene,
        leak.as_ref(),
        index,
        electrons_per_unit,
        spill_level,
        out,
    );
    let frame_seed = params.seed ^ index;
    if let Some(defects) = &params.defects {
        any_spill |= defects.apply_sites(&mut out.plane, frame_seed, spill_level);
    }
    if any_spill {
        bloom(spill_level, full_well, &mut out.plane, carry);
    } else {
        out.plane
            .data_mut()
            .par_chunks_mut(width as usize)
            .for_each(|row| row.iter_mut().for_each(|e| *e = e.min(full_well)));
    }
    // The scene smears through the electronic shutter only, the leak behind any shutter.
    let smear = params.smear_per_electron();
    let scene_light = (smear > 0.0).then(|| {
        column_light(params.cfa, scene, columns);
        columns.as_slice()
    });
    let leak_smear = leak
        .map(|_| params.leak_smear_per_electron())
        .filter(|&smear| smear > 0.0);
    let leak_light = leak.zip(leak_smear).map(|(leak, _)| {
        leak.column_sums(params.cfa, leak_columns);
        leak_columns.as_slice()
    });
    if scene_light.is_some() || leak_light.is_some() {
        let scale = smear * electrons_per_unit / height as f32;
        let leak_scale = leak_smear.unwrap_or(0.0) / height as f32;
        out.plane
            .data_mut()
            .par_chunks_mut(width as usize)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, e) in row.iter_mut().enumerate() {
                    let mut added = scene_light.map_or(0.0, |light| scale * light[x] as f32);
                    if let Some(light) = leak_light {
                        added = leak_scale.mul_add(light[x] as f32, added);
                    }
                    let noise = noise::gauss(x as u32, y as u32, SALT_SMEAR, frame_seed);
                    *e += (added + added.sqrt() * noise).max(0.0);
                }
            });
    }
    // The packets leave through the vertical registers, smear and all.
    if let Some(defects) = &params.defects {
        defects.apply_registers(&mut out.plane, frame_seed);
    }
}

/// Returns the exposure scale for `scene`, metering it when auto-exposure is on.
///
/// The meter sees the scene's light integrated for the set exposure time, so the
/// scale it returns compensates a longer or shorter exposure within its two stops. It
/// sees a light leak too, which the scale does not reach: the scene's share of the
/// target is what the leak leaves of it.
fn exposure_scale(
    params: &Params,
    scene: &Scene,
    leak: Option<&LeakMap<'_>>,
    rows: &mut Vec<f64>,
) -> f32 {
    let Ae::Scene { target, weights } = params.ae else {
        return 1.0;
    };
    let height = scene.height() as usize;
    rows.clear();
    rows.resize(height, 0.0);
    let planes = scene.planes();
    rows.par_iter_mut().enumerate().for_each(|(y, sum)| {
        let y = y as u32;
        let channels = planes.map(|plane| plane.row(y));
        *sum = (0..channels[0].len())
            .map(|x| {
                (0..3)
                    .map(|c| f64::from(weights[c]) * f64::from(channels[c][x].max(0.0)))
                    .sum::<f64>()
            })
            .sum();
    });
    let count = height as f64 * f64::from(scene.width());
    let mean = rows.iter().sum::<f64>() / count * f64::from(params.relative_exposure());
    // The leak's luminance in the scene's units, reference white's charge at the
    // nominal exposure.
    let leak = leak.map_or(0.0, |leak| {
        let mean_e = leak.mean_e();
        let luminance: f64 = (0..3).map(|c| f64::from(weights[c]) * mean_e[c]).sum();
        luminance / (f64::from(params.white_fraction) * f64::from(params.full_well_e))
    });
    let left = f64::from(target) - leak;
    if leak > 0.0 && left <= 0.0 {
        AE_MIN_SCALE
    } else if mean > 0.0 {
        ((left / mean) as f32).clamp(AE_MIN_SCALE, AE_MAX_SCALE)
    } else {
        AE_MAX_SCALE
    }
}

/// Writes every photosite's charge before the well limit; returns whether any spills.
///
/// The leak's charge joins the scene's photo-charge before the PRNU.
fn integrate(
    params: &Params,
    scene: &Scene,
    leak: Option<&LeakMap<'_>>,
    index: u64,
    electrons_per_unit: f32,
    spill_level: f32,
    out: &mut Charge,
) -> bool {
    let unit = noise::stage_seed(params.unit_seed, SALT_UNIT);
    let frame_seed = params.seed ^ index;
    let dark_mean = params.dark_e_per_s * params.exposure_s;
    let spread_dark = dark_mean > 0.0 && params.dark_nonuniformity > 0.0;
    let hot_fraction = params.hot_pixels_per_mpix * 1e-6;
    let (width, height) = (scene.width(), scene.height());
    let glow = Glow::new(params, width, height);
    let cfa = params.cfa;
    out.plane
        .data_mut()
        .par_chunks_mut(width as usize)
        .enumerate()
        .map(|(y, row)| {
            let y = y as u32;
            let source = Channel::ALL.map(|channel| scene.plane(channel).row(y));
            let glow_row = glow.map(|glow| (glow, glow.dy2(y)));
            let mut spills = false;
            for (x, charge) in (0..width).zip(row.iter_mut()) {
                let channel = cfa.channel(x, y).index();
                let radiance = source[channel][x as usize].max(0.0);
                let mut e = radiance * electrons_per_unit;
                if let Some(leak) = leak {
                    e += leak.at(x, y, channel);
                }
                if params.prnu > 0.0 {
                    e *= params
                        .prnu
                        .mul_add(noise::gauss(x, y, SALT_PRNU, unit), 1.0);
                }
                let mut dark = dark_mean;
                if hot_fraction > 0.0 && noise::unit(x, y, SALT_HOT, unit) < hot_fraction {
                    let decades = HOT_DECADES * noise::unit(x, y, SALT_HOT_RATE, unit);
                    dark *= HOT_MIN_RATIO * math::powf(10f32, decades);
                } else if spread_dark {
                    dark *= params
                        .dark_nonuniformity
                        .mul_add(noise::gauss(x, y, SALT_DARK_SPREAD, unit), 1.0)
                        .max(0.0);
                }
                if let Some((glow, dy2)) = glow_row {
                    dark += glow.at(x, dy2);
                }
                if params.dsnu_e > 0.0 {
                    dark += params.dsnu_e * noise::gauss(x, y, SALT_DSNU, unit);
                }
                e = (e + dark).max(0.0);
                e = e
                    .sqrt()
                    .mul_add(noise::gauss(x, y, SALT_SHOT, frame_seed), e)
                    .max(0.0);
                spills |= e > spill_level;
                *charge = e;
            }
            spills
        })
        .reduce(|| false, |a, b| a | b)
}

/// The output amplifier's glow over one exposure, falling off from its corner.
#[derive(Debug, Clone, Copy)]
struct Glow {
    /// Glow charge at the corner photosite over the exposure, in electrons.
    corner_e: f32,
    /// Row of the corner photosite: the first row the readout reads.
    row: u32,
    /// Inverse of the falloff distance, per photosite pitch.
    per_px: f32,
}

impl Glow {
    /// Returns the glow of this exposure, or `None` where there is none to add.
    fn new(params: &Params, width: u32, height: u32) -> Option<Self> {
        let corner_e = params.amp_glow_e_per_s * params.exposure_s;
        (corner_e > 0.0).then(|| Self {
            corner_e,
            row: match params.direction {
                Direction::TopDown => 0,
                Direction::BottomUp => height - 1,
            },
            per_px: 1.0 / (params.amp_glow_radius_frac * width as f32),
        })
    }

    /// Returns the squared distance of row `y` from the corner's row, in photosite pitches.
    fn dy2(self, y: u32) -> f32 {
        let dy = y.abs_diff(self.row) as f32;
        dy * dy
    }

    /// Returns the glow charge at column `x` of a row `dy2` squared pitches from the corner.
    fn at(self, x: u32, dy2: f32) -> f32 {
        let dx = x as f32;
        let d = dx.mul_add(dx, dy2).sqrt();
        self.corner_e * math::exp(-d * self.per_px)
    }
}

/// Drains or spills the charge above `spill_level` along each column, then clips at the full well.
///
/// A photosite above the spill level sends half its excess down and half up. In the
/// downward pass each spilled packet travels down its column and is absorbed by the
/// free capacity, well plus drain, of the photosites it meets; the upward pass does
/// the same towards the top, after which every photosite is clipped at `full_well`.
/// Charge that reaches the end of a column is lost. Linear in the photosite count.
fn bloom(spill_level: f32, full_well: f32, plane: &mut Plane<f32>, carry: &mut Vec<f32>) {
    carry.clear();
    carry.resize(plane.width() as usize, 0.0);
    for row in plane.rows_mut() {
        for (e, c) in row.iter_mut().zip(carry.iter_mut()) {
            if *e > spill_level {
                let half = 0.5 * (*e - spill_level);
                *e = spill_level + half;
                *c += half;
            } else if *c > 0.0 {
                let taken = c.min(spill_level - *e);
                *e += taken;
                *c -= taken;
            }
        }
    }
    carry.fill(0.0);
    for row in plane.rows_mut().rev() {
        for (e, c) in row.iter_mut().zip(carry.iter_mut()) {
            if *e > spill_level {
                *c += *e - spill_level;
                *e = spill_level;
            } else if *c > 0.0 {
                let taken = c.min(spill_level - *e);
                *e += taken;
                *c -= taken;
            }
            *e = e.min(full_well);
        }
    }
}

/// Sums the light on each column, in scene units through each photosite's filter.
fn column_light(cfa: Cfa, scene: &Scene, columns: &mut Vec<f64>) {
    /// Columns summed by one task; each task walks all rows of its columns.
    const CHUNK: usize = 64;
    let (width, height) = (scene.width(), scene.height());
    columns.clear();
    columns.resize(width as usize, 0.0);
    columns
        .par_chunks_mut(CHUNK)
        .enumerate()
        .for_each(|(chunk, sums)| {
            let first = chunk * CHUNK;
            for y in 0..height {
                let rows = Channel::ALL.map(|channel| scene.plane(channel).row(y));
                for (i, sum) in sums.iter_mut().enumerate() {
                    let x = first + i;
                    let channel = cfa.channel(x as u32, y).index();
                    *sum += f64::from(rows[channel][x].max(0.0));
                }
            }
        });
}
