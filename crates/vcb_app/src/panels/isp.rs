//! The processor panel: overrides of the image processor's settings, and its JPEG encoder.
//!
//! Every setting starts at the camera's own value, shown dimmed. Moving a control
//! writes that one value into the preset's `[isp]` section; its reset button removes
//! it again, and removing the last one removes the section. Values the panel does not
//! show, such as a colour-matrix override written by hand, are kept as they are.
//!
//! The first row is the mosaic phase, `cfa_phase`: the layout the processor assumes
//! for the sensor's colour filters, one of the four Bayer phases, named as the
//! processor reads them, the sensor's own dimmed. One column or one row off develops
//! the greens as red and blue, a maze under a magenta cast; both swap red and blue.
//! The JPEG encoder's section at the end shows the quality in effect, the preset's
//! `[readout] jpeg` set in the readout panel or the camera's for the readout mode.
//!
//! Units: white-balance gains and tone contrast are factors (×), the toe and the
//! auto-exposure target are percent of reference white, the shoulder percent of the
//! output range, and blur radii (noise reduction and sharpening) pixels of the full
//! render; the preset stores the radii as fractions of the frame width, so a radius
//! keeps its look at every resolution. Servo time constants are seconds of camera time.

use eframe::egui::Ui;
use vcb_core::codec::{ChromaUp, Quality, Subsampling};
use vcb_core::isp::{AeMode, WbMode};
use vcb_core::preset::{IspOverride, Mode};
use vcb_core::sensor::Cfa;
use vcb_core::{Camera, Preset};

use crate::panels::{self, Bench, Block, Dial, Edit, Scale};

/// A numeric processor setting the panel can override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// Daylight red gain.
    WbRedGain,
    /// Daylight blue gain.
    WbBlueGain,
    /// White-balance servo time constant.
    WbTau,
    /// Tone curve slope at mid-grey.
    ToneContrast,
    /// Tone curve toe.
    ToneToe,
    /// Tone curve shoulder.
    ToneShoulder,
    /// Chroma noise reduction radius.
    ChromaNr,
    /// Luma noise reduction radius.
    LumaNr,
    /// Unsharp-mask radius.
    SharpenRadius,
    /// Unsharp-mask gain.
    SharpenGain,
    /// Auto-exposure target.
    AeTarget,
    /// Auto-exposure servo time constant.
    AeTau,
}

impl Field {
    /// Every field, in panel order.
    pub const ALL: [Self; 12] = [
        Self::WbRedGain,
        Self::WbBlueGain,
        Self::WbTau,
        Self::ToneContrast,
        Self::ToneToe,
        Self::ToneShoulder,
        Self::ChromaNr,
        Self::LumaNr,
        Self::SharpenRadius,
        Self::SharpenGain,
        Self::AeTarget,
        Self::AeTau,
    ];

    /// The camera's own value of the field.
    #[must_use]
    pub fn camera(self, camera: &Camera) -> f64 {
        let isp = &camera.isp;
        match self {
            Self::WbRedGain => isp.wb_r_gain,
            Self::WbBlueGain => isp.wb_b_gain,
            Self::WbTau => isp.wb_tau_s,
            Self::ToneContrast => isp.tone_contrast,
            Self::ToneToe => isp.tone_toe,
            Self::ToneShoulder => isp.tone_shoulder,
            Self::ChromaNr => isp.chroma_nr_frac,
            Self::LumaNr => isp.luma_nr_frac,
            Self::SharpenRadius => isp.sharpen_radius_frac,
            Self::SharpenGain => isp.sharpen_gain,
            Self::AeTarget => isp.ae_target,
            Self::AeTau => isp.ae_tau_s,
        }
    }

    /// The preset's override of the field.
    #[must_use]
    pub fn get(self, isp: &IspOverride) -> Option<f64> {
        match self {
            Self::WbRedGain => isp.wb_r_gain,
            Self::WbBlueGain => isp.wb_b_gain,
            Self::WbTau => isp.wb_tau_s,
            Self::ToneContrast => isp.tone_contrast,
            Self::ToneToe => isp.tone_toe,
            Self::ToneShoulder => isp.tone_shoulder,
            Self::ChromaNr => isp.chroma_nr_frac,
            Self::LumaNr => isp.luma_nr_frac,
            Self::SharpenRadius => isp.sharpen_radius_frac,
            Self::SharpenGain => isp.sharpen_gain,
            Self::AeTarget => isp.ae_target,
            Self::AeTau => isp.ae_tau_s,
        }
    }

