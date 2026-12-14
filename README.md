# Virtual Camera Bender

Virtual Camera Bender simulates a circuit-bent early-2000s CCD compact camera, starting
with the Canon PowerShot A520 and the documented bend soldered across its ADC data bus.
A photo or video goes back to being light and travels through a physical model of the
camera: charge in the sensor, volts in the analog front end, bits on the bus, the bend
circuit's capacitor and logic gates, the image processor and the JPEG encoder. The
glitches are not filters; they come out of the circuit, configured in ohms,
microfarads and hertz.

Beside the bus bend, the CCD's clock faults and an oscillator injected into the analog
front end, the camera can be bent many more ways, each modelled in the hardware it
changes: the IR-cut filter slid off the sensor, so the silicon sees near
infrared; a light leak in the body, a glow from one edge that bypasses the lens, the
shutter and the filter; a heat gun on the CCD, whose dark current doubles every few
degrees into grain, hot crosses and the output amplifier's glow, and a turned
substrate bias that clips highlights or lets them bloom along the columns; a weak,
flaky reset gate on the CCD's output, which turns bright runs black and solarises the
sky; a noisy contact on the analog front end's serial programming link, which flashes
wrong gains, tints and green mazes into single frames; a sagging, rippling supply rail
that blooms rows, locks the analog front end out and browns the processor out; a
replaced master oscillator that the image processor no longer keeps in step with; and
the frame-buffer memory, whose faulted address pins fold the frame in powers of two
and let earlier frames through, whose faulted data pins posterise it and lift its
black, and whose cells, under a heat gun, lose their bits before the refresh; and,
where the compressed JPEG sits in the same bent chip, a flipped bit of its scan, which
the decoder reads out of step: the picture holds, then shifts, tints and runs dark or
grey, or repeats strips of an earlier frame.

The reference for the A520 bend is a set of photos from a real modified camera. The
validation sheet puts our HPF, DIV and INV renders beside them; it is built by
`scripts/validate-a520.sh` from local reference images into the gitignored
`validation/` folder, so no sheet is committed.

## Build and run

You need Rust 1.95 or later; in the repository rustup builds with the 1.99.1 that
`rust-toolchain.toml` pins for the gates. Video also needs `ffmpeg` and `ffprobe` on
`PATH` (or named by `VCB_FFMPEG` and `VCB_FFPROBE`).

```sh
cargo build --release
```

The binary is `target/release/vcb`. Run it from the repository root, where it finds
camera files in `cameras/` (or pass `--camera-dir`, or set `VCB_CAMERAS`).

Render a photo through a preset; the output extension picks PNG or JPEG:

```sh
vcb render samples/sample-01.jpg hpf.png --preset presets/a520-hpf.toml
```

Render a video through one stateful camera, so oscillator phase and circuit state
carry from frame to frame; `--mode movie` switches to the line-skipped movie readout:

```sh
vcb render-video clip.mp4 bent.mp4 --preset presets/a520-div.toml --mode movie --start 2 --duration 5
```

A preset's `[drift]` section keeps the bender's hands on the knobs during a video: each
knob the preset sets wanders around its value on a smooth track (`wander_frac` of its
working span, a new heading every `1 / speed_hz` seconds), and at `jog_hz` a jog flips
one switch or moves one probe. Frame 0 is the preset itself, and a still ignores it.

Render one image through several presets into a labelled contact sheet, with optional
reference images appended as extra tiles:

```sh
vcb sheet sheet.png --input samples/sample-01.jpg \
  --preset presets/a520-clean.toml presets/a520-hpf.toml presets/a520-div.toml presets/a520-inv.toml
```

Print the clocks a preset derives for a given input, such as the pixel period, line
period and frame rate of the virtual sensor:

```sh
vcb inspect --preset presets/a520-hpf.toml --input samples/sample-01.jpg
```

