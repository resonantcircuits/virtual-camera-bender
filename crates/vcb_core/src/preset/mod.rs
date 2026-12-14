//! Sections of a preset file: readout mode, exposure, bends and image-processor overrides.
//!
//! A [`Preset`](crate::Preset) references a camera by name, says in one line what it
//! does, picks a readout mode and resolution, optionally sets the exposure time,
//! declares the circuit bends patched into the camera, optionally overrides
//! image-processor settings, and optionally keeps the bender's hands on the knobs
//! during a video (`[drift]`). Only `camera` is required; every other section defaults
//! to the unmodified camera in still mode at the camera's native resolution:
//!
//! ```toml
//! camera = "a520"
//! description = "High-pass contours from the bus bend's coupling capacitor."
//! seed = 1
//! [readout]
//! mode = "still"              # or "movie"
//! resolution = "native"       # or "match-input"
//! orientation = "auto"        # or "landscape", "portrait"
//! # long_edge = 720           # with "match-input": the sensor at most 720 px long
//! # jpeg = "normal"           # the camera's normal tables instead of the mode's
//! [scene]
//! headroom = 2.5              # clipped white is 2.5 times reference white
//! shoulder_start = 0.8
//! [sensor]
//! exposure_s = 0.004          # replaces the camera's exposure of the readout mode
//! [bend.sensor]
//! temperature_c = 70.0        # a heat gun on the CCD
//! substrate_v = 13.5          # the substrate bias turned up
//! dead_columns_per_mpix = 1.0 # blocked vertical registers, and leaks, traps, clusters
//! [bend.bus]
//! source_pins = [9, 8, 7]
//! target = "pin:10"           # or "gnd"
//! function = "bypass"         # or "invert", "divide"
//! cap_uf = 1.0
//! pot_kohm = 10.0
//! pot_node = "f"              # or "s"
//! [bend.clocks]
//! cte = 0.9995
//! v_pulse_drop_hz = 2.0
//! h_glitch_hz = 1.0
//! [bend.afe]
//! inject = { wave = "square", freq_hz = 1200.0, amplitude_v = 0.15 }
//! [bend.optics]
//! ir_cut_pulled_frac = 1.0    # the IR-cut filter is off the sensor
//! decentre_frac = [0.3, 0.0]  # a lens element seated off its axis
//! [bend.rail]
//! load_ma = 150.0             # an added load on the 3.3 V rail
//! [bend.clock]
//! osc_mhz = 26.4              # the timing generator's replacement oscillator
//! [bend.memory]
//! temperature_c = 110.0       # a heat gun on the SDRAM
//! [[bend.memory.faults]]
//! pin = 3                     # SDRAM address pin a3
//! kind = "high"               # or "low", "bridge" (with `with = <pin>`)
//! [[bend.memory.data_faults]]
//! pin = 5                     # SDRAM data pin d5
//! kind = "high"
//! [bend.reset]
//! drop_hz = 2000.0            # missed reset-gate pulses per second of readout
//! [bend.serial]
//! bit_error = 0.001           # bits of the AFE's register writes flipped
//! [bend.leak]
//! edge = "left"               # or "right", "top", "bottom"
//! radiance = 0.5              # light let in behind the lens
//! [drift]
//! wander_frac = 0.1           # during a video the knobs wander a tenth of their span
//! speed_hz = 0.5
//! jog_hz = 0.05               # and a switch flips every 20 s or so
//! ```
//!
//! The structs hold the file's values as written; each stage resolves the sections it
//! consumes into its own `Params`.

mod clock;
mod drift;
mod leak;
mod memory;
pub(crate) mod model;
mod optics;
mod rail;
mod reset;
mod sensor_bend;
mod serial;

use std::fmt::{self, Display, Formatter};
use std::str::FromStr;

use crate::Error;
use crate::afe::{GainMod, Inject};
use crate::bus::{Function, PotNode, Target};
use crate::codec::Quality;
use crate::isp::{AeMode, WbMode};