    /// The override's slot for the field.
    fn slot(self, isp: &mut IspOverride) -> &mut Option<f64> {
        match self {
            Self::WbRedGain => &mut isp.wb_r_gain,
            Self::WbBlueGain => &mut isp.wb_b_gain,
            Self::WbTau => &mut isp.wb_tau_s,
            Self::ToneContrast => &mut isp.tone_contrast,
            Self::ToneToe => &mut isp.tone_toe,
            Self::ToneShoulder => &mut isp.tone_shoulder,
            Self::ChromaNr => &mut isp.chroma_nr_frac,
            Self::LumaNr => &mut isp.luma_nr_frac,
            Self::SharpenRadius => &mut isp.sharpen_radius_frac,
            Self::SharpenGain => &mut isp.sharpen_gain,
            Self::AeTarget => &mut isp.ae_target,
            Self::AeTau => &mut isp.ae_tau_s,
        }
    }

    /// The field's knob; a blur radius is shown in pixels of a frame one pixel wide.
    ///
    /// The range table holds a radius as a fraction of the frame's width;
    /// [`Field::dial_at`] shows it in pixels of the full render.
    #[must_use]
    pub const fn dial(self) -> Dial {
        match self {
            Self::WbRedGain => Dial::new("isp.wb_r_gain").decimals(2),
            Self::WbBlueGain => Dial::new("isp.wb_b_gain").decimals(2),
            Self::WbTau => Dial::new("isp.wb_tau_s"),
            Self::ToneContrast => Dial::new("isp.tone_contrast").decimals(2),
            Self::ToneToe => Dial::new("isp.tone_toe")
                .shown(Scale::Times(100.0), " % of white")
                .decimals(1),
            Self::ToneShoulder => Dial::new("isp.tone_shoulder")
                .shown(Scale::Times(100.0), " % of range")
                .decimals(0),
            Self::ChromaNr => Dial::new("isp.chroma_nr_frac")
                .shown(Scale::Times(1.0), " px")
                .decimals(1),
            Self::LumaNr => Dial::new("isp.luma_nr_frac")
                .shown(Scale::Times(1.0), " px")
                .decimals(2),
            Self::SharpenRadius => Dial::new("isp.sharpen_radius_frac")
                .shown(Scale::Times(1.0), " px")
                .decimals(2),
            Self::SharpenGain => Dial::new("isp.sharpen_gain").decimals(2),
            Self::AeTarget => Dial::new("isp.ae_target")
                .shown(Scale::Times(100.0), " % of white")
                .decimals(0),
            Self::AeTau => Dial::new("isp.ae_tau_s"),
        }
    }

    /// The field's knob when the full render is `width` pixels wide: a radius in its pixels.
    #[must_use]
    pub fn dial_at(self, width: f64) -> Dial {
        let mut dial = self.dial();
        if matches!(self, Self::ChromaNr | Self::LumaNr | Self::SharpenRadius) {
            dial.scale = Scale::Times(width.max(1.0));
        }
        dial
    }
}

/// The value of `field` in effect and whether the preset overrides it.
#[must_use]
pub fn value(isp: Option<&IspOverride>, camera: &Camera, field: Field) -> (f64, bool) {
    match isp.and_then(|isp| field.get(isp)) {
        Some(value) => (value, true),
        None => (field.camera(camera), false),
    }
}

/// Overrides `field` with `value`, creating the `[isp]` section if needed.
pub fn set(isp: &mut Option<IspOverride>, field: Field, value: f64) {
    *field.slot(isp.get_or_insert_with(IspOverride::default)) = Some(value);
}

/// Returns `field` to the camera's value; an `[isp]` section left empty is removed.
pub fn reset(isp: &mut Option<IspOverride>, field: Field) {
    if let Some(section) = isp.as_mut() {
        *field.slot(section) = None;
    }
    tidy(isp);
}