Roll random cameras: each roll is a coherent set of bends with physical values drawn
from their knobs' ranges under one severity (`gentle`, `broken`, `wrecked` or
`explore`), written as an ordinary preset file named after the rolled camera, with a
description of what it holds. `--family` keeps a roll to one stage (`optics`, `sensor`,
`readout`, `afe`, `bus`, `clock`, `power`, `memory`, `processor`); `--from <preset>`
with `--family` or `--section` re-rolls that part of an existing preset and keeps the
rest. `--hands` also rolls the bender's hands for a video, a `[drift]` section from the
same seed and band; with `--from` and neither `--family` nor `--section` it rolls the
hands alone. Without `--seed` the seed comes from the clock and is printed, so a run can
be repeated:

```sh
vcb roll --out rolls --severity broken --count 8 --seed 42
vcb sheet rolls.png --input samples/sample-01.jpg --long-edge 300 --preset rolls/*.toml
```

`vcb presets` lists the preset files and their bends. Every rendering command and
`inspect` accept `--mode still|movie`, `--resolution match-input|native`,
`--long-edge <px>` (a match-input sensor at most that long, so the bends read at the
scale of the app's previews), `--jpeg superfine|fine|normal` (the quality the camera
writes, one of its own tables) and `--seed` to override the preset; `render-video` also takes `--max-dimension`, `--quality`, `--codec h264|prores`
and `--fps`. `vcb help <command>` lists the rest.

## Desktop app

`cargo run --release -p vcb_app -- samples/sample-01.jpg` opens the app (binary
`vcb-app`) with the sample photo in front of the camera; without a file, open an image
or a video with "Open…" or drop it on the window. Run it from the
repository root so it finds `cameras/` (or set `VCB_CAMERAS`) and the `presets/` list,
or build `target/Virtual Camera Bender.app` with `scripts/bundle-macos.sh`, which
carries both. The inspector holds every stage in signal order, in physical units:
scene, the IR-cut filter and the lens's lateral colour and centring, the sensor with
its temperature, substrate bias, column and cluster defects and light leak, readout
with the JPEG quality, the transfer-clock and analog-front-end bends with the reset
gate and the serial link, the bus bend as a front panel, the master clock, the
processor overrides with its mosaic phase, the SDRAM's temperature, address pins and
data pins and the supply rail, under a signal-path strip that lights every bent stage. Dragging a control shows
a 720-pixel preview and releasing it renders the full frame; the camera keeps running
between renders until "Reset circuit". Videos get a scrubber, frame steps and play
through the preview camera, and "Export video…" renders a clip to H.264 or ProRes in
the background. A Randomize bar rolls a new camera or one family of bends at a chosen
severity, a die on every bend block rolls that block alone, and Back returns to the
preset before a roll. The gallery (G) shows every preset rendered on the image, and its
lab a batch of rolled cameras to apply, keep as preset files or discard. A Drift panel
sets the bender's hands on the knobs during a video, which play, the scrubber and the
export move as `vcb render-video` does. `docs/USER-GUIDE.md` explains every control and
the shortcuts.

### Development notes

The app's window can be saved as PNG without a display, a window or a logged-in
session: the real app runs offscreen and is drawn on the GPU (`vcb_app::offscreen`).

```sh
cargo run --release -p vcb_app --example screenshot -- shot.png samples/sample-01.jpg \
  --preset presets/a520-tourist.toml --block lens --scale 2
```