#[doc(inline)]
pub use clock::ReclockBend;
#[doc(inline)]
pub use drift::Drift;
#[doc(inline)]
pub use leak::{Edge, LeakBend};
#[doc(inline)]
pub use memory::{AddressFault, DataFault, FaultKind, MemoryBend};
#[doc(inline)]
pub use optics::OpticsBend;
#[doc(inline)]
pub use rail::RailBend;
#[doc(inline)]
pub use reset::ResetBend;
#[doc(inline)]
pub use sensor_bend::SensorBend;
#[doc(inline)]
pub use serial::SerialBend;

/// Which readout the sensor performs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum Mode {
    /// Every row of the sensor, behind the mechanical shutter.
    #[default]
    Still,
    /// Line-skipped live-view readout with the electronic shutter, as in movie recording.
    Movie,
}

impl Display for Mode {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Still => "still",
            Self::Movie => "movie",
        })
    }
}

impl FromStr for Mode {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "still" => Ok(Self::Still),
            "movie" => Ok(Self::Movie),
            other => Err(Error::config(format!(
                "readout mode must be \"still\" or \"movie\", got \"{other}\""
            ))),
        }
    }
}

/// How the virtual sensor's size is chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum Resolution {
    /// The sensor has the input's size; clocks scale so the frame period stays the camera's.
    MatchInput,
    /// The sensor has the camera's real size and clocks; the input is cropped and resampled.
    #[default]
    Native,
}

impl Display for Resolution {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MatchInput => "match-input",
            Self::Native => "native",
        })
    }
}

impl FromStr for Resolution {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "match-input" => Ok(Self::MatchInput),
            "native" => Ok(Self::Native),
            other => Err(Error::config(format!(
                "resolution must be \"match-input\" or \"native\", got \"{other}\""
            ))),
        }
    }
}

/// How the camera is held relative to the scene.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum Orientation {
    /// Portrait when the input is taller than wide, landscape otherwise.
    #[default]
    Auto,
    /// The camera is held level; sensor rows run across the scene.
    Landscape,
    /// The camera is held vertically; sensor rows run up the scene.
    ///
    /// The scene is rotated 90 degrees clockwise onto the landscape sensor and the
    /// developed frame is rotated back, so readout effects run vertically in the image.
    Portrait,
}

impl Display for Orientation {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Auto => "auto",
            Self::Landscape => "landscape",
            Self::Portrait => "portrait",
        })
    }
}

impl FromStr for Orientation {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "auto" => Ok(Self::Auto),
            "landscape" => Ok(Self::Landscape),
            "portrait" => Ok(Self::Portrait),
            other => Err(Error::config(format!(
                "orientation must be \"auto\", \"landscape\" or \"portrait\", got \"{other}\""
            ))),
        }
    }
}

/// The `[readout]` section: readout mode, sensor resolution, camera orientation, JPEG quality.
///
/// With `resolution = "match-input"`, `long_edge` limits the virtual sensor: the
/// input's aspect fitted into that many pixels on its long side, so the whole chain
/// runs at that size and the input is area-averaged onto it. The bends are sized in
/// sensor pixels and line periods, so a small sensor shows them large.
///
/// `jpeg` picks the quality setting the camera writes, one of its own tables, in place
/// of the readout mode's (`[still] jpeg`, `[movie] jpeg`): the photographer choosing
/// another quality in the menu. An unknown name fails to parse, naming the tables.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct Readout {
    /// Still or movie readout.
    pub mode: Mode,
    /// Match the input's size or use the camera's native size.
    pub resolution: Resolution,
    /// How the camera is held.
    pub orientation: Orientation,
    /// Longest side of a match-input sensor in pixels; `None` keeps the input's size.
    ///
    /// The sensor takes the input's aspect with its long side at most this long; an
    /// input within the limit keeps its own size. It needs `resolution =
    /// "match-input"` and lies in [`MIN_LONG_EDGE`](Self::MIN_LONG_EDGE) to
    /// [`MAX_LONG_EDGE`](Self::MAX_LONG_EDGE).
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub long_edge: Option<u32>,
    /// JPEG quality setting the camera writes; `None` keeps the readout mode's.
    ///
    /// One of the camera's `[jpeg.tables]`: `"superfine"`, `"fine"` or `"normal"`. It
    /// reaches the direct round trip and the scan's path through the compressed buffer
    /// alike.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub jpeg: Option<Quality>,
}