/// Sets or, with `None`, resets the white-balance mode.
pub fn set_wb(isp: &mut Option<IspOverride>, mode: Option<WbMode>) {
    if mode.is_some() {
        isp.get_or_insert_with(IspOverride::default).wb = mode;
    } else if let Some(section) = isp.as_mut() {
        section.wb = None;
        tidy(isp);
    }
}

/// Sets or, with `None`, resets the auto-exposure mode.
pub fn set_ae(isp: &mut Option<IspOverride>, mode: Option<AeMode>) {
    if mode.is_some() {
        isp.get_or_insert_with(IspOverride::default).ae_mode = mode;
    } else if let Some(section) = isp.as_mut() {
        section.ae_mode = None;
        tidy(isp);
    }
}

/// Sets or, with `None`, resets the processor's mosaic phase `[dx, dy]`.
pub fn set_phase(isp: &mut Option<IspOverride>, phase: Option<[u8; 2]>) {
    if phase.is_some() {
        isp.get_or_insert_with(IspOverride::default).cfa_phase = phase;
    } else if let Some(section) = isp.as_mut() {
        section.cfa_phase = None;
        tidy(isp);
    }
}

/// The four mosaic phases `[dx, dy]` in panel order: in step, a column, a row, both.
pub const PHASES: [[u8; 2]; 4] = [[0, 0], [1, 0], [0, 1], [1, 1]];

/// The layout the processor assumes for `camera`'s sensor at the mosaic phase `phase`.
#[must_use]
pub fn believed_cfa(camera: &Camera, phase: [u8; 2]) -> Cfa {
    camera
        .sensor
        .cfa
        .shifted(u32::from(phase[0]), u32::from(phase[1]))
}

/// What the processor makes of `camera`'s mosaic at the phase `phase`, for the hint under it.
#[must_use]
pub fn phase_readout(camera: &Camera, phase: [u8; 2]) -> String {
    let sensor = camera.sensor.cfa;
    let believed = believed_cfa(camera, phase);
    match phase {
        [0, 0] => format!("The processor reads the {sensor} mosaic in step."),
        [1, 1] => format!(
            "The processor reads the {sensor} sensor as {believed}, a column and a row off: red and blue swap, each under the other's gain, so neutrals turn warm."
        ),
        [dx, _] => format!(
            "The processor reads the {sensor} sensor as {believed}, a {} off: the greens develop as red and blue, a maze along every edge under a magenta cast; grey world takes the cast back.",
            if dx == 1 { "column" } else { "row" }
        ),
    }
}

/// The tooltip of the mosaic phase.
const PHASE_HOVER: &str = "The colour-filter layout the processor assumes, against the sensor's: a start-of-line or start-of-frame count off by one in its timing, or the wrong sensor table in the firmware; its white balance, demosaic and metering act on the wrong sites, while the sensor and the AFE keep the true mosaic; the sensor's own layout shown dimmed";

/// Removes an `[isp]` section that overrides nothing.
fn tidy(isp: &mut Option<IspOverride>) {
    if isp.as_ref() == Some(&IspOverride::default()) {
        *isp = None;
    }
}

/// The tooltip of the white-balance mode.
const WB_HOVER: &str = "Daylight: the fixed daylight gains. Auto: grey world, each frame balanced to neutral. Servo: grey world that follows the scene with a lag";

/// The tooltip of the auto-exposure mode.
const AE_HOVER: &str = "Fixed: the exposure as set. Scene: metered on each frame. Servo: follows the scene's brightness with a lag, as the live view does";

/// The white-balance choices.
const WB_MODES: [(WbMode, &str); 3] = [
    (WbMode::Daylight, "Daylight"),
    (WbMode::Auto, "Auto"),
    (WbMode::Servo, "Servo"),
];

/// The auto-exposure choices.
const AE_MODES: [(AeMode, &str); 3] = [
    (AeMode::Fixed, "Fixed"),
    (AeMode::Scene, "Scene"),
    (AeMode::Servo, "Servo"),
];

