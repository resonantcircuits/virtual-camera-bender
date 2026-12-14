# Architecture

## 1. Purpose

Virtual Camera Bender simulates a circuit-bent early-2000s CCD compact camera, first
the Canon PowerShot A520 with the bend documented on its ADC data bus: a DIP bank of
data lines, a coupling capacitor, a potentiometer, a 74HC00 inverter or 74HC74 divider,
and a selector driving the result back onto one line. An input photo or video frame is
the light in front of the lens; it leaves as the JPEG the camera would have written.

"Physically based" means every stage models its hardware in bench quantities:
electrons, volts, bus words, ohms, microfarads, hertz. Glitches emerge from those
models; none is painted on. Three principles hold. The core is sans-I/O and
deterministic: `vcb_core` reads no files, clocks or entropy, and the same input,
preset, seed and frame index give the same bytes. Physical quantities carry their unit
in the field name (`pot_kohm`, `cap_uf`); ratios are named for what they are (`cte`).
Colour comes from the signal chain (white balance, colour matrix and clipping acting on
whatever the bends did to the raw data), never from a lookup table or palette.

## 2. Crates and boundaries

```
  vcb_cli   binary `vcb`: clap, anyhow, mimalloc, tracing-subscriber
  vcb_app   binary `vcb-app`: eframe (egui, wgpu), rfd, anyhow, mimalloc
    |   \
    |    v
    |   vcb_io    image, kamadak-exif, serde_json; runs ffmpeg and ffprobe
    |    |
    v    v
  vcb_core  rayon, tracing; serde behind the `serde` feature
```

`vcb_core` holds configuration, timing, the stages, the circuit solver, the image
processor, the codec model, the roller of random presets (section 10) and the hands
that move a preset's knobs during a video (section 11); it takes a linear-light `Scene`, returns an 8-bit sRGB
`Frame`, and emits only `tracing` events. `vcb_io` owns every file and process: JPEG
and PNG with EXIF orientation, raw frames piped through `ffmpeg`. `vcb_cli` loads
camera and preset files, builds a `Simulator` and connects readers to writers. Both
binaries depend on `vcb_core` and `vcb_io`, and neither on the other.

`vcb_app` is the desktop instrument: the camera's front panels in physical units
around a viewport. The UI thread never renders; a render worker thread owns two
running simulators, one for reduced previews while a control is dragged and one for
full renders on release, and drains its queue to the newest job, so the latest
change wins and stale replies are dropped. A new preset or scene size reaches a
running simulator through `Simulator::set_preset` and `set_scene_size`, so the
camera's analog memory carries from one render to the next. Every job carries its
frame's time into the video (0 for a still), and the worker calls
`Simulator::drift_to` with it before the frame, so play, the scrubber and a paused
frame's previews hold the knobs where `vcb render-video` holds them (section 11); the
reply says where they were held, which the drift panel lists. The gallery's
thumbnails wait in a background lane behind every render, each frame 0 of a fresh
simulator, keyed by the preset file or, for the lab's rolled candidates, by the
candidate, a preset that exists only in memory. The lab is a mode of the gallery
overlay: a batch of new cameras rolled through `vcb_app::roll`, the one module that
turns a roll request into a preset, so applying a candidate is a roll (Back returns
to the preset before) and keeping one writes an ordinary preset file under its rolled
name, never over another file. A video export runs on its own thread through
`export::Take`, a simulator from power-on whose knobs move frame by frame at
`index / fps`, the loop of `vcb render-video`.

## 3. The signal chain

`Simulator::frame` runs the stages in order on buffers allocated once. Each stage
module has a `Params` struct resolved once from camera, preset and `Timing`, a `State`
where the hardware remembers across frames, and one public function per frame. The
power, capture and memory stages resolve to nothing without their preset section and
then pass their signal through untouched. The codec runs its direct round trip, unless
the memory section's `reaches_jpeg` puts the compressed buffer in the bent SDRAM: then
the frame is entropy-coded into its scan, the scan passes the SDRAM, and the decoder
reads it back. The module docs hold the formulas; this section states the contracts.

| Stage | Function | In → out | Parameters | State |
|---|---|---|---|---|
| Scene | `scene::prepare` | `Scene` → `Scene` (sensor size) | camera `[isp]` `[lens]` `[sensor] nir_response`; preset `[scene]` `[bend.optics]` | – (working planes only) |
| Sensor | `sensor::expose` | `Scene` → `Charge` (electrons) | camera `[sensor]` `[still]` `[movie]` `[isp]`; preset `[sensor]` `[isp]` `[bend.sensor]` `[bend.leak]` | – |
| Readout | `readout::read` | `Charge` → `Stream` (readout order) | camera clocking; preset `[bend.clocks]` | running faults |
| Power | `power::track` | the bend's current of the last frame → `Rail` (volts per line) | camera `[power]`; preset `[bend.rail]` | decoupling voltage, ripple phase, running spike |
| AFE | `afe::process` | `Stream`, `Rail` → `Analog` (volts) | camera `[sensor]` `[afe]` `[adc]` `[power]`; preset `[bend.afe]` `[bend.reset]` `[bend.serial]` | node, flicker, phases, lockout, floating diffusion, serial registers |
| ADC | `adc::convert` | `Analog` → `Codes` (words) | camera `[adc]` | – |
| Bus | `bus::bend` | `Codes` in place, reading `Rail` | preset `[bend.bus]`; camera `[adc]` `[logic]` `[power]` | capacitor and line voltages, diodes, gates, current per line |
| Capture | `capture::reframe` | `Codes` in place, reading `Rail` | preset `[bend.clock]`; camera `[still]` `[movie]` `[adc]` `[power]` | drift phases |
| ISP | `isp::clamp_black` | `Codes`, `Rail` → `Raw` | camera `[isp]` `[adc]` `[power]` | – |
| Memory | `memory::bend` | `Raw` in place | camera `[memory]`; preset `[bend.memory]` | SDRAM content, contacts, decaying cells |
| ISP | `isp::develop`, `isp::meter` | `Raw` → `Frame` | camera `[isp]` `[adc]` `[movie]`; preset `[isp]` | exposure and white-balance servos |
| Codec | `codec::encode` | `Frame` in place | camera `[jpeg]` `[still]` `[movie]`; preset `[readout] jpeg` | – |
| Codec and memory, with `reaches_jpeg` | `codec::encode_scan`, `memory::bend_scan`, `codec::decode_scan` | `Frame` → scan (`Vec<u8>`) in place → `Frame` | as both, camera `[memory] jpeg_base` | the scan's words in the SDRAM |

### Scene

The input is turned onto the landscape sensor if held in portrait, centre-cropped to
the sensor's aspect and resampled (area average down, linear up). Highlight
reconstruction inverts an assumed shoulder of the source camera, so clipped white
reaches `headroom` times reference white, with channel ratios kept and clipped channels
estimated from nearby unclipped highlights; it is a documented guess about lost data.
A cos⁴ falloff of `vignette_stops` dims the corners; the inverse colour matrix and
daylight gains move the scene into sensor primaries, clipping negative responses.