impl Readout {
    /// Shortest accepted `long_edge` in pixels.
    ///
    /// Eight Bayer quads along the long side, and at 4:3 still a row pair in a movie
    /// readout that reads one pair in four; a smaller sensor has no room to show a bend.
    pub const MIN_LONG_EDGE: u32 = 16;

    /// Longest accepted `long_edge` in pixels.
    ///
    /// Twice a 4K frame's long side; the limit never enlarges the input, so a larger
    /// value changes nothing and is taken for a typo.
    pub const MAX_LONG_EDGE: u32 = 8192;

    /// Checks the section on its own.
    ///
    /// # Errors
    ///
    /// Returns a configuration error naming `readout.long_edge` if it is set with the
    /// native resolution or lies outside its range.
    pub(crate) fn validate(&self) -> Result<(), Error> {
        let Some(long_edge) = self.long_edge else {
            return Ok(());
        };
        if self.resolution != Resolution::MatchInput {
            return Err(Error::config(format!(
                "readout.long_edge needs resolution = \"match-input\"; the {} sensor has \
                 the camera's own size",
                self.resolution
            )));
        }
        crate::validate::count_within(
            "readout.long_edge",
            long_edge,
            Self::MIN_LONG_EDGE,
            Self::MAX_LONG_EDGE,
        )
    }
}

/// The `[scene]` section: how bright the photographed scene was beyond the input's white.
///
/// An 8-bit input photo was tone-mapped by the camera that took it: its highlights
/// were rolled off by a shoulder and clipped at code 255. Scene preparation inverts a
/// soft shoulder that starts at `shoulder_start` (linear light, reference white 1.0)
/// and maps input white to `headroom`, so clipped skies and lights reach the virtual
/// sensor brighter than reference white. `headroom = 1` takes the input as it is.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct SceneInput {
    /// Brightness of the input's clipped white in multiples of reference white.
    pub headroom: f64,
    /// Linear input level, as a fraction of white, where the highlight shoulder begins.
    pub shoulder_start: f64,
}

impl Default for SceneInput {
    /// Returns a headroom of 2.5 above a shoulder that starts at 0.8 of white.
    fn default() -> Self {
        Self {
            headroom: 2.5,
            shoulder_start: 0.8,
        }
    }
}

/// The `[sensor]` section of a preset: replacements for the camera's sensor settings.
///
/// Every field is optional; `None` keeps the camera's value for the readout mode.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct SensorOverride {
    /// Exposure (integration) time in seconds, replacing the camera's `exposure_s`.
    ///
    /// The collected charge scales with it over the camera's `nominal_exposure_s`, and
    /// so does the dark charge; the smear relative to the signal scales inversely. The
    /// movie readout's electronic shutter integrates at most one frame period, `1 / fps`,
    /// so a longer value is limited to that in movie mode.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub exposure_s: Option<f64>,
}

/// The `[bend]` section: circuit modifications patched into the camera.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct Bend {
    /// The bend circuit on the ADC data bus.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub bus: Option<BusBend>,
    /// Faults on the CCD's vertical and horizontal clocks.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub clocks: Option<ClockBend>,
    /// Modifications of the analog front end.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub afe: Option<AfeBend>,
    /// The IR-cut filter slid off the sensor, `[bend.optics]`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub optics: Option<OpticsBend>,
    /// The sensor's temperature and substrate bias, `[bend.sensor]`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub sensor: Option<SensorBend>,
    /// Extra loads and disturbances on the supply rail, `[bend.rail]`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub rail: Option<RailBend>,
    /// The timing generator reclocked from a replacement oscillator, `[bend.clock]`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub clock: Option<ReclockBend>,
    /// Faulted address and data pins and the heat of the frame-buffer SDRAM, `[bend.memory]`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub memory: Option<MemoryBend>,
    /// Missed and weak pulses on the CCD's reset gate, `[bend.reset]`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub reset: Option<ResetBend>,
    /// Bit errors on the AFE's serial programming link, `[bend.serial]`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub serial: Option<SerialBend>,
    /// Light leaking onto the sensor from one edge, `[bend.leak]`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub leak: Option<LeakBend>,
}