/// Draws the processor panel; `width` is the full render's width, `jpeg` scrolls to the encoder.
pub fn show(
    ui: &mut Ui,
    bench: &mut Bench<'_>,
    preset: &mut Preset,
    camera: &Camera,
    width: f64,
    jpeg: bool,
) -> Edit {
    panels::tools_header(ui, bench, Block::Processor);
    let mode = preset.readout.mode;
    let quality = preset.readout.jpeg;
    let mut rows = Rows {
        isp: &mut preset.isp,
        camera,
        bench,
        width,
        edit: Edit::default(),
    };

    mosaic(ui, &mut rows);

    panels::section(ui, "White balance");
    panels::grid(ui, "isp-wb", |ui| {
        let mut wb = rows.isp.as_ref().and_then(|isp| isp.wb);
        let before = wb;
        panels::override_choice(
            ui,
            &mut rows.edit,
            "Mode",
            WB_HOVER,
            &mut wb,
            WbMode::Daylight,
            &WB_MODES,
        );
        if wb != before {
            set_wb(rows.isp, wb);
        }
        rows.field(ui, Field::WbRedGain, "Red gain");
        rows.field(ui, Field::WbBlueGain, "Blue gain");
        if wb == Some(WbMode::Servo) {
            rows.field(ui, Field::WbTau, "Servo lag");
        }
    });

    panels::section(ui, "Tone");
    panels::grid(ui, "isp-tone", |ui| {
        rows.field(ui, Field::ToneContrast, "Contrast");
        rows.field(ui, Field::ToneToe, "Toe");
        rows.field(ui, Field::ToneShoulder, "Shoulder");
    });

    panels::section(ui, "Noise reduction and sharpening");
    panels::grid(ui, "isp-detail", |ui| {
        rows.field(ui, Field::ChromaNr, "Chroma NR");
        rows.field(ui, Field::LumaNr, "Luma NR");
        rows.field(ui, Field::SharpenRadius, "Sharpen radius");
        rows.field(ui, Field::SharpenGain, "Sharpen gain");
    });

    panels::section(ui, "Auto-exposure");
    panels::grid(ui, "isp-ae", |ui| {
        let mut ae = rows.isp.as_ref().and_then(|isp| isp.ae_mode);
        let before = ae;
        panels::override_choice(
            ui,
            &mut rows.edit,
            "Mode",
            AE_HOVER,
            &mut ae,
            camera.isp.ae_mode,
            &AE_MODES,
        );
        if ae != before {
            set_ae(rows.isp, ae);
        }
        let ae = ae.unwrap_or(camera.isp.ae_mode);
        if ae != AeMode::Fixed {
            rows.field(ui, Field::AeTarget, "Target");
        }
        if ae == AeMode::Servo {
            rows.field(ui, Field::AeTau, "Servo lag");
        }
    });
    if rows
        .isp
        .as_ref()
        .is_some_and(|isp| isp.xyz_to_cam.is_some())
    {
        panels::hint(
            ui,
            "The preset's colour-matrix override is kept as written.",
        );
    }

    if jpeg {
        ui.scroll_to_cursor(Some(eframe::egui::Align::TOP));
    }
    encoder(ui, camera, mode, quality);
    rows.edit
}

/// The mosaic phase's row and the hint naming what the processor makes of the sensor.
fn mosaic(ui: &mut Ui, rows: &mut Rows<'_, '_>) {
    panels::section(ui, "Mosaic");
    panels::grid(ui, "isp-mosaic", |ui| {
        let mut phase = rows.isp.as_ref().and_then(|isp| isp.cfa_phase);
        let before = phase;
        let names = PHASES.map(|phase| believed_cfa(rows.camera, phase).to_string());
        let options: Vec<([u8; 2], &str)> = PHASES
            .iter()
            .zip(&names)
            .map(|(&phase, name)| (phase, name.as_str()))
            .collect();
        panels::override_choice(
            ui,
            &mut rows.edit,
            "Mosaic phase",
            PHASE_HOVER,
            &mut phase,
            [0, 0],
            &options,
        );
        if phase != before {
            set_phase(rows.isp, phase);
        }
    });
    let phase = rows
        .isp
        .as_ref()
        .and_then(|isp| isp.cfa_phase)
        .unwrap_or([0, 0]);
    panels::hint(ui, &phase_readout(rows.camera, phase));
}