It waits for the full render (and the gallery's thumbnails) before it draws. Options
set the window's `--size` and `--scale`, scroll the inspector to a `--panel` or a
`--block`, open the `--gallery`, roll (`--band wrecked --seed 42` rolls a new camera
from a seed, `--roll camera|<family>|block:<name>` with a fresh one), `--reset` a block,
go `--back`, fill the gallery's lab (`--lab-roll all:42`, or a family) and `--keep`,
`--discard` or `--apply` a candidate by its number (keep into a scratch copy named with
`--presets`), choose a video's `--frame`, roll the bender's `--hands`, and rest the
`--pointer` at a point to show a tooltip; `--help` lists them.
`VCB_APP_SCREENSHOT=<png> cargo run --release -p vcb_app -- <file>` saves the real
window instead, which paints only while the display is on and the session unlocked.

## Cameras and presets

A camera file (`cameras/a520.toml`) describes the hardware in physical units: sensor
size, full well and conversion gain, the dyes' near-infrared response, the dark
current's temperature law and the substrate bias, pixel clock and blanking, AFE gain,
bandwidth, the output stage's swing and the serial registers' widths, ADC bits and
black level, the 74HC logic, the supply rail and its failure thresholds, the image
processor's colour matrix and black clamp, the frame-buffer SDRAM's organisation and
its cells' retention, and the measured JPEG tables. Every value carries
a confidence letter and a pointer to its source in `docs/research/a520-technical.md`.
A preset (`presets/*.toml`) names a camera, picks the readout mode, resolution and JPEG
quality and the processor's settings, and declares the bends patched into it: which
data lines feed the DIP bank, the capacitor and pot values, the inverter or divider,
the target pin; how far the IR-cut filter has slid, and the lateral colour and axis of
a reassembled lens; the light leaking into the body; the sensor's temperature,
substrate bias and damaged columns and photosites;
the reset gate's missed and weak pulses; the serial link's bit errors; the loads on the
rail; the replacement oscillator; the faulted address and data pins, the SDRAM's
temperature and whether the compressed buffer sits in the bent chip; and, for a video,
how the bender's hands move the knobs (`[drift]`). It reads like a schematic, and its
header says what is wired and why.

The presets, all of the A520 (`presets/a520-<name>.toml`):

| Preset | Bend | Look |
|---|---|---|
| `clean` | none | the unmodified camera |
| `hpf` | bus, bypass | high-pass contours, the reference bend |
| `div` | bus, divider | divider streaks |
| `inv` | bus, inverter | inverted, posterised colour |
| `full-spectrum` | IR-cut filter removed | the washed full-spectrum photograph: cream clouds, teal water, pale vegetation |
| `chlorophyll` | IR-cut filter removed, low red gain | aerochrome-ish: deep sky and water, foliage glowing pink-white |
| `full-spectrum-hpf` | IR-cut filter removed and the HPF bus bend | the reference bend on a full-spectrum camera |
| `brownout` | rail, steady load and ripple | breathing bright bands, no failures |
| `sieve` | rail, load spikes | rows that die into solid colour, clustered |
| `dying-battery` | rail and frame buffer | lockout stripes, then the frame buffer's earlier content below the brownout |
| `loose-sync` | master clock, small detune, line lock | a held picture that shears and snaps back |
| `reclock-roll` | master clock, wide drift, narrow lock | tears and colour-phase bands that move between frames |
| `s9000-tear` | frame buffer, marginal contacts | torn bands and stale frames showing through |
| `mirror-bank` | frame buffer, one solid row pin | a crystalline repeated band (stills only) |
| `heat-gun` | sensor at 120 °C, scene auto-exposure | mottled shadows and hot crosses in daylight; on a dark, long exposure a glow in the readout corner |
| `substrate` | substrate bias 2 V below nominal, overexposed | highlights that bloom along their columns |
| `reset-drag` | reset gate, weak pulses and runs of missed ones | bright runs ending in black streaks, a solarised sky |
| `hot-reclock` | master clock as `loose-sync`, sensor as `heat-gun` | the loose-sync look on a hot, grainy sensor |
| `stuck-bit` | frame buffer, data pin d6 stuck high | posterised colour, black lifted |
| `hot-board` | sensor and frame buffer at 120 °C, scene auto-exposure | the heat gun's grain with a fifth of the samples' bits lost, in fine stripes |
| `serial-noise` | AFE serial link, one bit in a hundred flipped | a movie that flashes wrong gains, tints, green mazes and dropped frames; the still shows a green maze |
| `light-leak` | daylight leak from one edge, scene auto-exposure | a pink glow over a stopped-down scene |
| `open-body` | red plastic leak with the IR-cut filter removed, grey-world balance | a peach glow under a teal full-spectrum sky |
| `card-rot` | compressed buffer, marginal data pin d13 | the picture holds, then a shifted, green-tinted copy drifting dark; the raw clean |
| `strip-repeat` | compressed buffer, marginal address pin a11 | the picture holds, then bars, or strips of the last frame repeated; the raw clean |
| `cloud-solarizer` | bus, bypass, D11 to D10 through 10 nF | pastel lavender skies, an orange horizon, clean midtones |
| `dc42-solarize` | bus, D11 to D8 on one common bus through patch resistors | solarised rainbow skies, speckle |
| `ground-loop` | AFE, 50 Hz hum at the input | rolling interference bands along the readout lines |
| `carrier-clash` | AFE, square carrier near half the pixel clock, slow gain modulation | tilted colour moiré, pumping gain |
| `reset-ghost` | AFE, CDS reset sample ten pixels late | a dark embossed relief with negative trails |
| `a540-melt` | CCD vertical clocks, transfer loss and stalls | magenta drips away from the register, stalled stretches |
| `a530-warp` | CCD horizontal register glitches | sheared bands, the odd ones in false magenta |
| `zipper` | processor's mosaic phase one row off, auto white balance | a green-magenta maze at 1:1, a pale green sky over magenta water |
| `broken-panel` | CCD dead, hot and trapping columns, dead and hot clusters | dark and bright lines across the portrait frame, coloured specks; bold on thumbnails |
| `tourist` | Normal JPEG quality, a decentred lens with lateral colour | almost fine: soft blotches in the sky, colour fringes towards one side at 1:1 |

Every preset carries a one-line description, shown in the app's gallery and by
`vcb presets`. `hpf`, `div` and `inv` are tuned against photos of a real bent A520; the
others are tuned by eye, since no reference images exist for those bends
(`docs/research/milestone3-tuning-notes.md`, `docs/research/milestone4-tuning-notes.md`,
`docs/research/milestone5-tuning-notes.md`, `docs/research/stage22-tuning-notes.md`);
the seven from `cloud-solarizer` to `a530-warp` bring the JavaScript version's physics
presets into the chain, and the last three its Zipper Mosaic, Broken Panel and, in
spirit, its tourist's compact.

## Repository layout

```
crates/vcb_core/   the simulation library: configuration, timing, stages, bus circuit,
                   image processor, JPEG model; no I/O
crates/vcb_io/     image decode and encode with EXIF orientation, ffmpeg video pipes
crates/vcb_cli/    the vcb command line
crates/vcb_app/    the vcb-app desktop app
cameras/           camera files
presets/           preset files
scripts/           validate-a520.sh, the A520 validation sheet
samples/           a sample photo
diagrams/          the A520 bend schematic
docs/              architecture, plan, engineering standards, post-stage policy,
                   research notes, the legacy JavaScript documentation
```

How the simulation is built, stage by stage, is in
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md); the plan and the roadmap are in
[docs/PLAN.md](docs/PLAN.md).