impl Bend {
    /// The names of the bend sections set, as the file writes them after `bend.`.
    ///
    /// The names come in the order of the struct's fields, the order `vcb presets`
    /// prints them in; an unbent camera has none.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcb_core::Preset;
    /// use vcb_core::preset::RailBend;
    ///
    /// let mut preset = Preset::new("a520");
    /// assert!(preset.bend.sections().is_empty());
    /// preset.bend.rail = Some(RailBend::default());
    /// assert_eq!(preset.bend.sections(), ["rail"]);
    /// ```
    #[must_use]
    pub fn sections(&self) -> Vec<&'static str> {
        [
            self.bus.as_ref().map(|_| "bus"),
            self.clocks.as_ref().map(|_| "clocks"),
            self.afe.as_ref().map(|_| "afe"),
            self.optics.as_ref().map(|_| "optics"),
            self.sensor.as_ref().map(|_| "sensor"),
            self.rail.as_ref().map(|_| "rail"),
            self.clock.as_ref().map(|_| "clock"),
            self.memory.as_ref().map(|_| "memory"),
            self.reset.as_ref().map(|_| "reset"),
            self.serial.as_ref().map(|_| "serial"),
            self.leak.as_ref().map(|_| "leak"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// The `[bend.bus]` section: the DIP-switch, capacitor and gate circuit on the data bus.
///
/// The selected source pins join node S, optionally through `series_ohm`; S couples
/// through the `cap_uf` capacitor to node F, and the `pot_kohm` potentiometer loads one
/// of the two nodes to ground. `function` routes F to the target pin directly, through
/// an inverter or through a divide-by-two flip-flop; the target pin joins through
/// `series_ohm` too. Source pins lie in `D2` to `D11` and the target in `D4` to `D11`
/// or ground, the positions of the bend's selector switches.
///
/// `pot_node` picks the potentiometer's node:
///
/// - `"f"`: the pot returns F to ground, so the capacitor and pot form a high-pass
///   filter and F swings around 0 V with the edges of the source mix.
/// - `"s"`, as the schematic draws it: the pot loads the source bus, F keeps only the
///   gate inputs' leakage and clamp diodes, so F follows the source mix shifted by the
///   capacitor's charge, which the diodes restore whenever F passes a supply rail.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct BusBend {
    /// Data lines switched into the source bank, by bit number.
    pub source_pins: Vec<u8>,
    /// Where the function output is connected.
    pub target: Target,
    /// The gate between node F and the target.
    pub function: Function,
    /// Coupling capacitor in microfarads.
    pub cap_uf: f64,
    /// Potentiometer to ground in kilohms; 0 grounds its node.
    pub pot_kohm: f64,
    /// The node the potentiometer loads: `"f"` (default) or `"s"`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub pot_node: PotNode,
    /// Patch resistor between each tapped pin and its bus in ohms; 0 is a direct wire.
    #[cfg_attr(feature = "serde", serde(default))]
    pub series_ohm: f64,
    /// Whether the source and target banks share one bus wire.
    #[cfg_attr(feature = "serde", serde(default))]
    pub common_bus: bool,
}

/// Mean duration of a vertical clock fault when a preset does not set one, in native lines.
///
/// PROVISIONAL: long enough to show as a visible slip, short enough to stay a glitch.
const DEFAULT_V_STALL_LINES: f64 = 4.0;

/// Largest horizontal glitch shift when a preset does not set one, as a fraction of the line.
///
/// The `0.2 * W` bound of the horizontal clock delay model in
/// `docs/research/circuit-bend-reference.md`.
const DEFAULT_H_SHIFT_FRAC: f64 = 0.2;

/// The `[bend.clocks]` section: degraded CCD transfer clocks.
///
/// See [`readout`](crate::readout) for the transfer model these values drive.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct ClockBend {
    /// Charge transfer efficiency replacing the sensor's own; `None` keeps the camera's.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub cte: Option<f64>,
    /// Mean rate of vertical clock faults (stalls and double pulses) per second of readout.
    pub v_pulse_drop_hz: f64,
    /// Mean duration of a vertical clock fault in native lines; at least 1.
    pub v_stall_lines: f64,
    /// Mean rate of horizontal register glitch bands per second of readout.
    pub h_glitch_hz: f64,
    /// Largest glitch-band shift as a fraction of the line, in `[0, 1]`.
    pub h_shift_frac: f64,
}

impl Default for ClockBend {
    fn default() -> Self {
        Self {
            cte: None,
            v_pulse_drop_hz: 0.0,
            v_stall_lines: DEFAULT_V_STALL_LINES,
            h_glitch_hz: 0.0,
            h_shift_frac: DEFAULT_H_SHIFT_FRAC,
        }
    }
}

/// The `[bend.afe]` section: modifications of the analog front end.
///
/// See [`afe`](crate::afe) for the analog model these values drive.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct AfeBend {
    /// An oscillator coupled into the signal path ahead of the ADC.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub inject: Option<Inject>,
    /// An oscillator modulating the programmable gain.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub gain_mod: Option<GainMod>,
    /// Delay of the CDS reset sample in pixel periods of the camera's own clock.
    ///
    /// 0 is the correct clamp timing. The delay is a time, so it spans the same share
    /// of a line at every resolution.
    pub cds_lag_px: f64,
    /// Fraction of the delayed level the late reset sample subtracts, in `[0, 1]`.
    pub cds_mix: f64,
}