/// The camera's own JPEG quality in `mode`: its still or its movie setting.
#[must_use]
pub fn camera_quality(camera: &Camera, mode: Mode) -> Quality {
    match mode {
        Mode::Still => camera.still.jpeg,
        Mode::Movie => camera.movie.jpeg,
    }
}

/// The name of a quality setting as the camera's menu shows it.
#[must_use]
pub fn quality_name(quality: Quality) -> &'static str {
    match quality {
        Quality::Superfine => "Superfine",
        Quality::Fine => "Fine",
        Quality::Normal => "Normal",
    }
}

/// The JPEG encoder's settings, read-only: the quality in effect, `set` the preset's, and the chroma.
fn encoder(ui: &mut Ui, camera: &Camera, mode: Mode, set: Option<Quality>) {
    panels::section(ui, "JPEG encoder");
    panels::grid(ui, "isp-jpeg", |ui| {
        let quality = match set {
            Some(quality) => format!("{}, from the preset", quality_name(quality)),
            None => format!(
                "{}, the camera's",
                quality_name(camera_quality(camera, mode))
            ),
        };
        panels::value_row(
            ui,
            "Quality",
            &quality,
            "The camera's quantisation tables for the quality setting: the readout mode's, or the one the Readout panel picks",
        );
        let subsampling = match camera.jpeg.subsampling {
            Subsampling::S444 => "4:4:4",
            Subsampling::S422 => "4:2:2",
            Subsampling::S420 => "4:2:0",
        };
        let upsampling = match camera.jpeg.chroma_upsample {
            ChromaUp::Nearest => "nearest",
            ChromaUp::Bilinear => "bilinear",
        };
        panels::value_row(
            ui,
            "Chroma",
            &format!("{subsampling}, {upsampling} upsampling"),
            "Chroma subsampling of the encoder and upsampling of the decoder that shows the file",
        );
    });
}

/// What the processor panel's rows share: the overrides, the camera, the bench and the render width.
struct Rows<'a, 'b> {
    isp: &'a mut Option<IspOverride>,
    camera: &'a Camera,
    bench: &'a mut Bench<'b>,
    width: f64,
    edit: Edit,
}

impl Rows<'_, '_> {
    /// A grid row overriding `field`, through the camera's value while untouched.
    fn field(&mut self, ui: &mut Ui, field: Field, label: &str) {
        let (shown, touched) = value(self.isp.as_ref(), self.camera, field);
        let mut slot = touched.then_some(shown);
        let before = slot;
        let dial = field.dial_at(self.width);
        panels::override_row(
            ui,
            &mut self.edit,
            label,
            hover(field),
            &mut slot,
            self.bench.default(&dial),
            &self.bench.knob(&dial),
        );
        if slot != before {
            match slot {
                Some(value) => set(self.isp, field, value),
                None => reset(self.isp, field),
            }
        }
    }
}

/// The tooltip of a field.
fn hover(field: Field) -> &'static str {
    match field {
        Field::WbRedGain => {
            "Daylight gain of the red channel relative to green; the servo starts here"
        }
        Field::WbBlueGain => {
            "Daylight gain of the blue channel relative to green; the servo starts here"
        }
        Field::WbTau => "Time constant of the white-balance servo, in seconds of camera time",
        Field::ToneContrast => "Slope of the tone curve at mid-grey",
        Field::ToneToe => {
            "Linear level below which the tone curve compresses shadows towards black"
        }
        Field::ToneShoulder => {
            "Part of the output range below white given to the highlight roll-off"
        }
        Field::ChromaNr => "Blur of the colour-difference planes: its standard deviation in pixels",
        Field::LumaNr => "Blur of luma in flat areas: its standard deviation in pixels",
        Field::SharpenRadius => "Blur of the unsharp mask: its standard deviation in pixels",
        Field::SharpenGain => "Fraction of the high-pass detail the unsharp mask adds back",
        Field::AeTarget => "Mean luminance auto-exposure aims for, in percent of reference white",
        Field::AeTau => "Time constant of the auto-exposure servo, in seconds of camera time",
    }
}