## Status

The Rust rewrite has its validated core, the command line and the desktop app
(milestones 1 and 2). Milestone 3 adds the optics, supply-rail, master-clock and
frame-buffer bends beside the bus, CCD-clock and analog-front-end bends, with ten
presets, tested by the user and tagged `v0.3.0`. Milestone 4 adds the sensor,
reset-gate, frame-buffer data-pin and retention, serial-link and light-leak bends and
the compressed JPEG buffer in the bent SDRAM, with eleven presets. Milestone 5 adds the
app's preset gallery and seven presets after the legacy gallery's physics presets.
Stage 22 adds a preset's JPEG quality, the processor's mosaic phase, the lens's lateral
colour with a decentred element and CCD column and cluster defects, with their controls
and three presets. Milestone 6 adds the roller of random presets: `vcb roll`, the app's
Randomize bar, dice and the gallery's lab, and the bender's hands on the knobs during a
video (`[drift]`), in the core, the command line and the app, with the feel of its rolls
and of the hands tuned by eye on photographs and clips
(`docs/research/milestone6-tuning-notes.md`).
A GPU path and more cameras are later milestones.

## Legacy version

The earlier JavaScript version, a browser editor with stylised effect modules, is
tagged `v0.1.0-js` and lives on the `legacy-js` branch. Its README is kept in
`docs/legacy/README-js.md`. Its presets do not carry over; ten of them have counterparts
made with the chain's bends (`docs/research/legacy-presets-audit.md`).

## Licence

MIT; see [LICENSE](LICENSE).