/// The `[isp]` section of a preset: replacements for the camera's processing values.
///
/// Every field is optional; `None` keeps the value from the camera file. Field
/// meanings match [`camera::Isp`](crate::camera::Isp).
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct IspOverride {
    /// White-balance mode; daylight gains unless set to auto or servo.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub wb: Option<WbMode>,
    /// Time constant of the white-balance servo in seconds.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub wb_tau_s: Option<f64>,
    /// Daylight red gain.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub wb_r_gain: Option<f64>,
    /// Daylight blue gain.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub wb_b_gain: Option<f64>,
    /// Colour matrix from XYZ to camera RGB that the processor assumes, row major.
    ///
    /// The sensor's response stays the camera file's; a different matrix here renders
    /// colours as a mis-profiled processor would.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub xyz_to_cam: Option<[[f64; 3]; 3]>,
    /// Tone curve slope at mid-grey.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub tone_contrast: Option<f64>,
    /// Linear level below which the tone curve compresses shadows towards black.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub tone_toe: Option<f64>,
    /// Tone curve highlight compression.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub tone_shoulder: Option<f64>,
    /// Chroma noise reduction radius as a fraction of the frame width.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub chroma_nr_frac: Option<f64>,
    /// Luma noise reduction radius as a fraction of the frame width.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub luma_nr_frac: Option<f64>,
    /// Unsharp-mask radius as a fraction of the frame width.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub sharpen_radius_frac: Option<f64>,
    /// Unsharp-mask gain.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub sharpen_gain: Option<f64>,
    /// Auto-exposure target luminance.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub ae_target: Option<f64>,
    /// Auto-exposure mode.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub ae_mode: Option<AeMode>,
    /// Time constant of the auto-exposure servo in seconds.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub ae_tau_s: Option<f64>,
    /// Offset `[dx, dy]` of the mosaic the processor assumes against the sensor's, each 0 or 1.
    ///
    /// The processor takes the site at `(x, y)` for the colour the sensor's `[sensor]
    /// cfa` has at `(x + dx, y + dy)`: a start-of-line or start-of-frame count off by one
    /// in its timing, or the wrong sensor table in the firmware. Its white balance,
    /// demosaic and metering then act on the wrong sites; the sensor and the AFE keep
    /// the true mosaic. `[1, 0]` and `[0, 1]` develop the greens as red and blue, a
    /// maze and a strong cast; `[1, 1]` swaps red and blue. `None` and `[0, 0]` are the
    /// camera's own phase. See [`isp`](crate::isp).
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub cfa_phase: Option<[u8; 2]>,
}

impl IspOverride {
    /// Returns the processor's mosaic offset `[dx, dy]`; `[0, 0]` without `cfa_phase`.
    pub(crate) fn phase(&self) -> [u32; 2] {
        self.cfa_phase.map_or([0, 0], |phase| phase.map(u32::from))
    }
}