With `[bend.optics]` the IR-cut filter has slid off the top `ir_cut_pulled_frac` of
the sensor (the DSC-V1's magnet bypass), and the photosites there collect near
infrared through all three dyes. An RGB photo records none, so the scene's NIR is
estimated, a documented guess like highlight reconstruction: a weighted sum of the
linear scene (`nir_weights`, red-heavy, so a clear sky stays dark), raised on green
foliage by `foliage_nir` (the Wood effect, an assumption about the scene and off by
default) and scaled by `nir_scale`. The NIR image is defocused over `[lens]
nir_defocus_frac` of the width, since the lens focuses the visible, gated by the
filter's out-of-focus shadow (`filter_edge_blur_frac` of the height wide) and added
to each channel through `[sensor] nir_response`. Nothing downstream knows about it:
scene auto-exposure meters the sum and takes the extra light back, daylight white
balance turns it pink and grey world fights the cast, so the full-spectrum look
comes out of the chain. Real NIR data, a fourth scene plane, would replace the
estimate at the same point. The step has neither memory nor randomness.

The lens images the colours at slightly different magnifications: lateral colour.
`[lens] lateral_ca_frac = [red, blue]` is the radial shift of the red and blue images
against green at the corner of the frame, as a fraction of the half diagonal,
positive outward: the figure a lens test gives in per cent of the centre-to-corner
distance. After the colour conversion, on the sensor's primaries, the red and blue
planes are scaled about the optical axis by `1 + frac`, rows then columns through a
normalised six-tap Lanczos window, so a sub-pixel shift stays sharp, a shift of zero
skips the step and the bytes are a lens's without it, and the fraction holds at every
sensor size. The A520's figure is unmeasured: Imaging Resource found "only very faint
coloration" in the corners of the wide-angle frame and none at the other focal lengths,
under a pixel at the corner, so the camera file keeps 0 (PROVISIONAL). With
`[bend.optics]` a lens opened and reassembled badly replaces the figure
(`lateral_ca_frac`, a missing or swapped element leaving several times the factory
residual) and moves the optical axis `decentre_frac = [x, y]` half widths and heights
off the frame's centre, an element seated off its axis: the shift grows from the axis,
so the fringes widen towards the far side and the centre's dot moves too, the uniform
lateral colour of a decentred element, and the vignetting centres on the axis. The
near-infrared image takes red's magnification, the nearest band; it is defocused over
several times any such shift. The filter's default in the section is removed, so a
preset that bends only the lens sets `ir_cut_pulled_frac = 0`. The step has neither
memory nor randomness.

### Sensor

An interline CCD with an RGGB mosaic. Exposure is physical: at `nominal_exposure_s`
reference white fills `white_fraction` of `full_well_e`, and the collected charge
scales with `exposure_s / nominal_exposure_s`, so a longer exposure brightens the
frame until the well, and then the ADC, clips. The exposure time is the preset's
`[sensor] exposure_s`, else the readout mode's camera value; the movie readout's
electronic shutter integrates at most one frame period. Dark charge is
`dark_e_per_s` times the exposure time. Non-uniformity and hot photosites hash the
camera's `unit_seed`: they belong to the unit, not the preset. Shot noise is Gaussian
with the charge's variance. An overflow drain absorbs `antibloom_ratio` full wells;
the rest spills along the column. Movie mode's electronic shutter adds smear from
`smear_db` (V/10 definition), one constant streak per column; it scales with the
light and the readout time, not the exposure, so relative to the signal it grows as
the exposure shortens. The readout time is at most the processor's frame period, since
the sensor reads until VD.

Auto-exposure scales the light on top of the set exposure. With `ae_mode = "scene"`
each frame is scaled, within two stops and without lag, so the mean luminance of the
scene integrated for the set exposure lands on `ae_target`; with `"servo"` the image
processor's exposure servo sets the scale from the previous frame (see ISP), and the
first frame after a reset is metered on the scene. Either compensates a changed
exposure time within its two stops, as the aperture would; with `"fixed"` the time
alone sets the brightness. The image processor normalises by the code of reference
white at the nominal exposure.

With `[bend.sensor]` the CCD runs at `temperature_c` on a substrate bias of
`substrate_v`, by default the camera's `reference_temp_c` and `substrate_v`, where
every factor is exactly 1 and the charge is the unbent camera's. Heat raises the dark
current by the Arrhenius rule, doubling every `dark_doubling_c`; its spread over the
photosites (`dark_nonuniformity` of each site's dark charge) and the hot photosites
rise with it, while `dsnu_e` stays the readout chain's fixed offset. The read noise,
which the AFE adds, rises by `read_noise_per_c` per degree. The output amplifier glows
from the corner the readout samples first, `amp_glow_e_per_s` times the dark current's
rise above the reference, falling off over `amp_glow_radius_frac` of the width. The
optical-black photosites share the temperature, so the processor's clamp removes the
mean dark and the heat shows as grain, hot crosses after the demosaic, the glow and
clipping. The bias moves the overflow drain's barrier: above nominal the well shrinks
by `full_well_frac_per_v` per volt while the drain takes the excess, so highlights clip
flat; below it the well deepens and the drain's capacity falls to nothing
`drain_loss_v` below nominal, so highlights bloom along their columns, and more than a
volt below nominal the movie shutter, which pulses the substrate, clears less and the
smear grows. Reference white's charge stays on the nominal well, so metering is
unchanged. The section keeps no state.

With `[bend.leak]` light enters the body behind the lens, past the aperture, the
shutter and the IR-cut filter, and falls on the sensor from one `edge` of its
landscape orientation as a soft glow, `radiance * e^(-d / spread_frac)` at the
distance `d` from the edge as a fraction of the sensor's extent across it (a diffuse
opening; PROVISIONAL shape). Its `colour` takes the scene's path into the sensor's
primaries, through the camera's matrix and the inverse daylight gains, and its near
infrared, `radiance * nir`, adds to each channel through `[sensor] nir_response`, so a
daylight leak develops pink under the daylight balance as the full-spectrum camera
does. The charge grows with the exposure time but not with auto-exposure's scale,
which stands for the aperture the leak bypasses, and joins the scene's photo-charge
before the non-uniformity, dark charge, shot noise, well and drain, so a bright leak
clips, blooms and smears like scene light. In movie mode it smears with the scene; in
still mode the mechanical shutter blocks the scene during the transfer but not the
leak, whose column means alone smear (about 1 % of them on the A520). Scene
auto-exposure meters through the sensor and so sees the leak: with its mean charge `l`
in the units of the scene's metered luminance `s`, the scale becomes
`(target - l) / s`, within the two stops, and two stops under wherever the leak alone
reaches the target. The masked photosites stay dark, so the black clamp leaves the
leak in the image. The leak keeps no state and draws no randomness.

With the defect densities of `[bend.sensor]` the array is damaged; a clean A520 has
its factory defects concealed, so the camera's nominal is none. Each density counts
defects per megapixel of the native sensor. A blocked vertical register
(`dead_columns_per_mpix`) passes no packet from beyond its defect, so the column is
dark from the defect to the edge away from the horizontal register, whatever the light;
a leaking register site (`hot_columns_per_mpix`) adds 2 % to 50 % of a full well to
every packet that crosses it, a dark current that follows the temperature, so the
column is bright from the defect to that edge; a trap (`trap_columns_per_mpix`,
`trap_capacity_e`, default 500 electrons) takes up to its capacity of every packet
crossing it and releases a fraction of what it holds into each, over 20 to 200 native
lines, so beyond it the column darkens where the signal lies below the capacity, is
hardly touched far above it, and trails behind bright runs; a cluster
(`dead_clusters_per_mpix`, `hot_clusters_per_mpix`) is a few adjacent photosites that
collect nothing, or a dark charge of a tenth of a well to two wells at the nominal
exposure, growing with the exposure and the heat (strengths PROVISIONAL). The
register defects act on the packets as they leave, after the well, the bloom and the
smear; the demosaic turns a one-column defect into a coloured pair. The defects are the
unit's: hashed from the camera's `unit_seed`, column by native column and per 32 by 32
native square for the clusters, each kind with its own salt, so they stay put through
frames, seeds and other sections, and a higher density keeps a lower one's defects.
The virtual sensor shows each at full strength at the photosite or column that holds
the native one's centre, so a 300 px render shows the native render's defects, larger;
the hot photosites, hashed per virtual photosite, thin out instead. The section keeps
no state.

### Readout

Each line carries `ob_cols` optical-black samples, then the active ones; blanking is
not stored, its length rides in the `Layout`. Movie mode reads one row pair in every
`line_skip` pairs. Transfer inefficiency defers charge into the rows behind a packet:

> a packet that crosses `N` native transfers keeps `cte^N`; the rest trails over the
> register rows behind it, each row taking `q = 1 / (1 + N (1 - cte) / cte)` of what is
> still deferred and passing `p = 1 - q` on.

The geometric tail matches the binomial trail to first order in `N (1 - cte)`. The trail
counts native rows, so its extent as a fraction of the frame is the same on every
virtual sensor: a virtual row stands for `native_height / sensor_height` native rows,
keeps the share of the deferred charge that stays within them in its own line, and
passes the rest on at the native pace. The rows alternate between the mosaic's two
rows, so the charge deferred by an odd number of rows, `1 / (1 + p)` of it, lands on
the other colour's sites and the rest on its own, at every size; each column keeps a
reservoir for each colour's rows. In movie mode only the kept rows' photodiodes are
transferred and the rows between the pairs travel as empty packets, which the
horizontal register sums into the next read line, as Sony's line-decimated readouts do
(their smear grows by the number of packets summed per output line). The trail
therefore keeps the still's extent in register rows and none of it is dumped; the
first row of each pair collects seven register rows' worth of it and the second one.
On a small movie sensor, whose row pairs each stand for many native pairs, a trail
shorter than a pair splits between the two rows otherwise than natively, its extent
still right within a line.

A trail tints as it smears. Charge moved from one mosaic row into the other is read
at the other colour's sites and developed with that colour's white-balance gain; the
daylight balance amplifies red by 2 and blue by 1.5 against green, and a neutral
scene gives the green sites the most charge, so the green charge carried into the red
and blue sites lifts them more than their charge carried into the green sites lowers
green. The clean camera, whose `cte` of 0.99999 is the interline datasheets' bound,
loses about 1.7 % of a packet over the 1704 transfers of its last rows; a flat bright
field then develops about 2 % red and 1 % blue excess and a slightly brighter
luminance in the rows far from the register (the bottom of a landscape still, the
right of the upright portrait sample), and any bright area far from the register, a
leak's glow included, carries the same tint. This is the transfer loss, not a defect:
with lossless transfer the frame is neutral to its edges at every size, still and
movie, and a `cte` of 0.999999 would show a tenth of the tint.

`[bend.clocks]` adds vertical stalls, double pulses and horizontal glitch bands at rates
per second; an odd slip swaps the Bayer phase, which develops as a colour swap.

### Power

One 3.3 V rail feeds the AFE, the bus drivers, the bend's 74HC chips and the
processor's inputs: an EMF behind the regulator's and battery's `source_ohm` with
`decoupling_uf` across it, holding `rail_v` at the camera's own `quiescent_ma`, so only
added current sags it. `[bend.rail]` adds a steady `load_ma`, load spikes of `spike_ma`
lasting `spike_ms` that arrive as a Poisson process at `spike_hz` (one transient load,
so an arrival during a spike extends it), ripple of `ripple_mv` at `ripple_hz` on the
EMF, and optionally a weaker `source_ohm`; the bus bend's own current, measured on
each line of the previous frame, loads the same line of this one. `power::track`
advances the RC in closed form between events and stores the voltage at the start
and end of every readout line, which the consumers take as linear within the line;
ripple faster than about half the line rate is therefore sampled, not resolved.
Without the section the rail holds `rail_v` to the bit and every consumer takes its
ideal path.

The consumers are thresholds and ratios, not dice. The AFE's reference and pedestal
follow the rail, so codes above black inflate by `rail_v / v` as it sags; below
`afe_uvlo_v` the AFE locks out and the bus holds its last word, optical black
included; when the rail returns, the AFE's black clamp restores the pedestal with a
time constant of `afe_restart_lines` native lines. The bus drivers, the gates' thresholds and the processor's latch
threshold scale with the rail, and below `logic_min_v` the 74HC chips float and
forget their state. A line that starts below `dsp_brownout_v` browns the processor
out for the rest of the frame (ISP). A reclocked oscillator follows the rail through
`ppm_per_v` (Capture).

### AFE

An AD9949-class front end, run in `f64` at `oversample` sub-steps per pixel period.
Correlated double sampling gives `conv_gain_uv_per_e`; a late reset sample (`cds_lag_px`,
`cds_mix`) echoes edges, `cds_lag_px` counting periods of the camera's own clock. On a
virtual sensor the late sample reads the colour of the mosaic the native lag reaches,
the same for an even lag and the other for an odd one, at the scaled distance along
the line, interpolated between that colour's samples, so a preview shows the native
echo downscaled. Read noise is white plus 1/f. An injected oscillator
(`[bend.afe] inject`: sine, square, saw, sample-and-hold) adds at the input, the PGA
applies `pga_gain_db`, optionally modulated by `gain_mod`; each oscillator has its own
`phase_skew` per line, so one carrier on both paths, at one frequency and skew, tilts
the input's and the gain's bands together. One pole of
`bandwidth_hz` with a slew limit drives the ADC. Blanking advances in closed form, so
oscillators roll on across lines and frames. The supply is the rail of the power
stage, read per sample; a line at the nominal rail takes the ideal path, which gives
the ideal supply's bytes. Bandwidth and slew rate are provisional.

With `[bend.reset]` the reset gate, which empties the CCD's floating diffusion before
each packet, misses runs of pulses (runs starting at `drop_hz` per second of readout,
lasting `hold_px` pixel periods on average) or clears only `reset_frac` of the
diffusion's charge. That charge is state, carried across pixels, blanking, lines and
frames. The CDS step reads the difference of the diffusion's level after the reset and
after the packet, each clipped at the output stage's swing `[afe] fd_swing_v`, so a
missed or weak reset cancels until the charge left behind uses up the swing; then
packets are lost and read black. A bright run therefore ends in black; under a weak
reset a run brighter than `reset_frac` of the swing per packet dims, and from
`reset_frac / (1 - reset_frac)` of it reads black, brighter light reading darker.
Optical black passes through the same diffusion, and the read noise is added after it.
With no drops and full resets the step is skipped.

The processor programs the chip over its three-wire serial link (SL, SCK, SDATA),
rewriting seven registers in every vertical blanking, before the frame's first line,
each write an 8-bit address and `serial_data_bits` of data: control (power-down and
output disable), the VGA gain (`vga_bits` codes of `vga_db_per_code` above
`vga_min_db`), the four `PxGA` pixel gains of the mosaic's R, Gr, Gb and B sites
(`pxga_bits` codes over 0 to `pxga_max_db`) and the clamp level (`clamp_bits` codes of
the converter's full width), with the camera's `pga_gain_db`, `pxga_gain_db` and
`pedestal_v` as their nominal contents (the addresses are PROVISIONAL). With
`[bend.serial]` every bit of every write flips with probability `bit_error`. A write
whose address survives lands its data, flips and all, truncated to the register's
width; one whose address flips lands on the register at the flipped address if it is
one of the seven, and is lost otherwise, and the register it was meant for keeps its
content, the last frame's, until a clean write. The registers are state, nominal at
power-on, and take effect at VD for the whole frame: the VGA gain replaces
`pga_gain_db`; each pixel gain multiplies the samples of its mosaic phase in the gain
step, the AFE knowing each sample's colour from its image row and column, and two
greens apart become a fine maze after the demosaic; the clamp level sets the
pedestal, which the processor's black clamp takes back within its range; a
power-down or output-disable bit tristates the outputs, so the bus holds the previous
frame's last word over the whole frame, optical black included, as under the lockout,
and the frame develops one flat code, black where the processor's clamp covers it. A
clean write restores the camera's exact value, not its register code's, so
`bit_error = 0` renders the camera's bytes; at 1 every address turns into one above
the seven and nothing is written. The timing core's registers are not modelled: a
write that would reach them is lost.

### ADC

`0 V` to `full_scale_v` maps to codes `0` to `2^bits - 1`, rounded and clipped, after a
third of a code of dither keyed to image position. Bit `k` drives line `Dk`.

### Bus bend

Each line is an ideal 0 V or `v_oh` driver behind `driver_r_ohm` (log-normal spread
hashed from `unit_seed`, so it belongs to the unit) and `bus_series_ohm`. The source
pins (`D2` to `D11`) join node S, directly or through `series_ohm`; `cap_uf` couples S
to node F; `pot_kohm` loads F to ground (`pot_node = "f"`, the high-pass reading and
default) or S, as the schematic draws it (`"s"`). The gate inputs on F leak
`input_leak_mohm` to half the supply and clamp F through protection diodes beyond
`clamp_diode_v` via `clamp_r_ohm`; with the pot on S, these diodes restore F's level.
The function is a wire, a 74HC00 inverter or a 74HC74 toggle with thresholds,
hysteresis, delays, setup time and `ff_fmax_hz`; at 15 MHz the divider skips
pixel-rate edges, and those skips, not chance, make its runs irregular. Node T joins
one pin (`D4` to `D11`) or ground; `common_bus`, or a pin in both banks, merges S and
T. Every tapped line, and the bend's wires S and T, carry `line_pf` to ground, and a
driver that changes its bit slews at `driver_slew_v_per_us` (a full swing must fit in
the camera's own pixel period; a reclocked sensor clock too fast for it gets a swing of
one period), so a line is still moving for part of each pixel period. The
processor latches each touched line's actual voltage at `latch_phase` against
`dsp_threshold_v` plus `dsp_noise_mv` of noise; untouched lines keep the ADC's bit. At
27 MHz a 15 pF line through 250 Ω has settled to within a millivolt at a latch phase of
0.75. Its charge flows partly through the coupling capacitor, which shifts the
capacitor's voltage by about `line_pf / cap_uf` of each step on S. An RC line only
moves between settled levels, so neither the capacitance nor an early latch raises a
bit whose settled level lies below the threshold. The drivers, the gates and the
latch threshold run from the rail; every level scales with it, and the network,
linear in its sources, keeps its tables by carrying its state over the rail ratio.
The bend records the mean current its high sources draw on each line, which loads
the rail on that line of the next frame.

Every capacitance becomes its backward-Euler companion and each diode a switch,
leaving a piecewise-linear network with three states (no diode, ground or supply
diodes conducting). The state is the voltage across every capacitance: the coupling
capacitor, then each merged node that carries line capacitance. `Params::resolve`
inverts each state's conductance matrix once. Every state variable is the voltage
across one capacitance, so the backward-Euler step's matrix is similar to a symmetric
one; replacing each of its eigenvalues `1 / (1 + σ dt)` by `e^(-σ dt)` makes a sub-step
the exact response to sources held over it, which line time constants of a few
nanoseconds against a 9 ns sub-step need. Every voltage is tabulated as linear in the
driver pattern, the gate level and the previous state. A pixel period whose gate output
and diode state hold, the rule, is evaluated in closed form from its start state:
node F at every sub-step (for the gates and the diodes), the latched pins and the end
state are each one product with the start state. A pixel in which the gate switches or
a diode changes runs sub-step by sub-step. Blanking runs in closed form on the slowest
mode once the lines have settled, split where a gate transition falls due or a diode
turns off; gates see no input crossings there.

### Capture

With `[bend.clock]` the timing generator and the AFE run from an oscillator at
`osc_mhz` (the LTC1799 mod) while the processor keeps the camera's crystal, generates
VD and latches the bus once per period of its own clock. Everything upstream has run
on the timing generator's clock, so `capture::reframe` replaces each word by the one
the bus carried at the processor's latch instant: the timing generator's position is
the integral of the frequency ratio since VD, which restarts it every frame; where it
is in blanking, or past its last line, the bus carries the black code, and latches
after the next VD are lost, so a slow generator never delivers its last lines. The
frequency wanders by up to `drift_ppm` (two incommensurate sines at `drift_hz`, their
phases seeded and running on across frames) and follows the rail by `ppm_per_v`. At
each of its line starts the processor resets its line counter to a timing-generator
line start that lies within `hd_lock_px` periods; this is a counter reset, not a loop
filter, so a phase that slips faster than the window is caught only as it wraps past.
Nothing corrects the Bayer phase: a word latched an odd number of periods or lines
away develops in another channel, as colour-phase static. A free-running detune
shears the picture by `(ratio - 1)` of a line per line and tears it with blanking
where it wraps; a steady oscillator draws the same tears in every frame, and the
drift moves them. At match-input the capture runs on the camera's native line and
clock and is sampled onto the virtual grid, so a preview shows the native look
downscaled. A steady oscillator at the nominal frequency leaves every word in place.

### ISP

`clamp_black` reads `dsp_bits` lines from `dsp_lsb` (on the A520 `D11` to `D2`, a
10-bit raw) and follows each line's optical-black mean with the DSP's clamp loop, in
readout order from the first line's measurement:

> `b[n] = b[n-1] + (1 - e^(-1/4)) (ob[n] - b[n-1])`

so a bend that disturbs the optical-black columns shifts black for a few lines. The
loop corrects only within `[isp] clamp_range` codes of the nominal black, so a line
whose optical black holds a picture word, as from a locked-out AFE, keeps its colour.
The processor's capture runs from the rail: a line that starts below `[power]
dsp_brownout_v` browns it out, and it captures nothing more of the frame, which leaves
that line and every later one as zero rows (`Raw::dropped_from`); the next frame is
captured afresh.

After the frame buffer (Memory, below), `develop` normalises by `white_code` (derived from the analog chain), white-balances the
mosaic, clipping where the least-amplified channel saturates, demosaics (Malvar or
bilinear), applies the colour matrix, bins movie frames, applies tone curve and sRGB
through one table, then noise reduction and an unsharp mask on `Y'CbCr`, radii as
fractions of the frame width. The matrix is a stand-in (dcraw's S60).

A preset's `[isp] cfa_phase = [dx, dy]`, each 0 or 1, shifts the processor's idea of
the mosaic against the sensor's: it takes the site at `(x, y)` for the colour the
sensor has at `(x + dx, y + dy)`, a start-of-line or start-of-frame count off by one,
or the wrong sensor table in the firmware. Every step that reads a site's colour, the
white balance's gains, the demosaic, grey world and the servos' channel means, takes it
from there; the black clamp, one level per line, the normalisation and the saturation
clip treat every site alike, and the sensor and the AFE's pixel gains keep the true
mosaic. `[1, 0]` and `[0, 1]` develop the greens as red and blue, a maze along every
edge under a magenta cast at the daylight gains; `[1, 1]` swaps red and blue with the
wrong gain on each, so neutrals turn warm. The metering measures what the processor
believes: grey world and the white-balance servo take the cast of `[1, 0]` back to grey
and keep the maze, the exposure servo weighs the believed channel means, and scene
auto-exposure weighs the prepared scene's channels as those means would, each true
channel by the weights of the colours its sites are taken for, so the servo's first step
after a scene-metered frame stays put.

`meter` runs the servos after each frame on the bent raw, as DIGIC meters the data it
receives. With `ae_mode = "servo"` the next frame's exposure scale moves towards
`scale * ae_target / luminance`, the luminance being the raw's channel means through
this frame's white balance and colour matrix; with `wb = "servo"` the red and blue
gains move towards the frame's grey-world gains. Each approaches its goal in stops with
the time constant `ae_tau_s` or `wb_tau_s` of camera time: a frame corrects
`1 - e^(-frame_period_s / tau_s)` of the remaining error. After a reset the first frame
uses the scene-metered exposure and the daylight gains, so a still with servos equals
one with `ae_mode = "scene"` and daylight white balance. A servo that is turned off
forgets its value at once.

### Memory

Between `clamp_black` and `develop`, with `[bend.memory]`, the clamped raw passes
through the processor's frame-buffer SDRAM: written as the lines arrive, in readout
order, one sample per word at `raw_base + y * cols + x`, and read back a frame period
later. The controller splits the linear address row-bank-column (`column_bits`,
`bank_bits`, `row_bits`; a modelling choice, DIGIC's is undocumented), and the SDRAM
takes row and column on the same pins, so pin `a_p` carries column bit `p` in one
phase and a row bit in the other, and one faulted pin corrupts two bits. A pin stuck
`low` or `high`, or two pins `bridge`d to their OR, fold the frame onto itself in
exact powers of two: where sites share a word the later write wins, and an odd row
offset moves the copy onto the other Bayer row phase. A marginal contact (`on_frac`,
`switch_hz`) is a random telegraph process in camera time, sampled exactly at each
line's write and again at its read; where it changed in between, the read finds what
the write did not put there: an earlier frame, another row, or the SDRAM's power-on
content (random codes hashed from the unit seed). Rows the processor did not capture
after a brownout are not written, so they read what the SDRAM held. Without the
section the raw passes untouched and a brownout leaves black rows.

The data pins, `[[bend.memory.data_faults]]` on `d0` to `d(data_pins - 1)` with the
address faults' kinds and contacts, act on the bits of the stored word. A word holds
the clamped sample as the integer the DMA wrote, `round(v + b)` with the writing row's
black level `b`, in its low `dsp_bits` (the packed layout is not modelled), so on the
A520 the pins `d10` to `d15` carry no sample bit and their faults are accepted and
inert. A fault acts at the write, so the stored word takes the faulted bit, and again
at the read through the contact as it then is. The black clamp has run before the
store, so a stuck bit shifts black with the signal: `d6` high lifts the A520's black
of 31 codes to 95 and leaves every 128 codes only their upper 64, a posterisation;
`d9` high puts every sample in the top half; `d9` low folds the highlights down by 512
codes. A marginal data contact, sampled per line at the write and the read as an
address contact is, leaves its corrupted bit in the word until the next write, so a
stale word read back clean still shows it.

The SDRAM's `temperature_c`, by default the camera's `reference_temp_c`, sets its
cells' retention, `τ = retention_s * 2^(-(T - T_0) / retention_halving_c) *
e^(retention_spread * N)`, with `N` a unit normal hashed from the word's address, the
bit and the unit seed: the chip's own map of weak cells. A cell with `τ` below the
refresh period `refresh_ms` loses its charge before every refresh, which latches what
it finds, so at every read it holds its leakage state whatever and whenever the write
was; true cells, of even SDRAM rows, fall to 0 and anti cells, of odd rows, rise to 1
(PROVISIONAL). A cell with `τ` above the refresh period is refreshed in time and never
decays. The stage keeps, per word of its store, the masks of the bits that fall and
rise at the current temperature, computed when the temperature or the store's span
changes, and every word read, stale words included, passes them before the read's
data faults act. At the reference temperature no cell of the A520's chip reaches the
refresh period, so the default renders the camera's bytes; a native still loses a bit
on about 30 sites at 100 °C, 0.3 % of them at 110 °C, a fifth at 120 °C and 95 % at
130 °C, single bright and dark sites in stripes that follow the SDRAM rows (0.9 of a
readout line), coloured crosses after the demosaic.

The compressed frame can pass the same chip. The processor keeps the codec's scan in
memory until the card writer takes it, and whether that memory is the bent chip is the
memory map's doing, unknown for the A520; the Fujifilm S9000's documented bend produced
readable files with torn raws, so its compressed buffer was out of the faults' reach.
`[bend.memory] reaches_jpeg` decides it (default `false`, PROVISIONAL), so the memory
presets of milestone 3 and stage 19 keep their looks and goldens. While it is set,
`memory::bend_scan` writes the scan at `[memory] jpeg_base` (PROVISIONAL 2^22 words, just
above the native still raw's 3,871,488, moved with the row bits at other geometries),
two bytes a word, the low byte first (PROVISIONAL), in bursts of one readout line's
worth of words after the frame's development, and reads it back in the same bursts a
frame period later, through the same address and data faults, marginal contacts and
cells as the raw. A burst's write shares its instant with the raw's read of the same
readout line, and its read with the next frame's, so the contacts run one path through
both buffers and the raw's samples do not depend on the switch. The scan fills the
word, so all 16 data pins carry its bits (a fault on `d_n` acts on bit `n mod 8` of
every other byte), `d10` to `d15` included, and the cells of all 16 bits decay. Which
addresses a fault reaches is the memory map's: at native still size `a11`, row bit 22,
lies above the raw, so a fault on it folds the scan down onto the raw's first words and
leaves the raw alone; the movie raw ends below 2^19, so `a9` to `a11` reach only the
scan; a pin within the scan's length folds the scan onto itself. A marginal contact is
sampled per burst, so a closure during the scan corrupts a whole burst, a thousand
bits or so of a data pin, not one: a fault that sets bits turns a stuffed zero byte into
a marker within a few hundred bytes and greys the rest at once, and one that clears
bits never makes a marker, so the decoder runs out of step, shifted and tinted, to the
end. Where `a11` changes between a burst's write and its read, the read finds this
frame's raw, codes read as compressed bytes (the decoder's DC runs off into bars), or
what the words held before: in a running camera the last frame's scan at the same
offset, strips of the picture repeated, and in the first frame from power-on the
SDRAM's random power-up content, which greys the rest. `Simulator::scan_len` reports
the length of the last frame's scan while the path runs.

### Codec

Encode and decode in place: BT.601 `Y'CbCr`, 4:2:2 subsampling, 8 by 8 DCT,
`round(F / Q)` to integer coefficients with the measured Canon tables at the mode's
quality, then dequantisation, inverse DCT and chroma upsampling (repetition or
libjpeg's triangle filter). A preset's `[readout] jpeg` picks another of the camera's
tables (`superfine`, `fine`, `normal`) in either mode, as the camera's menu does; an
unknown name fails to parse, naming the three. The same parameters drive the scan's path
below, so the override reaches the compressed buffer too: the scan of the tests'
gradient scene shrinks fivefold from superfine to normal.

Between the quantiser and the decoder lies the scan, the file's bytes after its
headers. The entropy coder (`codec::encode_scan`) is baseline sequential Huffman coding
through the standard's Annex K.3 tables (PROVISIONAL: the A520's own tables were not
read from its files; the sample on file and most compacts of the time use these). It
codes the MCUs in raster order, for 4:2:2 two luma blocks then Cb and Cr: each block's
DC as the difference to the component's previous block, in a size category with its
extra bits, and its ACs in zigzag order as (run, size) symbols with extra bits, an
end-of-block and runs of sixteen zeros; a `0xFF` byte is followed by a stuffed `0x00`,
and the last byte is padded with ones. With `[jpeg] restart_interval` MCUs (PROVISIONAL
0: Canon's files are believed to carry no restart markers) an `RSTm` marker follows
every interval but the last, and the DC predictions restart at zero. The coding is
exact, so `encode_scan` followed by `decode_scan` gives the frame of `codec::encode`
byte for byte, and the simulator takes that path only while `[bend.memory]
reaches_jpeg` puts the scan in the bent SDRAM, where `memory::bend_scan` acts on it
between the two (Memory); otherwise `encode` skips the coding.

`decode_scan` reads a damaged scan as libjpeg (6b and turbo) does, since that is what a
bender's file viewer shows. A corrupted bit mis-decodes a code, and the decoder runs on
out of step: wrong sizes and runs, blocks that end early or late, MCUs shifted along
the rows, and DC differences that accumulate wrongly, tinting and shading everything
after the fault. A bit pattern that is no code reads as symbol 0 (a zero DC difference,
an end of block) and consumes the bits libjpeg examined; a run past a block's last
coefficient ends the block. `0xFF` followed by anything but `0x00` is a marker, and the
end of the data reads as one: the decoder finishes the MCU in progress from zero bits
and greys every later MCU (all coefficients zero, 128 in each channel) up to the next
restart. At each restart it drops the bits it holds, resets the DC predictions and
resynchronises as `jpeg_resync_to_restart` does, leaving an `RST` one or two numbers
ahead unread (the intervals until it comes due decode grey), skipping one behind, and
taking one further away for the expected one; so damage inside an interval ends at the
next marker, unless it forms a marker other than `RST`, which greys the rest. Without
restart markers nothing resynchronises. The decoded blocks go through the dequantiser,
the inverse DCT and the upsampling of the direct path, and the frame keeps its size.

Not modelled: the file's headers (SOI, DQT, SOF0, DHT, DRI, SOS, EOI), which the model
assumes intact; progressive, hierarchical and lossless modes, arithmetic coding and
tables optimised per image; and libjpeg's range limit after the inverse DCT, which
wraps a sample far out of range around where the model clips the RGB bytes, so where a
damaged scan's DC runs far off, the model shows flat black or white where libjpeg
would wrap some samples back into range.

### Post

None exists. A post module needs an entry in `docs/POST-STAGE.md` arguing why no stage
can produce its look; it takes only the camera's 8-bit frame and never makes colour.

## 4. Time and resolution

`Timing::derive` fixes the clocks. A line is `ob_cols + cols + hblank_px` pixel periods,
a frame `rows_read + vblank_lines` lines; `rows_read` keeps one row pair in every
`line_skip` pairs. Orientation `auto` holds the camera in portrait when the input is
taller than wide: the scene is swapped onto the landscape sensor, the output back.

The camera has two clocks, which are one until a preset reclocks it. The processor's
crystal clocks its latch on the bus, `dsp_pixel_period_s`, and generates VD, so the
frame period `frame_period_s` is always the processor's. The timing generator's clock
drives the CCD's transfer, the AFE, the ADC and the bus drivers: `pixel_period_s`,
which is `dsp_pixel_period_s / clock_ratio`, and `line_period_s`; `clock_ratio` is 1,
or with `[bend.clock]` the oscillator's `osc_mhz` over the readout mode's nominal
pixel clock. VD restarts the timing generator, which reads until the next VD and
loses what it has not read by then. On the sensor's clock run the readout and its
fault rates, the AFE's sub-steps and blanking, the ADC, the bus bend's circuit, the
supply rail's samples per readout line and the frame buffer's writes; on the
processor's run the capture's latches, the black clamp and brownout, the frame
buffer's read a frame period after the write, the servos and the movie shutter's
longest exposure; the smear's readout time, on the sensor's clock, stops at VD.
Oscillators (the AFE's injection and gain modulation, the flicker corner, the rail's
ripple and spikes, the reclock's drift, the marginal memory contacts) run in real
time within the readout and advance over the processor's frame period, VD to VD,
from one frame to the next. A new oscillator therefore keeps the frame period and the
geometry of a running simulator. The table in `Timing`'s documentation assigns every
consumer its clock.

At `native` resolution the sensor size, the processor's pixel clock, optical black and
blanking are the camera's. At `match-input` the sensor takes the oriented input size rounded down to
even, and the native active-line time and frame period stay fixed: the pixel period is
the native active-line time over `cols`. Optical black scales with the width (at least
eight columns, or the native count if smaller), vertical blanking with the rows;
horizontal blanking absorbs the rest of the native line, the pixel period trimmed by at
most half a period per line to hold whole periods. Where fewer than eight blanking
periods would remain, as for inputs with more rows than the native readout, blanking
stays at eight and the frame period grows. Still output is `cols` by `rows_read`; movie
output is `cols / h_bin` by `rows_read` at match-input, the camera's movie size at native.

`[readout] long_edge` (16 to 8192 pixels, match-input only; an error with `native`,
whose sensor is the camera's) limits the match-input sensor: the oriented input's
aspect fitted into that many pixels on its long side, the short side rounded to the
nearest pixel, both then down to even. It is a limit, never an enlargement, so an
input within it keeps its size and renders the same bytes as without it. The scene
stage area-averages the input onto the smaller sensor as it does onto the native one,
and everything downstream, the ISP and the JPEG included, runs at the limited size,
under the same rules as any match-input sensor: native active-line time and frame
period, optical black and blanking scaled. A render at a long edge is therefore the
match-input render of the input reduced to that size; with the reduction the scene
stage makes, byte for byte. The point is scale: the bends' structures (a bus bend's
contours, an oscillator's bands, a stall, a glitch band) are sized in sensor pixels
and line periods, so on a small sensor they cover more of the frame, as on the app's
previews, which reduce the scene to 720 pixels. The limit lets a still be rendered in
full at that scale; the camera's own 4 MP sensor stays the `native` resolution.
`same_geometry` ignores the limit and compares the sensor it leaves, so a new long
edge rebuilds a running simulator exactly when the sensor's size changes. The app's
preview path keeps the limit: previews still reduce to 720 pixels, and a preset whose
long edge is no longer renders a full frame of preview size, which the app shows at
once instead of a preview.

Constants shorter than a line (AFE bandwidth and slew, gate delays, minimum pulse,
setup time, `1 / ff_fmax_hz`, the bus drivers' slew) describe the hardware in seconds at
the native clock and are multiplied by `Timing::resolution_scale`, `dsp_pixel_period_s /
native_pixel_period_s`, keeping their length in pixels at every resolution while a
reclocked timing generator leaves them fixed in seconds, so a slower oscillator settles
more per pixel; so is the bus line capacitance, which keeps the lines' time constants in
pixels; the latch phase is a fraction of the pixel period. Oscillators, the flicker
corner and fault rates are used as given, since line time and frame period are native;
from frame to frame they advance over the processor's frame period, VD to VD. Fault
durations are native lines scaled to the virtual rows, CTE counts native transfers and
its trail native rows, keeping its extent and its split between the mosaic's rows
(see Readout), and ISP radii are fractions of the width.

The milestone 3 bends follow the same rule. The rail's source impedance, decoupling,
spikes and ripple, the oscillator's detune, drift and supply sensitivity, and the
memory contacts' switching are physical and used as given, so a dip or a wander
covers the same fraction of the frame at every resolution. The NIR's defocus and the
filter's shadow are fractions of the frame. The capture runs on the native line and
clock and samples the result onto the virtual grid, since a match-input line is
mostly blanking and would tear differently at every size; `hd_lock_px` counts native
periods. The memory faults' address weights scale with the virtual pitch and rows and
round to powers of two, so a fold keeps its fraction of the frame, exactly where the
size ratios are powers of two. Of the milestone 4 bends, the reset gate's `drop_hz` is
a rate in camera time and its `hold_px` counts periods of the camera's own pixel clock
at every resolution, so a missed run covers the same share of a line in a match-input
preview as at native; the AFE's `cds_lag_px` counts the same periods, and its echo
keeps the mosaic colour of the native lag (see AFE); the amplifier glow's radius is a
fraction of the width.

The stage 19 bends carry no sub-line constants. The data faults act on the bits of
a sample and the cells on the bits of a word, so a frame at any size takes the same
stuck bits and loses the same fraction of its sites to the heat; the true and anti
cells follow the scaled row bit 0, so their stripes span the same fraction of the
frame as natively. The serial link writes once a frame, in the vertical blanking,
and its registers hold for the whole frame, so neither clock nor size enters it; its
draws depend on the frame index alone. The leak's `spread_frac` is a fraction of the
sensor's width or height at the virtual size, so a match-input render shows the native
glow downscaled, and its charge scales with the exposure time as the scene's does.

Of the stage 22 models, the lateral colour is a fraction of the half diagonal and the
decentring a fraction of the half width and height, so a match-input render shows the
native fringes downscaled. The sensor's defects are the native sensor's, at the same
fractions of the frame at every size and one photosite or column wide on the virtual
sensor, so a small sensor shows the native render's defects larger, as it shows the
bends' structures; a trap's release time counts native lines, `native_height /
sensor_height` of them per virtual row, so its trail keeps its share of the frame. The
mosaic phase and the JPEG quality carry no size.

## 5. Determinism and randomness

All randomness lives in `noise`. Each stage seeds itself with
`stage_seed(preset.seed, salt("<stage>"))`, so stages never share a stream. Spatial
values are pure hashes of `(x, y, salt, seed)`. Temporal noise hashes with the seed
mixed with the frame index (shot noise, ADC dither, clock faults) or draws from a
`Pcg32` seeded with stage seed and frame index, in readout order (read and latch
noise). The fixed pattern (non-uniformity, hot photosites, the spread of the bus
drivers) uses the camera's `unit_seed`, so `--seed` leaves it alone. Parallel passes
reduce per-row results in a fixed order, so thread count never changes a byte.

The milestone 3 stages follow the pattern. `power` draws the rail's spike arrivals
from a `Pcg32` seeded with its stage seed and the frame index; `capture` takes the
starting phases of its oscillator's drift from its stage seed; `memory` runs each
marginal contact from a `Pcg32` seeded with its stage seed and the pin, the frame
index as the stream, and hashes the SDRAM's power-on content from the camera's
`unit_seed` (salt `memory.power-on`), since a cell's power-up state belongs to the
chip. The optics step has no randomness. Their state: the rail keeps the decoupling
capacitor's voltage, the ripple's phase and what is left of a running spike; the AFE
whether it is locked out, the held word and the pedestal it is restoring; the bus
bend the current it drew on each line, for the next frame's rail; the capture the
drift's two phases; the frame buffer every SDRAM word the frames have reached since
power-on and each contact's state. The scene keeps only the NIR's working planes.

The milestone 4 bends add one stream and one piece of state. The sensor bend draws no
randomness of its own: the dark current's spread hashes the unit seed (salt
`sensor.dark.spread`), like the hot photosites, so its grain belongs to the unit and
stays put from frame to frame, and the glow joins the dark charge before its shot noise
is drawn. The reset bend draws its missed-pulse runs from a `Pcg32` seeded with its own
stage seed (salt `reset`) and the frame index, in readout order. The AFE's state gains
the floating diffusion's charge and whether a run was in progress at the end of the
frame, which the next frame continues afresh from its own stream, exact since the
geometric run length has no memory; with a sound gate the diffusion holds the frame's
last packet.

The stage 19 bends add two streams, a hash and two pieces of state. The serial link
draws its bit errors from a `Pcg32` seeded with its own stage seed (salt `serial`) and
the frame index, write by write in address order, the address bits before the data
bits, so which frames flash depends on the preset's seed: `a520-serial-noise`'s seed 17
renders its first frame with a flipped green gain, where seed 1 would render it
clean. The AFE's state gains the seven registers, nominal at power-on. A marginal
data contact runs from a stream of its own (salt `memory.data-contact`), so contacts on
`d3` and `a3` differ. The cells' retention hashes the word, the bit and the camera's
`unit_seed` (salt `memory.cells`), so the weak cells belong to the chip: the same in
every frame, preset and seed. The frame buffer's state gains the cells' masks, a
function of the temperature and the store's span. The leak has neither randomness nor
state.

The compressed buffer of stage 20 adds a stream and a store. A burst of the scan
shares the raw's contact samples where their instants coincide, its reads drawn ahead
from the next frame's stream exactly as that frame's raw will draw them; a burst at an
instant no raw line shares continues the path from a stream of its own (salt
`memory.scan-contact`). The frame buffer's state gains the scan's words outside the
raw's span, with their cells' masks, kept like the raw's across frames and presets, so
a burst read across a contact's change finds the last frame's scan. The scan's buffer
itself is working memory, rewritten every frame.

The stage 22 models add one hash and no state. The defects hash the camera's
`unit_seed` with salts of their own (`sensor.defect.blocked`, `.leaking`, `.trap`,
`.dead-cluster`, `.hot-cluster`) at native columns and native squares, resolved once per
configuration into a list of sites, so a unit keeps its defects in every frame, preset
and seed; the shot noise of the charge they add hashes the sensor's stage seed with
the frame index, as the scene's does. A trap starts empty in every frame. The lateral
colour, the mosaic phase and the JPEG quality have neither randomness nor state.

The contract: the same sequence of scenes and indices, from a fresh simulator or after
`Simulator::reset`, with the same camera, preset and seed, is identical byte for byte.
An index rendered twice without a reset need not repeat: the state has moved on.

`Simulator::set_preset` and `set_scene_size` reconfigure a running simulator, as a knob
turned on the bent camera. If the readout geometry stays (sensor size, rows read,
columns, optical black, blanking, the processor's clock, mode, orientation, output size
and oversampling; the timing generator's clock may move), every stage's parameters are
resolved anew and all buffers and state are kept: the AFE's node, flicker level and
oscillator phases (a new waveform continues the old phase), running clock faults, the
servos, and the bus bend's capacitor voltages, diodes and gates while its wiring stays.
The wiring is the set of source pins, the target, the function, the pot node, whether
the pot is at zero, the common bus and whether patch resistors are fitted; new
component values keep the charge. The rail's state, the drift's phases and the SDRAM's
content and contacts carry on whatever `[bend.optics]`, `[bend.rail]`, `[bend.clock]`
and `[bend.memory]` become, a new oscillator frequency and the compressed buffer's
`reaches_jpeg` switch included, and new memory faults read the old content, the cells'
masks being recomputed when the SDRAM's temperature changes; the floating diffusion's charge carries on whatever `[bend.reset]` becomes,
and the AFE's registers whatever `[bend.serial]` becomes, until the next frame's
writes, clean without the section, overwrite them; `[bend.sensor]` and `[bend.leak]`,
which have no state, take effect with the next frame. A new wiring, or adding or
removing the bus bend, returns that bend to power-on; removing `[bend.rail]` returns
the rail to the nominal voltage and removing `[bend.memory]` forgets the SDRAM; a servo
that the preset turns off forgets its value; a new geometry rebuilds everything as
`build` does. Values that leave the geometry alone, such as the exposure time, take
effect with the next frame. Both calls return a `Reconfigured`: `Kept`, with flags for
a reset bus bend and a forgotten servo, or `Rebuilt`, so a caller such as the app knows
whether the next frame continues the sequence or starts it afresh. A rejected preset
changes nothing.

`Simulator::drift_to(time_s)` takes the same route for the preset's `[drift]`: before
each frame of a video it applies the preset as the bender's hands hold it at the
frame's time (section 11), keeping buffers and state as a turned knob does, and does
nothing when the hands move nothing or the knobs are where the last call left them.
`preset()` stays the preset as set and `held()` gives the one in effect; `set_preset`
applies a new preset at time 0 of its own drift, and `set_scene_size` keeps the knobs
where they are. The drift draws from three salts of its own on the preset's seed
(`drift.track` for the tracks, `drift.jog.arrival` and `drift.jog.pick` for the jogs),
and its values depend on the time alone, so a scrub or a reset and a restart at a frame
hold the knobs where playing through holds them; the analog state carries across
frames as it does without drift.

The contract holds across platforms: Linux, macOS and Windows, x86_64 and aarch64,
debug and release builds give the same bytes. Rust's `f32` and `f64` methods `exp`,
`ln`, `powf`, `sin` and their kin call the platform's maths library, and their
precision is unspecified: glibc, Apple's libm and the Microsoft C runtime differ in
the last bit, and the compiler may fold a call with constant arguments at build time
through the build machine's library. One such bit in a noise draw, a decay or a table
entry can move an output level; `a520-hot-board`'s golden, written on Linux, failed on
macOS by one level in 38 pixels of one 8 by 8 block. Every transcendental function
therefore comes from `vcb_core::math`, thin functions over the pure-Rust `libm` crate
(a port of musl's), whose results depend on their arguments alone, and `clippy.toml`
disallows every float method of unspecified precision, so a new call fails the lint
gate. The exactly rounded operations, `+ - * /`, `sqrt`, `mul_add`, `abs`, `floor`,
`round` and `rem_euclid`, give the same bits everywhere and stay on `f32` and `f64`.
`libm`'s `arch` feature swaps in the hardware's `sqrt`, `fma` and `rint` on x86_64 and
aarch64, which are exactly rounded, and nothing else. The Gaussian draws, several per
photosite, take their cosine from `math::cos_turns`: the 24-bit uniform is a fraction
of a turn, reduced exactly to the nearest quarter, and short Taylor polynomials in
plain multiplications and additions finish it, within one unit in the last place and
at a quarter of the cost of `libm`'s `cosf`. The app's icon and its viewport zoom keep
the platform's maths, since they reach only the screen.

The rest of the path from input pixels to output bytes:

| Source of divergence | Verdict |
|---|---|
| Transcendental functions | Fixed: `vcb_core::math`, enforced by `clippy.toml` for the core, the CLI, the app's panels and every test. |
| `powi` | Fixed: the intrinsic's order of multiplication is unspecified; `math::powi` squares and multiplies in a documented order. |
| `mul_add` | The same everywhere: fused and rounded once. On x86_64 without the FMA feature it calls the C runtime's `fma`, which glibc and the Microsoft runtime round correctly: slower there, not different. |
| Float reductions under rayon | The same everywhere: parallel passes work per row or per chunk, and sums across rows run sequentially in row order (the scene's exposure metering); the one cross-thread `reduce` is a boolean OR. A render on one thread gives the golden bytes. |
| `HashMap` iteration | None in the render path; the one `HashMap` is in a unit test of the Huffman tables. |
| `usize` | All three platforms are 64-bit. The noise hashes and streams take `u32` and `u64` only, so a 32-bit target draws the same values. |
| Debug and release | The same bytes: neither profile contracts `a * b + c` into a fused operation or reorders float arithmetic, and `libm` differs between them only in checks that change no result. The goldens pass in both, and `vcb render` reproduces them in both. |
| Input to scene | The same everywhere: `Scene::from_srgb8` decodes through a table of `math::powf`. |
| Decoding the input file | Outside the simulator. The `image` crate decodes JPEG with `zune-jpeg`, which picks AVX2 or NEON code for the inverse DCT, the upsampling and the colour conversion where the CPU has it, without a promise that it rounds as the scalar code does; `image` offers no switch, and pinning it would mean calling `zune-jpeg` directly. `samples/sample-01.jpg` renders to the same bytes on an aarch64 Mac and an x86_64 Windows machine through four presets. PNG decoding is integer arithmetic. Video frames come from ffmpeg, whose decoders and `scale` filter (with a long edge) are its own. |
| Encoding the output | The same everywhere: the `image` crate's JPEG encoder converts colour in fixed point, transforms in integers and quantises with IEEE division and rounding, and PNG compresses with pure-Rust deflate. ffmpeg's video encoders are outside the simulator. |

## 6. Configuration

Camera files (`cameras/<name>.toml`) hold `[camera]`, `[sensor]`, `[lens]`, `[still]`,
`[movie]`, `[afe]`, `[adc]`, `[logic]`, `[power]`, `[isp]`, `[memory]` and `[jpeg]`,
reject unknown keys and are range-checked by `Camera::validate`. `[sensor]
nominal_exposure_s` calibrates the sensitivity; `[still]` and `[movie]` each give their
`exposure_s`, the movie's at most `1 / fps`. `[sensor] nir_response` is each dye's
charge from unit near infrared relative to the green channel's from reference white;
`[lens] nir_defocus_frac` is the blur of the NIR image as a fraction of the width and
`filter_edge_blur_frac` the width of the IR-cut filter's shadow as a fraction of the
height; `lateral_ca_frac` (default `[0, 0]`, each within ±0.05) the red and blue
images' shift against green at the corner as a fraction of the half diagonal. `[sensor]
cfa` is one of the four Bayer phases, `RGGB`, `GRBG`, `GBRG` or `BGGR`. `[logic]` describes the bend's 74HC chips, including input protection
(`clamp_diode_v`, `clamp_r_ohm`, `input_leak_mohm`). `[power]` describes the 3.3 V rail
(`rail_v`, `source_ohm`, `decoupling_uf`, `quiescent_ma`) and its failure thresholds
(`afe_uvlo_v`, `logic_min_v`, `dsp_brownout_v`, each below `rail_v`) with the AFE's
`afe_restart_lines`. `[isp] clamp_range` is the black clamp's correction range either
side of black, in processor codes. For the sensor bend, `[sensor]` gives the
temperature its dark current and read noise are stated at (`reference_temp_c`), the
dark current's doubling interval (`dark_doubling_c`) and relative spread over the
photosites (`dark_nonuniformity`), the read noise's rise per degree
(`read_noise_per_c`), the amplifier glow's dark current at its corner one doubling
above the reference and its falloff (`amp_glow_e_per_s`, `amp_glow_radius_frac`), the
nominal substrate bias (`substrate_v`), the well's change per volt above it
(`full_well_frac_per_v`) and how far below it the overflow drain's capacity is gone
(`drain_loss_v`); for the reset bend, `[afe] fd_swing_v` is the output stage's swing in
volts. `[memory]` gives the frame-buffer SDRAM's `column_bits`, `row_bits` and
`bank_bits` and the raw buffer's word address `raw_base`; for the data pins and the
heat, its DQ lines `data_pins` and its cells' retention: the median `retention_s` at
`reference_temp_c`, the halving interval `retention_halving_c`, the natural-log spread
`retention_spread` and the refresh period `refresh_ms`; for the compressed buffer, its
word address `jpeg_base`, beside `[jpeg] restart_interval`, the scan's MCUs per
restart interval (0 for none, at most 65,535, a file's 16-bit DRI). For the serial
link, `[afe]` gives the write's data field (`serial_data_bits`), the VGA register
(`vga_bits`, `vga_min_db`, `vga_db_per_code`), the pixel gains' (`pxga_bits`,
`pxga_max_db`) and their nominal settings (`pxga_gain_db`, R, Gr, Gb, B) and the clamp
level's width (`clamp_bits`); the camera's `pga_gain_db`, `pxga_gain_db` and `pedestal_v` must fit
their registers. Each physical value carries a confidence letter from the key-constants
table of `docs/research/a520-technical.md`: **A** measured or stated for the A520,
**B** stated for the near-certain sibling part, **C** a documented substitute of the
same class, **D** derived; or **PROVISIONAL**, a placeholder or choice awaiting
validation.

A preset needs only `camera`. `[readout]` sets mode, resolution and orientation, and
`jpeg` the quality the camera writes (`superfine`, `fine` or `normal`, replacing the
mode's);
`[scene]` the highlight headroom; `[sensor]` the exposure time `exposure_s`, which
replaces the camera's in either mode (positive and finite; a sensor `iso` would join
it there); `[bend.bus]` source pins, target, function, `cap_uf`,
`pot_kohm`, `pot_node`, `series_ohm` and `common_bus`; `[bend.clocks]` CTE and fault
rates; `[bend.afe]` injection, gain modulation and CDS skew; `[isp]` overrides, which
change only what the processor assumes (the sensor's response stays the camera's), so
they show as colour errors. The milestone 3 bends: `[bend.optics]` the filter's
position `ir_cut_pulled_frac` and the NIR estimate (`nir_weights`, `foliage_nir`,
`nir_scale`); `[bend.rail]` `load_ma`, `spike_ma`, `spike_hz`, `spike_ms`, `ripple_mv`,
`ripple_hz` and a replacement `source_ohm`; `[bend.clock]` the oscillator's `osc_mhz`
(required), `drift_ppm`, `drift_hz`, `ppm_per_v` and the processor's `hd_lock_px`;
`[bend.memory]` a list of `[[bend.memory.faults]]`, each a `pin` with a `kind` (`low`,
`high`, or `bridge` `with` another pin) and, for a marginal contact, `on_frac` and
`switch_hz`, a pin carrying one fault at most. Whether a pin exists on the camera's
SDRAM is checked when the simulator resolves the preset. `[bend.clock]` and
`[bend.clocks]` are different sections: the second is the CCD's transfer clocks. The
milestone 4 bends: `[bend.sensor]` the CCD's `temperature_c` (−40 to 150 °C) and
`substrate_v`, each optional and defaulting to the camera's, so an empty section is
the unbent camera; `[bend.reset]` the reset gate's `drop_hz`, `hold_px` (at least 1,
default 8) and `reset_frac` (0 to 1, default 1), inert at no drops and full resets.
Stage 22: `[isp] cfa_phase` (`[dx, dy]`, each 0 or 1); `[bend.optics]`
`lateral_ca_frac` (`[red, blue]`, each within ±0.05, replacing the camera's) and
`decentre_frac` (`[x, y]`, each in `[-1, 1]`, default `[0, 0]`); `[bend.sensor]`
`dead_columns_per_mpix`, `hot_columns_per_mpix`, `trap_columns_per_mpix`,
`dead_clusters_per_mpix` and `hot_clusters_per_mpix` (each 0 to 100, default 0, written
only when set) and `trap_capacity_e` (above 0, at most 150,000, default 500).
The stage 19 bends: `[bend.memory]` gains `[[bend.memory.data_faults]]`, the address
faults' fields on the data pins, one fault a pin, and the SDRAM's `temperature_c` (−40
to 150 °C, default the camera's reference); `[bend.serial]` `bit_error` (0 to 1,
default 0.001); `[bend.leak]` `edge` (`left`, the default, `right`, `top` or
`bottom`), `radiance` (at least 0, default 0.5), `spread_frac` (above 0, at most 2,
default 0.3), `colour` (`[r, g, b]`, default `[1, 1, 1]`) and `nir` (default 1). Stage
20: `[bend.memory]` gains `reaches_jpeg` (default `false`, written only when set),
whether the faults and cells reach the compressed buffer too. The leak's edge is the
sensor's, in its landscape orientation, so a left leak lies at the
bottom of a portrait still. Under one heat gun the SDRAM and the sensor show at about
the same temperature: with the camera's retention a board loses its first bits from
about 105 °C, and a daylight frame at 1/125 s shows its first grain from about 110 °C.
The heat and the exposure trade against each other, the dark charge being the dark
current times the exposure time: at the camera's exposure a daylight frame shows the
heat from about 110 °C, and the glow wants a dark scene and a long exposure.
Stage 23e: `[drift]`, the bender's hands during a video (section 11): `wander_frac`
(0 to 1, default 0.1), how far each knob wanders either way as a fraction of its
working span; `speed_hz` (above 0, at most 10, default 0.5), how often the hands take a
new heading; `jog_hz` (0 to 10, default 0), the mean rate of jogs. A still ignores it.

To add a camera, write a camera file with a confidence letter and citation per value
and name it in a preset; the mosaic is one of the four Bayer phases, and the selector
banks are still code. To add
a bend, model it in the stage whose circuit it changes: a `[bend.<name>]` struct with
unit-suffixed fields and validation, resolved into that stage's `Params`, cross-frame
memory in its `State`, randomness from the stage seed with a new salt, sub-line
constants scaled as in section 4, tests of its physics and of its replay from reset.
A bend in hardware that no stage models becomes a new stage in signal order, as the
supply rail, the processor's capture and the frame buffer did; a stage that other
stages feel publishes a buffer they read, as the rail does.

## 7. Testing and validation

Tests of the public API live in `crates/*/tests/`, one file per area (`math`, `noise`,
`timing`, `config`, `stages`, `clean_camera`, `readout_afe`, `bus`, `codec`,
`simulator`, `interactive`, `servo`, `optics`, `power`, `capture`, `memory`,
`milestone3_plumbing`, `sensor_bend`, `reset`, `stage19_plumbing`, `serial`, `leak`,
`huffman`, `jpeg_buffer`, `jpeg_path`, `long_edge`, `jpeg_quality`, `cfa_phase`, `lens`,
`defects`, `stage22_plumbing`, `random`, `drift`, `golden`, `io`, `video`, `cli`, and the
app's panels, inspector, randomizer, gallery and lab, drift, render worker, video,
export, shortcuts, offscreen screenshots and viewport); the `test-util` feature exposes
internal state to them. They assert physical
properties and invariants, never restated constants: a 1 kHz square injection crosses
zero twice per cycle, equal drivers meet at half rail, the divider skips pixel-rate
edges, flat fields stay flat, the rail of an unloaded camera is the nominal to the bit,
an oscillator at the nominal frequency captures byte-identically to none, a solid stuck
pin aliases exactly in powers of two, the NIR of a pure blue sky stays below a
twentieth of a white's, the dark current doubles every `dark_doubling_c`, a missed
reset over a bright run goes black once the swing is used up while a dark run survives,
a solid `d9` high puts every code in the top half, the SDRAM at its reference
temperature decays no cell and at 120 °C about a fifth of the sites, a flipped VGA MSB
brightens a grey frame by 18 dB, a leak from the left falls to `1/e` at its spread and
smears a still where the scene does not, the scan decodes bit-exactly on every
subsampling and quality and through the SDRAM without a fault renders the direct round
trip's bytes, a flipped bit of the scan leaves the MCU rows before it and a restart
marker ends its damage, a fault above the raw leaves the frame alone while
`reaches_jpeg` is off, the normal tables write a scan a fifth of superfine's with block
edges stepping more than twice the steps within, a `[1, 1]` phase swaps the red and blue
of a flat colour, the scene meter and the exposure servo agree through a shifted
mosaic, a white dot's red image moves out by its fraction at the corner and not at the
centre at every sensor size without widening, a blocked register is dark from its
defect to the edge under any light, a trap takes the shadows and spares the highlights,
every bend replays identically from power-on, a knob under the bender's hand moves
less than a few track points' worth from frame to frame and without a kink, and a jog
moves one setting at a time.
There is no random-input framework. Video tests generate clips with ffmpeg and skip
without it.

The golden tests guard against unintended change: a synthetic 160 by 120 scene (a
gradient, a bright disc, a dark rectangle) goes through each preset in still mode at
match-input resolution with the preset's own seed, and the frame's FNV-1a hash must equal
`crates/vcb_core/tests/golden/<preset>.hash`, beside which lies the golden PNG.
`VCB_UPDATE_GOLDEN=1` rewrites hashes and PNGs after an intended change. The hashes
hold on every platform and in both build profiles: a render on one thread must give
them too, `vcb render` must reproduce two of them through the files, and `cargo test
--release` checks the release build. The `math` tests pin a handful of the module's
results, and the noise tests a few Gaussian draws, to exact bits, so a `libm` upgrade
that changes a result shows there before it shows in the goldens. Each preset
renders with its own seed, so a preset whose bend depends on its seed's draws, such
as `a520-serial-noise` and `a520-card-rot`, ships a seed whose first frame shows the
bend. At 160 by 120 the memory map is scaled, so the raw passes the scaled
`jpeg_base` and a fault on `a11` could reach it there; `a520-strip-repeat`'s golden
shows the scan's damage alone.

Validation is by eye. `scripts/validate-a520.sh` renders the reference sky through the
clean, HPF, DIV and INV presets above the matching quadrants of a composite shot with a
real bent A520, cropped from local, unlicensed images into the gitignored `validation/`.

## 8. Performance

`cargo bench -p vcb_core` (divan) times each stage and the whole frame on a synthetic
2272 by 1704 scene, native still readout. Median of 20 samples; Apple M2 (4
performance, 4 efficiency cores), macOS 15.7, Rust 1.96:

| Function (ms) | Clean | HPF |
|---|---:|---:|
| `scene::prepare` | 9.8 | 8.6 |
| `sensor::expose` | 38.9 | 38.9 |
| `readout::read` | 1.1 | 1.2 |
| `afe::process` | 59.7 | 59.7 |
| `adc::convert` | 5.3 | 5.3 |
| `bus::bend` | 0 (no bend) | 74.8 |
| `isp::clamp_black` | 0.7 | 0.7 |
| `isp::develop` | 46.4 | 49.2 |
| `codec::encode` | 10.6 | 10.8 |
| `Simulator::frame` (whole chain) | 188.2 | 278.2 |

Scene, sensor, ISP and codec run over rows on the rayon pool. The AFE and the bus bend
run sequentially in readout order, since their state carries from sample to sample.
The AFE steps through about 16 million sub-steps per frame; the bus bend, with three
capacitances on the HPF wiring (the coupling capacitor and the lines on S and T),
evaluates about 4 million pixel periods in closed form and steps through the rest.

The milestone 3 stages were timed on the project's development VM instead (an AMD
Ryzen 7 5825U guest with 4 virtual cores under KVM, Ubuntu 26.04, Rust 1.99, shared
with other work, so whole-frame medians scattered by up to a fifth between runs),
against a clean frame of 430 ms there. `power::track` on the brownout preset's rail
takes 0.09 ms, two hundredths of a percent of a frame, one closed-form step per line.
`capture::reframe` on the reclock roll takes 4.6 ms, about 1 % of a frame. `memory::bend`
with the S9000 tear's two contacts takes 6.0 ms, under 1.5 % of a frame; a fault on a
higher pin widens the store towards the whole SDRAM and the copy with it. The optics
step raises `scene::prepare` from 42.5 to 81.5 ms, 9 % of a frame, mostly the
defocus of the NIR image. On the brownout's sagging rail `afe::process` takes 104 ms
against 86 ms on the nominal one, 4 % of a frame more, since a line off the nominal
rail leaves the AFE's ideal path. Without their sections the three new stages return
in nanoseconds.

The milestone 4 bends were timed on the same VM, against a clean frame of 450 ms.
`sensor::expose` on the heat gun's 120 °C CCD takes 124.8 ms against 116.3 ms, 2 % of a
frame more, for the glow's falloff at every photosite and the scene auto-exposure the
preset meters with; on the substrate preset's drainless, overexposed CCD it takes
120.7 ms, the spill walking the columns. `afe::process` with the reset drag's weak,
flaky gate takes 100.0 ms against 87.5 ms, 3 % of a frame more, for the floating
diffusion carried through every sample and the missed runs drawn in readout order.
Without their sections both stages take their unbent paths.

The stage 19 bends were timed on the same VM, against a clean frame of 460 ms.
`afe::process` with bit errors on the serial link takes 87.8 ms at 0.003 and 89.7 ms
at 0.03 against 87.4 ms: seven register writes a frame cost nothing measurable, and the
pixel gains' multiply, run only while a `PxGA` register is off 0 dB, half a percent of
a frame. `sensor::expose` with the light leak takes 152.4 ms against 117.1 ms, 8 % of a
frame more: the leak's charge at every photosite is one multiply by a falloff tabulated
per column, but in a still the leak's own smear runs the smear pass, which the scene
alone skips there. `memory::bend` stores and reads a native still in 2.9 ms with an
empty section, 5.5 ms with a stuck data pin and 3.8 ms with a marginal one; a hot SDRAM
adds its cells' masks to every read, 6.0 ms at 110 °C and 7.2 ms at 120 °C, and
recomputing them, one hash per sample bit of every word, takes about 35 ms, paid only
when the temperature turns. Whole frames take 469.7 ms with `a520-serial-noise`,
within the VM's scatter of the clean frame, 483.0 ms with `a520-hot-board`, whose
store and masks add about 10 ms to the heat gun's 472.8 ms, and 493.4 ms with
`a520-light-leak`, mostly the leak's smear.

The compressed buffer of stage 20 was timed on the same VM, against a clean frame of
471 ms. `cargo bench -p vcb_core --bench huffman` codes a native frame of noisy colour
bars, the scan's worst case, at superfine: `codec::encode` takes 61.7 ms,
`encode_scan` 89.9 ms and `decode_scan` 80.1 ms, so the coder and the decoder add
about 108 ms to the direct round trip there. `memory::bend_scan` puts a native
superfine scan of 1.7 MB through the SDRAM in about 1.6 ms without a fault and 3.5 ms
through two marginal contacts. Whole frames take 532.4 ms with `a520-card-rot` and
520.2 ms with `a520-strip-repeat`, against 476.2 ms with `a520-s9000-tear`, whose
memory bend leaves the scan out of reach: the scan's path costs 45 to 60 ms on the
bench scene, about a tenth of a frame. Without `reaches_jpeg` the frame takes the
direct round trip and costs nothing more.

Stage 22p's portable maths was timed on the Apple M2 against the platform's, base and
change back to back (whole-frame medians repeat within 0.6 % between runs there).
`libm` is slower than Apple's library in places, `pow` and `powf` up to ten times, but
no hot loop calls them; `cosf` is a third slower, and the Gaussian draws, which call it
several times per photosite, take `math::cos_turns` instead, so `sensor::expose` takes
43.9 ms against 45.6 ms. `afe::process` takes 62.8 ms against 62.1 ms and, with the
reset drag's stretches, 68.0 ms against 65.5 ms; `readout::read` 1.21 ms against
1.02 ms. Whole frames take 164.1 ms against 166.2 ms clean, 237.1 against 238.3 ms
with the HPF bend, and between 1.3 % less and 1.2 % more over the other presets.

The stage 22 models were timed on the Apple M2 while other work loaded it (load average
13 to 17), so the fastest of 20 samples is given, from two runs. The lateral colour of
a decentred lens raises `scene::prepare` from 7.9 to 16.0 ms, two separable six-tap
passes over the red and blue planes, and with the IR-cut filter removed from 20.9 to
34.0 ms, the NIR plane scaled as well. A damaged array (two blocked, one leaking and
two trapping registers and five dead and five hot clusters per megapixel) leaves
`sensor::expose` at 45 to 47 ms, the shifted mosaic `isp::develop` at 37 to 38 ms, and
the normal tables `codec::encode` at 13 to 14 ms. Without their settings the stages
take their earlier paths. Whole frames scattered too much under the load to time.

## 9. Extension points and known limitations

Extension points are the `[bend.*]` sections, camera files, new stages in
`Simulator::frame`, the `Rail` for any further consumer of the supply, and the scene's
NIR estimate, which a fourth scene plane of measured near infrared would replace at
the same point with nothing downstream changing.

Highlight reconstruction guesses at lost data. Shot noise is Gaussian, smear one
streak per column, the CTE trail geometric. The AFE has one pole. Scene auto-exposure
meters the prepared scene, near infrared included, without lag; the servos meter the
bent raw with a lag, on the plain mean luminance and grey world, without DIGIC's
weighting. Auto-exposure stands in for the aperture: there is no separate aperture or
ISO control, and the movie shutter's exposure does not follow the light. Bus lines
carry capacitance but no inductance, so they never ring past their settled level. Bend
gates see no crossings during blanking, and gate timing resolves to one sub-step.
The colour matrix, tone curve, noise reduction, sharpening, mosaic phase, AFE
bandwidth and many sensor values (the nominal exposure among them) are stand-ins or
provisional; defect concealment is absent. The movie line skip and the AFE part are
inferred. The A520 bend layout is hard-coded. No post stage or GPU path exists: the
desktop app renders on the CPU and shows each frame as a texture. The bus bends are
validated by eye against one composite, the milestone 3 and 4 bends by eye alone.

The milestone 3 bends add their own. The NIR estimate guesses at what an RGB photo
never recorded: the weights are a mild assumption, `foliage_nir` an explicit one (that
green means chlorophyll), and the deep red the hot mirror also trims is left out. The
AFE's reference follows the rail ratiometrically, a PROVISIONAL model of a reference
without headroom where an AD9949 rejects supply variation inside its range. The rail is
one supply: the CCD's clock and substrate supplies and the processor's core do not
sag with it, the 74HC chips keep their timing and the drivers their strength at a low
rail, the bend's current loads it a frame late, and ripple faster than about half the
line rate is sampled per line, not resolved. The processor drives VD and restarts the
timing generator every frame, so a steady detune draws the same tears in every frame
and nothing rolls vertically across frames; a generator that free-runs across VD is a
later option. The bus bend latches at the timing generator's phase, not at the
processor's latch instant. The frame buffer holds one sample per word: DIGIC's packed
10-bit raw layout and its address mapping are unknown and not modelled, nor are the
SDRAM's burst counter, `a10`'s auto-precharge, refresh, or the interleaving of the next
frame's writes with this frame's reads, and the A520's SDRAM part is unidentified. Its
row pins above `a8` lie beyond the movie raw and act on stills only.

The milestone 4 bends add theirs. The amplifier glow's geometry, an exponential falloff
from the first-read corner over `amp_glow_radius_frac` of the width, is a guess, and its
strength, the read noise's rise per degree and the dark current's spread are
PROVISIONAL; the sensor's temperature is uniform and steady, without a gradient from
where the heat gun points or a drift through a video. The substrate bias moves the well
and the drain linearly, and its effect on the movie shutter is a linear growth of the
smear, all PROVISIONAL. A deepened well holds more than the ADC's full scale, so every
highlight that blooms is clipped already, and a daylight scene without clipped
highlights blooms only when overexposed. The output stage's swing `fd_swing_v` is
PROVISIONAL, the source follower's saturation signal plus a margin. The floating
diffusion does not spill: its charge is unbounded, and an over-full diffusion does not
leak over the reset gate's barrier, which matters only for how fast a weak reset
drains it after a run of missed pulses. The optical-black photosites integrate dark
current over the same exposure as the image's in both modes (the electronic shutter
clears masked photosites too), so a hot sensor's black clamp removes the mean dark
and no more.

The stage 19 bends add theirs. The SDRAM's word holds one sample in its low bits, so
the A520's data pins `d10` to `d15` are inert where DIGIC's packed layout would give
them sample bits. A cell decays or not by its retention against the refresh period
alone: a word read a frame after its write loses the same bits as one stale for a
thousand frames, the sliver between the frame period and the refresh period is
ignored, a cooled cell reads its stored bit again where the chip would keep the lost
one until the next write, and a row's own reads do not refresh it. The retention's
median, spread and true-and-anti layout are PROVISIONAL, and the chip's temperature is
uniform and steady like the sensor's. The serial link's register addresses, data
field and `PxGA` width are PROVISIONAL, the processor is assumed to rewrite every
register in every blanking, the timing core's registers are not modelled (a write
that would reach them is lost rather than upsetting the frame's clocks), nor are the
registers the chip updates on SL rather than VD or the clamp's settling after a
power-down. A still is frame 0 from power-on, so whether it shows a serial fault
depends on the seed. The light leak's shape is a diffuse opening's exponential, not a
point hole's peaked falloff; the leak is steady, without flicker, and reaches the
photodiodes during a movie readout only through the smear.

The compressed buffer of stage 20 adds its own. Whether the A520 keeps its scan in the
bent chip, where (`jpeg_base`), in which byte order and with which Huffman tables and
restart interval are all PROVISIONAL; the file's headers are assumed intact, and the
decoder clips where libjpeg wraps. The scan's bursts are written after the frame's
development and read a frame later, PROVISIONAL timing, and a contact keeps one state
over a burst, so a closure flips a bit in every other byte of a burst of the scan, a
thousand or so, where a contact that bounced within a burst would flip a few: a
contact that sets bits greys the frame almost at the fault, one that clears them
shifts and tints it to the end, and the look of a single flipped bit, a shifted and
tinted stretch that ends in a grey tail, does not come out of a data pin. In the
camera the scan's writes interleave with the raw's reads and the next frame's writes;
here they follow them. A still is frame 0 from power-on, so where a burst is read
across a contact's change it finds the power-up content or this frame's raw, never an
earlier frame's scan: `a11`'s repeated strips need a running camera. A movie frame's
scan is short (about 47 KB, eleven bursts, under 2 ms of each 67 ms frame), so a
contact at a few hertz rarely meets it.

The stage 22 models add theirs. The lateral colour is first order, a difference of
magnification, without the higher orders that grow faster towards the corner or the
spread of each colour over its dye's band, and the A520's own figure is unmeasured and
left at 0. A decentred element moves the lateral colour's centre and the vignetting's
but not the focal plane: the tilt and coma that would soften one side need a lens blur
the model lacks. The mosaic phase shifts the processor's idea of the mosaic by whole
sites only. The defects' strengths, the clusters' shape, the traps' release times and
the register's capacity are PROVISIONAL; a trap is one pocket with one release time
that starts each frame empty, a blocked register's cells beyond the defect carry no
dark charge or smear of their own, and the processor has no defect map to conceal any
of them. The hot photosites are still hashed per virtual photosite, so they thin out
on a small sensor where the defects keep their count.

## 10. The roller

`vcb_core::random` rolls random presets: a bender's session, a coherent set of
circuits patched into the camera with physical values drawn from their knobs' ranges,
as an ordinary `Preset` that serialises, reloads, validates and resolves like a
hand-written one. It reads no file and draws no entropy: a roll seed feeds PCG streams
(`noise::Pcg32`, one per section, seeded with `stage_seed` and the section's salt),
curves are computed through `vcb_core::math`, and values are rounded to two or three
significant digits through Rust's exactly rounded formatting, so the same seed, scope
and band give the same file on every platform. A test pins the bytes of a few rolls.

**Ranges.** `Ranges::new(camera)` builds one `Range` for every field the roller and the
panels reach, keyed by its path in the preset file (`bend.rail.load_ma`,
`bend.afe.inject.freq_hz`, `bend.memory.faults.pin`, `bend.optics.decentre_frac[1]`):
every field of every bend section, the `[sensor]` exposure, the processor's `[isp]`
overrides but its colour matrix, and `[readout] jpeg`. A numeric range holds the knob's
bounds and scale (linear, logarithmic down to a smallest step, or logarithmic in the
loss `1 - value` for the transfer efficiency), its clean and destroyed ends and its
default; a discrete one holds its settings with weights at either end and how many a
roll picks (pins); a switch its chance at either end. The clean end is where a field's
look starts to show on a 300-pixel thumbnail (the gallery's), the destroyed end where
it is heavy but still leaves the scene, since a wrecked roll stacks three of them;
stage 23f set them by eye on the user's photographs
(`docs/research/milestone6-tuning-notes.md`), not at the knob's limits. A few ranges
follow the camera: the substrate bias turns 4 V either way of its nominal bias, the
bus pins are those its ADC has within the bend's banks, the SDRAM's pins those it has,
and a field that replaces a camera value defaults to that value. Each section's ranges
are built from a destructured value of its struct, every field named, so a new field
fails to compile there until it has a range; a test compares the table's keys with
the leaves of a preset that sets every field. The app's knobs read their bounds, scale,
smallest step, default and unit from the table (`vcb_app::panels::Dial`), so a roll
never leaves a knob and a knob always shows what a roll made. The AFE oscillators reach
30 MHz, past the pixel clock, since a carrier near half of it makes
`a520-carrier-clash`, and the sensor's and the SDRAM's temperatures 150 °C, though the
grain first shows near 120 °C and 125 to 130 °C buries the scene.

**Sections and families.** The roller works in twelve sections: the eleven bend
sections, `Sensor` with the `[sensor]` exposure beside `[bend.sensor]` (a lowered
substrate bias blooms only under an exposure some three stops long, and the app's
sensor panel shows both), and `Processor`, `[isp]` with `[readout] jpeg`. Nine
families group them by the camera's stages: optics (`optics`, `leak`), sensor, readout
(`clocks`), AFE (`afe`, `reset`, `serial`), bus, clock, power (`rail`), memory and
processor. A section takes parts, the aspects of its bend a bender works on (the
rail's sag, ripple and spikes; the SDRAM's address pins, data pins, heat and
compressed buffer); a roll takes more as the severity grows. Two rules keep a roll
from doing nothing or everything: the rail always takes its sag and its ripple, whose
troughs carry its look past the AFE's lockout (ripple alone stays above it, and a
steady sag shows only through the third of a stop the lockout allows), and a contact
under the compressed buffer takes the memory section alone, since a solid pin or a
hot chip beside it breaks the scan from its first bytes and the frame develops grey.
A few values are kept consistent with others in the same roll. A spike on the
ripple's trough leaves the rail above the processor's brownout, so no roll reaches the
dead frame: a spike with too little room is lowered, or left out below 15 mA. The bus
never bridges a pin into itself, the inverter and the divider never drive D10 or D11
(a gate's output there turns the frame to noise or a flat field), and a gate never
sits on a common bus. The reclock has two regimes (below, "Feel"); a reclock rolled
beside a rail holds its lines, its window no narrower than the ripple's slip allows at
the severity, its drift what the ripple leaves, and its oscillator trimmed to the
sagging rail's mean. The sections roll in the order of `Section::ALL`, which puts the
rail before the reclock; each draws from its own stream, so the order changes no
other value. An optics roll that wants only the lens sets `ir_cut_pulled_frac = 0`,
since the section's default pulls the filter.

**Severity.** A roll draws one latent severity in its band (gentle 0.06 to 0.22, broken
0.38 to 0.66, wrecked 0.78 to 1, explore 0 to 1) from a stream of its own, so a section
re-rolled with a camera's seed and band takes the camera's severity. Every numeric
value takes its range's value at the severity jittered by 0.1 and kept within the
band's reach (a little wider than the band), interpolated in the knob's scale; values
that set a look's kind rather than its strength (an oscillator's frequency, a
capacitor, a glow's spread) are drawn anywhere between the ends. Counts (pins, faults,
parts, sections) follow the legacy's rule: the exact count at the jittered severity,
its fraction rounded up with its own probability. Draws are fresh, so rolls wander
instead of ratcheting. Gentle, broken and wrecked rolls of the same seed keep their
archetype, their camera's name and its number, and differ in how badly they bend.

**Composition.** A whole-camera roll aims for one to three sections, growing with the
severity (one, now and then two, for gentle, two for broken, three for wrecked), and
picks an archetype, a story of what the bender did: the solder bridge (the bus), the
dying battery (the rail's sag, ripple and spikes; the frame buffer among its guests,
since the brownout that would show its stale content is out of reach), the heat gun (the sensor's and the SDRAM's heat),
ribbon damage (the transfer clocks, the reset gate, the serial link, shuffled),
the reclock (the oscillator with the rail's ripple, which the oscillator follows), the
open body (the leak, the IR-cut filter and the processor's white balance), the card rot
(a contact under the compressed buffer with the JPEG quality), interference (the AFE),
the knock (a decentred lens with a damaged CCD) and the firmware (the processor's
mosaic phase and JPEG quality). From the middle of the scale a second story may mix
in (a chance of 0.1 at severity 0.5 to 0.25 at 1), then guest sections fill the roll,
the story's first. The transfer clocks, the
AFE with its reset gate and serial link, the bus, the reclock, the rail and the frame
buffer compound in the raw domain, so a roll patches in at most one of them when
gentle, two when broken and three in the worse part of the wrecked band. A family roll
of an existing preset rebuilds the family's sections, one or two of them, and leaves
every other section, the seed and the description byte for byte; it takes at least one
section, so it can pass the cap only when the rest of the preset already holds it. A
section roll rebuilds one section whatever the cap, and `random::clear` resets one. A
processor roll keeps the preset's colour matrix, which the table leaves out and no roll
sets.

**Names.** A preset has no name field and its file's name is its stem, so a rolled
preset's name leads its description: two words from seeded lists (an adjective from
the band's list and what the camera is, never one of its parts) and a number, then a
line composed from the sections the preset holds, in signal order and in a
photographer's words, naming each part once, as many as fit the description's 200
characters (`"Dusty Box-41: a sensor heated to 118 °C and a sagging supply rail with 12
Hz ripple."`).
`random::name` reads the name back, `random::file_stem` makes `a520-dusty-box-41` of
it, and `random::describe` writes a description of any preset, so a family or section
roll, which leaves the description alone, can be described anew.

**Feel.** The ranges' ends live in `random/table.rs` and every other curve and weight
of a roll (bands, jitter, caps, parts and their weights, archetypes, registers of
oscillator frequencies, tints of a leak) in `random/tuning.rs`. Stage 23f tuned them
by eye on three of the user's photographs at the gallery's 300 pixels
(`docs/research/milestone6-tuning-notes.md`): of 100 rolls per band, 20 gentle rolls
look clean (44 before; 12 of them on a night photograph, whose black hides bars and
speckle) and 6 too strong; 5 broken rolls bury their scene (19 before) and 20 look
gentle; 4 wrecked rolls are a flat, black or white frame (14 before) and 16 keep
nothing of the scene (37 before). On the test scene the mean distance from the clean
camera is 24, 51 and 78 levels for gentle, broken and wrecked, at 1.8, 2.4 and 2.9
sections a roll. Two bends step rather than grade. The rail shows soft bands until a
trough crosses the AFE's lockout, then a dark bar at each trough; its ends take the
trough from 2.70 V to 2.54 V, a thin bar to a third of the frame in bars, and the
brownout stays out of reach. The reclock held by a line-start window shows nothing
until the slip outruns the window and then shears by much of the frame, a step that
depends on the drift's phase; free-running, the line counter adds up the slip, and the
picture grades from bands of colour phase (tens of parts per million) through a wobble
to a lean behind a wedge of blanking (250 ppm). Every gentle reclock runs free; from
the middle of the scale some hold (`tuning::FREE_RUN_CHANCE`), their drift sized from
their window (`tuning::LOCK_SLIP`, the slip per line against the window, 0.8 to 1.5 in
the broken band, 1.9 to 3 in the wrecked). The thumbnail reads some bends harder than
a native render fitted to the screen: the sensor's and the SDRAM's heat and the
defects, whose count stays the same on a small sensor, show at 300 pixels and fade at
native size, and an SDRAM address contact folds a thumbnail's small raw differently; a
reclock fed by a rail shows more colour phase at native size. A contact under the
compressed buffer seldom hits a thumbnail's short scan, so card-rot rolls look clean
in the gallery more often than at native size.

**Motion.** Each range also says how the bender's hands move its field during a video
(`Range::motion`, section 11): a number wanders, a setting or a switch jogs, unless the
table holds it still with a reason (`Motion::Fixed`). Held still are the parts of the
unit and its build: the sensor's defects, the bus bend's capacitor and patch resistors
(soldered in, where the pot is the knob), the CDS lag (a capacitor on the clamp's
timing line, read in whole pixel periods, so a hand on it would flood the frame green
and back), the lens's lateral colour (the glass), the oscillator part's supply
sensitivity and the processor's line-start window; the
scene's near-infrared estimate (`nir_weights`, `foliage_nir`, `nir_scale`), which is no
part of the camera; the leak's edge and its light's colour and spectrum (where the body
is open and what the light passes through); where the compressed buffer sits
(`reaches_jpeg`); the photographer's exposure; and every setting of the processor's
firmware, `[isp]` and the JPEG quality. `Ranges::drift()` holds the ranges of the
`[drift]` section's three fields, outside the twelve sections, since drift belongs to
no stage of the camera: `wander_frac` 0 to 1 (clean 0.05, destroyed 0.65), `speed_hz`
0.01 to 10 Hz on a logarithmic knob (clean 0.2, destroyed 1.5) and `jog_hz` 0 to 10
Hz, also logarithmic (clean 0.02, destroyed 1). Drift
is no section of the roller, whose sections and families are the camera's stages;
`random::roll_drift(seed, band)` rolls a `[drift]` section on its own, from a stream of
its own at the latent severity a camera of the same seed and band takes, so the app
gives a new camera rolled for a video its hands without changing any roll, and `vcb
roll --hands` writes them into the file. The wander and the speed follow the severity
along their ranges, jittered, as a bend's strength does: a gentle bender's hand rests
on a knob (a tenth of its span, a new heading every three or four seconds), a wrecked
one cannot leave the knobs alone (more than half the span, a new heading about every
second), and none moves fast enough to flip a stepping bend every few frames. Jogs,
which turn a bend into another at once, come in a minority of rolls (a chance of 0.1
at severity 0 to 0.5 at 1) and then at most half way along their range's curve, about
one every seven seconds. Values have two significant digits. Over 400 seeds per band
the mean wander is 0.13, 0.36 and 0.58 and the mean speed 0.27, 0.58 and 1.2 Hz, and
66, 114 and 175 rolls jog. On a pan rendered in movie mode the hands add no
frame-to-frame flicker beyond the camera's own: the rail's bars and a reclock's shear
already move from frame to frame, since the ripple and the drift do not lock to the
frame rate. A hand on the bus turns its pot, which moves the bend's look only near its
steps, so on the bus the hands show mostly through the DIP-switch jogs.

## 11. The bender's hands

A still is one exposure with the knobs where the preset puts them. While a video
records, the bender keeps a hand on the circuit: `[drift]` moves the knobs from frame to
frame, and `vcb_core::drift` computes where. `Hands::new(camera, preset)` builds the
hands once, with the camera's range table; `Hands::at(time_s)` returns the preset as
the hands hold it that many seconds into the take, an ordinary preset that validates
and resolves whenever the preset does; `drift::drifted` is the one-call form. The
simulator applies it through its kept reconfiguration (`Simulator::drift_to`, section
5), `vcb render-video` before every frame at `index / fps` of the output, and the app
before every render of a video frame at the frame's `index / fps` from the clip's start
(play, the scrubber, a paused frame's previews) and its video export before every frame
from the export's first frame, as `vcb render-video --start` counts. `vcb render`, every
still and the gallery's thumbnails, each a first frame, ignore it.

**What moves.** The range table decides (section 10): knobs wander, switches,
selectors and probes jog, the rest holds still. Only what the preset sets moves: a
section the preset does not set, a field it leaves to the camera (`None`), a knob at
zero (no load, no rate, no offset: a part not fitted) and a logarithmic knob below its
smallest step stay as they are, so drift never patches in a bend. A list of faults
gives each fault's contact its own tracks.

**The tracks.** A knob's track is a Catmull-Rom spline through points spaced
`1 / speed_hz` seconds apart, each a hash (`noise::signed`) of the point's number, the
fault's place in its list, the field's key and the preset's seed, scaled by 0.8 so the
spline, whose basis sums in magnitude to at most 1.25, stays within ±1. It is smooth
(its first derivative is continuous), zero-mean, band-limited (its motion lies mostly
below `speed_hz`) and independent between fields, and it depends on the time alone:
the same at 15 and 30 fps, after a scrub or a restart, and on every platform, since its
logarithms and exponentials come from `vcb_core::math`. The knob moves `wander_frac`
times the track times its working span on its own scale: from its clean end to its
destroyed end, linearly, in the logarithm for a logarithmic knob, in the logarithm of
the loss for the transfer efficiency. The working span, not the knob's whole travel,
because some travels dwarf their looks: the oscillator's 9 to 54 MHz against a detune
of a few parts per million, a 5 A load against the 70 to 140 mA where the rail's look
lives. The value stays within the knob's bounds, widened to the preset's value where
it lies outside them. Over the first `1 / speed_hz` seconds a smoothstep takes the hands
from the preset onto the tracks, so time 0 is the preset bit for bit: frame 0 of a video
renders the still's bytes, and the take starts where the user set the knobs.

**The jogs.** Jogs arrive as a Poisson process of rate `jog_hz` in the video's time,
from a stream of their own, the first after time 0; a jog's choices come from a stream
of its number, so the jogs up to a time are the same whether played through or
replayed from the start, which a scrub back does (playing forward replays each once).
A jog picks one control the preset sets, evenly among those that can move, and moves
it to another setting, weighted as the range table weighs the settings at the middle of
the scale: a source pin's DIP switch flipped (never the last one off), the target, the
gate function, the pot's node, the common-bus jumper, an oscillator's waveform, a
memory fault's probe to a pin no fault of its list holds, a stuck pin between the rails
(`low` and `high`; a bridge stays a bridge), or a bridge's other end. Each jog changes
exactly one setting, on the camera's own pins, which the table lists. A jog that rewires
the bus bend returns it to power-on, as on the running camera.

**Steps.** Some bends step rather than grade, and drift crosses their thresholds as a
hand would: the reclock holds until the oscillator's slip outruns the line-start window
and then shears; the rail shows soft bands until a trough crosses the AFE's lockout,
then bars and the processor's brownout; the HPF bend's bus reads the same bits until the
pot passes about 70 Ω, where its source bus nears the latch threshold. On the pan of
the sample in movie mode at `wander_frac = 0.15` and 1 Hz, `a520-loose-sync` holds and
shears in other frames than without the hands, `a520-dying-battery` moves its lockout
bars and brownout bands to other frames, `a520-brownout`'s breathing bands shift in
level by a few percent, and `a520-hpf` renders the same bytes for 68 of 90 frames, then
its blocks shift. Jogs are strong events: at 1 Hz `a520-div` becomes another bend
within a second, so a long take wants them rare.

**Cost.** `drift_to` resolves every stage's parameters again with buffers and state
kept: about 3 µs a frame on the A520's native still and movie readouts, 67 µs with the
bus bend, whose resolution computes its drivers and lines. `Hands::at` takes 0.2 to
0.7 µs. What the moved values cost the frames themselves is the physics': a drifting
SDRAM temperature recomputes its cells' masks every frame. A second of native movie
(30 frames) took, fastest of five on a loaded Apple M2, 3.03 s without the hands and
3.05 s with them for `a520-dying-battery`, 3.17 against 3.26 s for `a520-hot-board`
and 3.63 against 3.75 s for `a520-hpf` (`cargo bench -p vcb_core --bench drift`).
