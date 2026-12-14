# Changelog

All notable changes to this project are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Stage 24

A review and consistency pass over everything since `v0.3.0`.

#### Fixed

- A click in the inspector is no longer lost when a render or an opened file arrives
  while the button is down. The readout panel's power-on line appeared only after the
  first full render, so every panel below moved down a row and every widget after it
  took another id; the line now reads 0 frames until then, and each panel's widgets
  take their ids under the panel's own. This was the flaky dice test in `randomize`
  (about one run in six under load).
- `App::shows_full_render` and the image export took the last frame's full render for
  a newly chosen video frame's while that frame decoded, so an image export in that
  time wrote the last frame under the chosen frame's name.
- A processor roll (its die, a processor family roll, `vcb roll --from` with the
  processor) keeps the preset's colour matrix, `[isp] xyz_to_cam`, which no roll sets.
- `random::name` reads a rolled name only, words ending in a hyphen and a number, so a
  re-roll of part of a shipped preset no longer keeps its opening phrase as a name
  ("The camera as built: a sagging supply rail …"); `vcb roll` then names it after the
  source's file stem.

#### Changed

- Tests: a click held while a file opens, the readout panel's height before the first
  render, a video frame still decoding, a processor roll's colour matrix and the
  shipped presets' descriptions. The app's drift tests render on a 160-pixel sensor
  and the decoding test at match-input size (29 s and 13 s before, 9 s and 1.3 s now).
- `vcb_cli` drops the `tracing` dependency it never used.
- Documents: the README's roller status, `vcb roll --hands` and Rust version; the
  guide's knob ranges for the clocks, the AFE, the bus and the processor and the
  readout's power-on line; the architecture's knob bounds (the panels read the core's
  table), a processor roll's colour matrix and its list of test files; the range
  table's comments; this changelog's stage entries in order.
- No golden changes; no roll of a preset without a colour matrix changes.

### Stage 23f

The roller's feel, tuned by eye on the user's photographs at the gallery's 300 pixels,
and the bender's hands tuned on clips (`docs/research/milestone6-tuning-notes.md`).

#### Added

- `vcb roll --hands`: rolls the bender's hands for a video, a `[drift]` section from the
  same seed and band (`random::roll_drift`), into each new camera; with `--from` and no
  `--family` or `--section` it rolls the hands alone and keeps the rest of the preset
  (`a520-hpf-hands-7.toml`). The printed line and the file's first comment say so.
- Tests: a rolled rail's trough crosses the AFE's lockout and a spike on it stays above
  the processor's brownout; a gentle reclock runs free and one beside a rolled rail
  holds its lines and is trimmed to the rail's mean; a bus roll never bridges a pin into
  itself and keeps its gates off the top two bits and off a common bus; a description
  names each part once; rolled hands grow quicker from gentle to wrecked and never
  faster than 2 Hz; `vcb roll --hands` and `--from --hands`.

#### Changed

- The range table's clean and destroyed ends, set where each look first shows on a
  300-pixel thumbnail and where it is heavy but leaves the scene: the sensor's heat
  117 to 123 °C and raised bias 2.6 to 3.5 V over nominal, the SDRAM's heat 116 to
  122 °C, the reset gate's drops 6 to 50 kHz of 100 to 400 periods and weak reset 0.23
  to 0.13, the serial link 0.025 to 0.06, the transfer loss 200 ppm to 0.5 %, the
  lateral colour 0.8 % to 2 %, the leak 0.15 to 0.55 times white, the defects' densities
  and the bus's pins, pot and functions (the tuning note lists them all).
- The rail always takes its sag and ripple, its troughs between 2.70 and 2.54 V, and a
  roll lowers or drops spikes that would take it below the processor's brownout: no
  band reaches the dead frame. The dying battery's core is the rail alone; the frame
  buffer, whose stale content only a brownout showed, is its first guest.
- The reclock: every gentle reclock runs free with 10 to 250 ppm of drift, which grades
  from colour-phase bands to a lean; a held one's drift is sized from its window
  (`tuning::LOCK_SLIP`); one beside a rolled rail holds its lines, its oscillator
  trimmed to the sagging rail's mean and the ripple counted in its wander. Its drift
  rate follows the severity, 9 to 3 Hz.
- The bus never bridges a pin into itself, its inverter and divider never drive D10 or
  D11 nor sit on a common bus, and patch resistors, which leave the frame nearly clean,
  are fitted in a quarter of gentle buses (three fifths before).
- A whole camera aims for one to three sections (one to four before), and a second
  story mixes in with a chance of 0.1 to 0.25; ribbon damage weighs 1.2 and the
  firmware 0.8. Over 100 rolls per band on three photographs, by eye: gentle rolls
  that look clean 44 to 20, broken rolls that bury their scene 19 to 5, wrecked
  frames flat, black or white 14 to 4 and with nothing of the scene 37 to 16.
- Names and descriptions in a photographer's words, each part named once: the camera
  words `Sensor`, `Lens` and `Memory` became `Clicker`, `Cam` and `Snapshot`, `Humming`
  and `Leaky` became `Rusty` and `Dented`; one phrase for the sensor (`a sensor heated
  to 121 °C with bad columns`) and one for the SDRAM (`a memory chip at 120 °C with pin
  a9 flickering low`); plain words for the CDS lag, the white balance, the tone curve,
  the mosaic phase and the JPEG quality; frequencies with two or three digits and their
  article.
- The bender's hands: the speed follows the severity like the wander, 0.2 to 1.5 Hz,
  and the wrecked wander reaches 0.65 of a knob's working span; the CDS lag, read in
  whole pixel periods, holds still (a hand on it flooded the frame green and back).
- The pinned bytes of `tests/random.rs` and `tests/drift.rs`.
- No golden changes.

### Stage 23e

Drift: the bender's hands on the knobs during a video.

#### Added

- `[drift]` in the preset (`preset::Drift`): `wander_frac` (0 to 1, default 0.1), how
  far each knob wanders either way as a fraction of its working span; `speed_hz`
  (above 0, at most 10, default 0.5), how often the hands take a new heading; `jog_hz`
  (0 to 10, default 0), the mean rate of jogs. Validated, written only when set, inert
  at `wander_frac = 0` and `jog_hz = 0`.
- `vcb_core::drift`: `Hands::new(camera, preset)` and `Hands::at(time_s)`, the preset
  as the hands hold it at a time into the take, and `drift::drifted`. Every knob the
  preset sets wanders around its value on a smooth (C1), zero-mean, band-limited track of
  its own, a Catmull-Rom spline through hashed points `1 / speed_hz` apart, on the knob's
  own scale over its working span (clean end to destroyed end) and within its bounds;
  jogs, a Poisson process of rate `jog_hz`, each move one switch, selector or probe to
  another setting on the camera's own pins. Values depend on the time alone (the same
  at any frame rate, after a scrub or a restart) and are the preset's at time 0, so
  frame 0 of a video is the still. A section the preset does not set, a field left to
  the camera and a knob at zero never move.
- `Simulator::drift_to(time_s)` applies the drifted preset through the kept
  reconfiguration before a frame, doing nothing for inert hands or unmoved knobs;
  `Simulator::held()` returns the preset in effect while `preset()` stays the one set.
- `random::Motion` and `Range::motion()`: each range says whether its field wanders,
  jogs or holds still during a take, with the reason for the fields held still (the
  unit's defects, soldered parts, the glass, the scene's NIR estimate, the leak's edge
  and light, `reaches_jpeg`, the exposure, the processor's settings).
  `random::DriftRanges` and `Ranges::drift()` give the `[drift]` fields' ranges; the
  roller does not roll drift yet.
- `vcb render-video` moves the knobs before every frame at `index / fps` of the output
  and says so on stderr; `vcb inspect` prints what a preset's hands do; `vcb render`
  notes that a still ignores `[drift]`.
- Tests (`crates/vcb_core/tests/drift.rs`, `vcb_cli`'s `cli.rs`): the section's reading
  and validation, inert hands byte-identical over a video and frame 0 the still's,
  every knob of a full preset moving and every other field still, nothing patched in,
  range containment with the preset resolving, smoothness at 30 fps, zero mean and
  independence, determinism, frame-rate independence, scrub and restart equality, one
  setting a jog on valid pins, pinned bytes. A bench, `cargo bench -p vcb_core --bench
  drift`.

### Stage 23d

The lab, a batch of rolled cameras in the gallery, and the bender's hands in the app.

#### Added

- The gallery's lab, a second grid of the overlay beside the presets (the *Lab* tab, or
  L): its row picks the severity (the Randomize bar's) and *Every family* or one
  family, and *Roll* (R) fills the grid with a batch of new cameras, each the next seed
  after the first, rolled through `vcb_app::roll` from the preset under edit (its
  readout and scene kept, as *New camera* keeps them). A batch is as many tiles as the
  grid shows without scrolling, at least 4 and at most 16: six landscape or eight
  portrait tiles at the opening size, six before the grid is first drawn. A tile shows
  the candidate's first frame from power-on, rendered as a preset's thumbnail behind
  every render, its rolled name and description. A click or Enter applies a candidate
  through the roll path (Back returns, it counts as unsaved; a kept one opens as its
  file); *Keep* (K) writes it to the preset folder under its rolled file stem, taking
  `-2`, `-3` and on when the name holds another preset, never overwriting, and marks
  the tile; × (Delete) discards it; *Keep all* and *Discard the rest* act on the
  batch. The batch survives closing the gallery, which opens again in the mode it was
  closed in; the filter and the arrows work as in the presets' grid.
- A Drift panel at the end of the inspector for `[drift]`: a switch, *Wander* (percent
  of a knob's working span), *Speed* and *Jogs*, read from the core's drift ranges, a
  line saying what they do, a die that rolls the hands alone and a reset. With a still
  loaded it is dimmed with a hint; with a video it lists the values the hands moved for
  the frame on screen beside the preset's, which the panels above keep showing.
- Play, the scrubber, a paused frame's previews and the video export move the knobs
  with the core's `Simulator::drift_to` at each frame's `index / fps`: a render job
  carries its frame's time and its reply where the knobs were held (`render::Hold`);
  the export renders through `export::Take`, `vcb render-video`'s loop.
- `random::roll_drift(seed, band)` in the core: a `[drift]` section rolled at the
  latent severity of a camera of the same seed and band, from a stream of its own, so
  no existing roll changes. The wander follows the severity, the speed is drawn
  between its ends, jogs come in a minority of rolls and at most about one every seven
  seconds (`random/tuning.rs`, for stage 23f to tune).
- *New camera* on a video, and the lab's candidates on a video, take the bender's hands
  from the camera's seed and band (`roll::Request::hands`); a "+ hands" label beside
  the button and the status line say so. `roll::Scope` gains `FamilyCamera` (a new
  camera of one family, for the lab) and `Hands` (the drift panel's die).
- `presets::keep`, which writes a preset under the next free name.
- `App::command` takes the lab (`Command::Lab`), a video frame, play and a roll of the
  hands; the offscreen screenshot takes `--lab`, `--lab-roll`, `--keep`, `--discard`,
  `--apply`, `--frame`, `--hands` and `--panel drift`.
- Tests: `lab` (a batch fills the grid in grid order and stays cached, a candidate's
  thumbnail is a background job keyed by the candidate and the first frame of a fresh
  camera, apply and Back, keep, a name clash, discard, keep all and discard the rest,
  the keys and the filter), `drift` in the app (the panel's round trip, its die, a still,
  play and the scrubber holding the knobs alike at each frame and where the core's
  hands hold them, the export's frames and file equal to `vcb render-video`'s loop,
  hands on a video's new cameras and candidates), and three roller tests in the core.
  The app's knob walk covers the drift knobs.

#### Changed

- At the window's narrowest the toolbar leaves out the pickers' "Camera" and "Preset"
  labels and the preset's description, so *Fit* and *1:1* no longer overlap *Gallery*.
- A gallery thumbnail names what it shows with `render::Subject` (a file or a lab
  candidate) instead of a preset entry; `render::Job` carries `time_s`.
- No golden changes.

### Stage 23c

The randomizer in the app: a Randomize bar, a die on every bend block, Back, and every
knob reading its range from the core's table; offscreen screenshots of the window.

#### Added

- A Randomize bar under the toolbar: the severity band (gentle, broken, wrecked,
  explore), *New camera* (N), which rolls a whole camera with `random::roll`, and the
  nine family buttons, which roll one family with `random::roll_family` and keep the
  rest. A new camera keeps the session's readout mode, resolution, long edge and
  orientation and the scene's settings; the JPEG quality and the noise seed are the
  roll's. It shows its rolled name in the preset picker as the file stem it would be
  saved under (`a520-warped-box-96 (unsaved)`), counts as unsaved until saved, and
  "Save preset" suggests that name. A family roll of a rolled camera writes its
  description anew under its name. The preset's description shows beside the picker.
- A die and a reset (↺) beside the name of every bend block and the processor panel.
  The die rolls the block alone at the bar's band (`random::roll_section`) and leaves
  every other byte of the preset; on a block that is off it switches the block on. The
  optics' filter and lens and the sensor's heat and damaged array, two blocks of one
  section each, take their own fields from the section's roll, trying the next seeds
  until the roll sets them. The reset switches the block off, returns it to the
  panel's fresh values and takes its fields out of the preset.
- *Back* (Cmd+Z) and *Forward* (Shift+Cmd+Z): the preset before the last roll, block
  reset or preset change and the one Back left, 64 steps; the app had no undo.
- The bar's *Seed* shows the last roll's seed; a typed seed, with Enter or ↻, repeats
  the last roll with it from the preset that roll started from.
- `vcb_app::roll`: one place that turns a roll request (scope, band, seed) into a
  preset, and the history, for stage 23d's lab to reuse; `App::command` carries out a
  roll, a band, a reset, back, forward, a preset file, a scroll to a panel or a block,
  and the gallery from outside the window.
- `vcb_app::offscreen` and `cargo run -p vcb_app --example screenshot`: the real app
  drawn offscreen by `egui-wgpu` into a texture and saved as PNG, with no display,
  window or surface, after the full render and the gallery's thumbnails have landed;
  it takes the photo, a preset, the window's size and scale, a panel or block to
  scroll to, the gallery, rolls, resets, back, and where the pointer rests.
- Tests: `randomize` (every knob drawn against the range table and every numeric field
  drawn, every shipped preset within its knobs, every block rolled on in every band,
  a die changing its block's fields alone, the band and family reaching the core,
  a new camera applied and rendered as unsaved, back and forward, the seed's repeat,
  resets, a die and a reset clicked, the gallery and the picker with a rolled preset),
  `offscreen` (skipped without a GPU), and the new shortcuts.

#### Changed

- Every knob of a bend and every processor setting reads its bounds, scale, smallest
  step, default and unit from `random::Ranges` through a `panels::Dial`, which adds the
  panel's display scale, unit and decimals; the knobs' literals are gone, and the
  sensor panel's copy of the trap capacity's default with them. The table's deviations
  apply: the AFE oscillators reach 30 MHz (they stopped at 1 MHz, short of
  `a520-carrier-clash`'s 13.6 MHz), the sensor's and the SDRAM's temperatures 150 °C,
  the HD lock's smallest step is 0.1 px (it was 1 px, above `a520-reclock-roll`'s
  window), and the noise-reduction and sharpening radii reach 20 and 10 pixels of the
  native width, fewer of a smaller frame (they reached 20 and 10 pixels of any frame).
- The range table (`vcb_core::random`) takes stage 22d's knobs for the fields of stage
  22b: the lateral colour turns 2 % either way, not 5 %; the defect densities show 0.1
  per MP as their smallest step, not 0.01; the trap capacity starts at 10 e, not 1 e.
  No roll changes. The core's hand-copied knob test (`every_panel_knob_lies_within_its_range`)
  goes; the app's knob walk replaces it.
- The inspector's tests click the strip within the inspector, since the Randomize bar
  names the families as the strip names its stages, and scroll to the blocks the bar's
  height now puts below the fold.
- `presets::Current::saved` is an `Option`; `Current::rolled` makes a roll's.
- No golden changes.

### Stage 23b

The roller on the command line.

#### Added

- `vcb roll --out <dir>` rolls random presets with `vcb_core::random` and writes one
  ordinary preset file each, named after the rolled camera (`a520-dusty-box-41.toml`),
  with its description and a first comment line giving the command that repeats it.
  `--family all|optics|sensor|readout|afe|bus|clock|power|memory|processor` (default
  `all`), `--severity gentle|broken|wrecked|explore` (default `explore`), `--seed`
  (default: drawn from the clock, from 1 to 999,999, and printed so the run can be
  repeated), `--count` (each roll takes the next seed), `--camera` (default `a520`) and
  `--camera-dir`. `--from <preset>` with `--family` or `--section` re-rolls that part of
  an existing preset and keeps the rest and its noise seed byte for byte, writing
  `<source>-<part>-<seed>.toml` with a description of what it now holds. Names are
  unique within a run, and a file of the same name holding a different preset is kept:
  the roll takes a suffix (`-2`). The output loads in `vcb presets`, `vcb sheet` and
  every other command.

### Stage 23a

The roller: a range for every bend field, and seeded, coherent random presets under
one latent severity (`vcb_core::random`).

#### Added

- `random::Ranges`, the range table for a camera: one `Range` for every field of every
  bend section, the `[sensor]` exposure, the `[isp]` overrides but the colour matrix,
  and `[readout] jpeg`, keyed by the field's path in the preset file
  (`bend.rail.load_ma`, `bend.memory.faults.pin`, `bend.optics.decentre_frac[1]`). A
  numeric range holds the knob's bounds and scale (linear, logarithmic, or logarithmic
  in the transfer efficiency's loss), a clean end where the look starts, a destroyed
  end where it nearly buries the scene, the default and the unit; a discrete one its
  settings with weights at either end and how many a roll picks; a switch its chance.
  The bounds are the app's knobs, the ends come from the shipped presets and the
  tuning notes; two ranges reach past their knobs, the AFE oscillators to 30 MHz (a
  carrier near half the pixel clock) and the sensor's and the SDRAM's temperatures to
  150 °C. A field added to a section fails to compile until it has a range.
- `random::roll(camera, seed, scope, band)`: a new camera, the whole of it from an
  archetype (the solder bridge, the dying battery, the heat gun, ribbon damage, the
  reclock, the open body, the card rot, interference, the knock, the firmware, and
  mixtures at higher severity) or one family's sections. One latent severity in the
  band (gentle 0.06 to 0.22, broken 0.38 to 0.66, wrecked 0.78 to 1, explore 0 to 1)
  sets every value along its range's curve with jitter, the weights of every
  discrete choice and the count of pins, faults, parts and sections. At most one, two
  or three compounding raw-domain circuits by severity. The preset's description
  starts with a two-word camera name, `"Dusty Box-41: a 118 °C sensor, a sagging rail
  with 12 Hz ripple."`.
- `random::roll_family` and `random::roll_section` rebuild one family's or one
  section's settings and leave every other byte, the seed and description included;
  `random::clear` resets a section. `Band`, `Family`, `Section` and `Scope` parse and
  print their names for the command line; `random::story` names a roll's archetype,
  `random::name`, `random::file_stem` and `random::describe` read, file and write the
  names and descriptions.
- Twelve sections: the eleven bend sections, `sensor` with the `[sensor]` exposure
  (a lowered substrate bias blooms only under a long exposure), and `processor`,
  `[isp]` with `[readout] jpeg`. Nine families: optics, sensor, readout, AFE, bus,
  clock, power, memory, processor.
- Every roll is deterministic across platforms: PCG streams from the roll seed, curves
  through `vcb_core::math`, values rounded through exactly rounded formatting.
- Tests (`tests/random.rs`): determinism and pinned bytes, a few hundred rolls across
  scopes and bands that validate, round-trip through TOML and render, the table's keys
  against every field of a full preset, every panel knob within its range, family and
  section rolls that leave the rest byte for byte, the compounding cap, severity
  growing from gentle to wrecked (mean distance from the clean render 22, 61 and 100
  levels on the tests' scene, sections 1.8, 2.8 and 3.8), values following their
  curves, names and descriptions. A bench, `cargo bench -p vcb_core --bench random`:
  a roll takes 5 to 10 µs.

#### Changed

- Nothing renders differently: no golden moves.

### Stage 22d

The models of stage 22b get their controls, three presets and the guide.

#### Added

- Optics panel: a *Lens* block with its own switch, the lens as the factory built it or
  reassembled. *Red shift* and *Blue shift* (−2 to 2 % of the half diagonal at the
  corner, linear, dimmed at the camera's `[lens] lateral_ca_frac` until moved) and
  *Decentre x* and *Decentre y* (−100 to 100 % of the half width and height, linear);
  a readout gives red's and blue's distance from green at the far corner in photosites
  of the native sensor. The filter's switch and the lens's share `[bend.optics]`: a lens
  reassembled with the filter seated writes `ir_cut_pulled_frac = 0`, so the lens
  knobs never pull the filter, and a lens-only section loads with the filter seated.
  A fresh lens has red 0.4 % out and blue 0.3 % in on a centred axis.
- Sensor panel: a *Damaged array* block with its own switch, the array intact or
  damaged: *Dead columns*, *Hot columns*, *Trap columns*, *Dead clusters* and *Hot
  clusters* (none, then 0.1 to 100 per megapixel of the native sensor, logarithmic) and
  *Trap capacity* (10 to 150,000 e, logarithmic, dimmed at the core's 500 until moved).
  A readout counts the defects the densities place on this unit's native sensor. The
  block shares `[bend.sensor]` with the sensor bend's heat and bias, each switch
  writing only its own fields. A fresh array has 1 dead, 0.5 hot and 1 trap column per
  megapixel and 2 clusters of each kind.
- Readout panel: *JPEG quality*, superfine, fine or normal, dimmed at the readout mode's
  own quality until picked (`[readout] jpeg`). The processor panel's JPEG encoder shows
  the quality in effect, the preset's or the camera's.
- Processor panel: *Mosaic phase*, a choice among the four Bayer layouts named as the
  processor reads the sensor (RGGB, GRBG, GBRG, BGGR on the A520), dimmed at the
  sensor's own (`[isp] cfa_phase`), with a hint saying what the processor makes of it.
  The white balance and auto-exposure mode rows gain tooltips.
- The strip lights the scene for a reassembled lens, the sensor for a damaged array,
  the processor for a mosaic phase, and the JPEG for a picked quality, leading to the
  Readout panel; a compressed buffer in the bent memory still comes first.
- Presets `a520-zipper` (the processor one row off the mosaic under grey world: a
  green-magenta maze), `a520-broken-panel` (dead, hot and trapping columns, dead and hot
  clusters) and `a520-tourist` (Normal JPEG quality and a decentred lens with lateral
  colour, the filter seated), with goldens and `docs/research/stage22-tuning-notes.md`.
  35 presets in all.
- Tests: `stage22_panels` in `vcb_app` (load, apply, reset, the inert states, the
  lens-only and defects-only sections, byte-for-byte round trips of the new presets,
  clicks on the new choices, the strip, the readouts, the trap capacity's default
  against the core's, the running camera kept through every new knob).

#### Changed

- `panels::override_choice` takes a tooltip.
- `ReadoutPanel::show` takes the camera, for its JPEG quality.
- `README.md`, `docs/USER-GUIDE.md` (the new controls, `--jpeg`, three walkthroughs)
  and `docs/research/legacy-presets-audit.md` (section 3, items 2 to 5 built).
- No golden changes but the three new ones.

### Stage 22c

The fix round: previews and thumbnails show the transfer loss and the CDS echo of the
full render, and the gain modulation tilts.

#### Fixed

- The transfer-loss trail counts the camera's own rows. It kept its length in lines,
  so on a small sensor it reached further across the frame: about 8 times on a 300 px
  thumbnail and 14 times on the goldens' 120 rows. A virtual row now stands for its
  share of the native rows, keeps the native split of the deferred charge between the
  mosaic's two rows (one reservoir per colour), and passes the rest on at the native
  pace, so the trail's extent across the frame agrees within 2 % at every size.
- The movie readout's trail: the rows between the kept pairs travel as empty packets
  that the horizontal register sums into the next read line, as Sony's line-decimated
  readouts do (their smear grows by the packets summed per line), so the trail keeps
  the still's extent instead of running four times longer. The first row of each pair
  collects most of it.
- `[bend.afe] cds_lag_px` counts periods of the camera's own clock at every
  resolution, as the reset gate's `hold_px` does, and a smaller sensor's late sample
  reads the mosaic colour the native lag reaches, interpolated along the line. A
  preview showed a wider echo, and an even lag could turn odd on it.

#### Added

- `phase_skew` on `[bend.afe] gain_mod`, the extra phase step per line it has on
  `inject`; 0 leaves the gain level as before. A *Phase skew* knob beside *Depth* in
  the AFE panel's gain modulation.

#### Changed

- `a520-carrier-clash`: one carrier drives the input and the gain, at 13.62 MHz with
  the skew 0.01 on both and the legacy's depth 0.25, in place of a 30 Hz square on the
  gain. `a520-a540-melt` and `a520-reset-ghost` keep their values; their headers say
  what previews and movies show now.
- Every golden changes, since every preset has the camera's transfer loss. 28 move at
  rounding level, a mean change under 0.1 of a level and at most 9 levels, but for 21
  contour pixels of the bus bend in `a520-hpf` (up to 176 levels) and 4 in `a520-inv`
  (15), and `a520-strip-repeat`, whose scan moves 12 % of its pixels by a few levels
  and 53 by up to 29. `a520-a540-melt` (the trail no longer washes the 120-row
  frame), `a520-reset-ghost` (a rim of 0.7 pixels for the old 10) and
  `a520-carrier-clash` (retuned) change as intended, and `a520-card-rot`, whose
  contact now hits other bytes of the scan, shows other shifted blocks and tints.
- `docs/ARCHITECTURE.md` explains the clean camera's red and blue excess far from the
  register: the trail carries charge into the other mosaic row, whose larger
  white-balance gain develops it as colour.

### Stage 22b

Four small physical models in the core: the JPEG quality, the processor's mosaic
phase, the lens's lateral colour with a decentred element, and a damaged CCD.

#### Added

- `[readout] jpeg` (`"superfine"`, `"fine"` or `"normal"`): the quality the camera
  writes, one of its own tables, in place of the readout mode's, as the photographer
  picks it in the menu. It reaches the direct round trip and the compressed buffer's
  scan alike; on the tests' gradient scene the normal tables write a fifth of
  superfine's scan, with block edges stepping 2.4 times the steps within. An unknown
  name fails to parse, naming the three. `vcb render`, `render-video`, `sheet` and
  `inspect` take `--jpeg`.
- `[isp] cfa_phase = [dx, dy]`, each 0 or 1: the processor takes the site at `(x, y)`
  for the colour the sensor has at `(x + dx, y + dy)`. Its white balance, demosaic,
  grey world and servos act on the wrong sites, the sensor and the AFE keep the true
  mosaic. `[1, 0]` and `[0, 1]` develop a maze under a magenta cast, `[1, 1]` swaps red
  and blue. The metering measures what the processor believes: grey world takes the
  cast back and keeps the maze, and scene auto-exposure weighs the channels as the
  exposure servo's believed means do, so the servo does not jump after a scene-metered
  first frame. `[sensor] cfa` accepts the four Bayer phases, `RGGB`, `GRBG`, `GBRG` and
  `BGGR`.
- `[lens] lateral_ca_frac = [red, blue]` in the camera file: the red and blue images'
  shift against green at the corner as a fraction of the half diagonal, applied in the
  scene stage by scaling the red and blue planes about the optical axis through a
  six-tap Lanczos window, sharp at sub-pixel shifts and the same fraction at every
  sensor size. The A520's figure is unmeasured (Imaging Resource saw only very faint
  colour in the wide-angle corners), so the camera keeps 0, PROVISIONAL, and no golden
  changes.
- `[bend.optics] lateral_ca_frac` (replacing the camera's, a missing or swapped
  element) and `decentre_frac = [x, y]` (the optical axis off the frame's centre in
  half widths and heights): the fringes widen towards the far side and the vignetting
  centres on the axis. The near infrared takes red's magnification. A preset that
  bends only the lens sets `ir_cut_pulled_frac = 0`, since the section's default
  removes the filter.
- CCD defects in `[bend.sensor]`, per megapixel of the native sensor:
  `dead_columns_per_mpix` (a blocked vertical register, dark from the defect to the
  edge away from the readout), `hot_columns_per_mpix` (a leaking register site, bright
  over the same rows, following the temperature), `trap_columns_per_mpix` with
  `trap_capacity_e` (a trap that takes up to its capacity of every packet and releases
  it slowly: dark in the shadows, trails behind highlights) and
  `dead_clusters_per_mpix`, `hot_clusters_per_mpix` (a few adjacent photosites dead or
  hot). The defects are hashed from the camera's `unit_seed` on the native sensor and
  drawn at the same fractions of the frame, one photosite or column wide, at every
  sensor size, so a 300 px render shows the native render's defects; they stay columns
  in the movie readout.
- Tests: `jpeg_quality`, `cfa_phase`, `lens`, `defects` and `stage22_plumbing` in
  `vcb_core`, a CLI test of `--jpeg`; bench cases for each model.

#### Changed

- Nothing for existing presets: every new setting is inert by default, and all
  goldens keep their bytes.

### Stage 22p

The same bytes on every platform.

#### Changed

- Every transcendental function in the simulator, the CLI and the app's panels comes
  from the new `vcb_core::math` module, thin functions over the pure-Rust `libm` crate
  (0.2.16). The `f32` and `f64` methods it replaces call the platform's maths library,
  whose last bit differs between Linux, macOS and Windows, so a render could differ by
  a level between them. `clippy.toml` disallows every float method of unspecified
  precision, with a reason that points at the module, so the lint gate catches a new
  call. `math::powi` multiplies in a documented order. The app's icon and viewport zoom
  keep the platform's maths, since they reach only the screen.
- The Gaussian noise draws take their cosine from `math::cos_turns`, an exact
  reduction of the 24-bit uniform's turn and short polynomials, within one unit in the
  last place. Whole frames take the same time as before; the sensor stage is about
  4 % faster.
- Two goldens change by a level or two in one JPEG block each: `a520-hot-board`, whose
  old hash held only on Linux, in 38 pixels of one 8 by 8 block, and
  `a520-ground-loop`, where one developed pixel moves by a level and the JPEG round
  trip spreads it over 78 pixels of one 16 by 8 block, two of them by two levels. The
  other 30 goldens keep their bytes.

#### Added

- Tests that pin results of `vcb_core::math` and a few Gaussian draws to exact bits,
  that a render on one thread gives the golden bytes, and that `vcb render`
  reproduces two golden frames through the files in the profile the tests run in.

### Stage 22a

The previews' look in a full render: a small virtual sensor on demand.

#### Added

- A long-edge limit for the match-input resolution, `[readout] long_edge` (16 to
  8192 pixels; an error with `resolution = "native"`, whose sensor is the camera's
  own). The virtual sensor takes the input's aspect fitted into that many pixels on
  its long side, rounded to even; the scene stage area-averages the input onto it as
  onto the native sensor, and the whole chain, the processor and the JPEG run at that
  size, with the native line time and frame period. The bends are sized in sensor
  pixels and line periods, so a still rendered at 720 pixels shows them at the scale
  the previews do. The limit never enlarges: an input within it, and every preset
  without it, renders the same bytes as before, and the goldens are unchanged. A new
  long edge rebuilds the running simulator only when the sensor's size changes.
- The Readout panel's *Long edge* knob, logarithmic from 160 to 4096 px with an off
  position, enabled at match input and dimmed at native, where it keeps its setting
  for the next switch back. The panel's derived readout names the limit with the
  sensor it leaves, and the status line shows the full render at that size. A preset
  limited to 720 px or less needs no preview: its full render is preview-sized and
  is shown at once; previews of a longer limit still reduce to 720 px.
- `--long-edge <px>` for `vcb render`, `render-video`, `sheet` and `inspect`, which
  also takes `--mode`, `--resolution` and `--seed` now; it switches the preset to
  match-input unless `--resolution` says otherwise, and `--resolution native` drops a
  preset's limit. `vcb inspect` prints the limit on the resolution line and the
  sensor it leaves.

### Milestone 5: the preset gallery

The JavaScript version's gallery in the app: every shipped preset rendered live on
the loaded image and picked by eye.

#### Added

- The preset gallery, opened with G or the Gallery button beside the preset picker:
  a grid over the image of every preset in the preset folder for the current camera,
  each a 300-pixel thumbnail of the loaded image (the chosen frame of a video)
  rendered through it, with its name and description under it. A filter box keeps
  the presets whose name, description or bend sections hold every word typed; the
  arrows move the selection, Enter or a click applies the preset as the preset
  picker does and closes the gallery, Escape or G closes it. A preset that cannot
  be read or rendered shows its error in its tile.
- Thumbnails rendered by the render worker as background jobs, one at a time and
  only while no preview or full render waits, so the editor keeps its speed while
  the grid fills in. Each is frame 0 of a fresh simulator at match-input resolution
  on the scene cropped and reduced as a preview is, so the camera under edit keeps
  running untouched; about 10 ms each, a quarter of a second for the 23 presets shipped at the time (32 now)
  presets on the sample. They are cached per preset file, camera and scene, and
  dropped when the scene or the preset file changes.
- An optional one-line `description` at the top of a preset, at most 200
  characters, kept by the app's writer and printed by `vcb presets` after the bends
  as `description="…"`.
- A description on every shipped preset, taken from its header: what the bender did
  and what it looks like.
- Seven presets after the JavaScript gallery's physics presets, made with the bends
  the chain already has, each with a golden frame and tuned by eye
  (`docs/research/milestone5-tuning-notes.md`): `a520-cloud-solarizer` (the bus bend
  from D11 alone into D10 through a 10 nF capacitor: pastel lavender skies, an orange
  horizon, clean midtones), `a520-dc42-solarize` (D11 to D8 on one common bus through
  62 Ω patch resistors: solarised rainbow skies and speckle), `a520-ground-loop` (50 mV
  of 50 Hz hum at the AFE input: bands along the readout lines, rolling in a movie),
  `a520-carrier-clash` (a square carrier near half the pixel clock, tilted by
  `phase_skew`, and a 30 Hz square on the gain: tilted colour moiré and pumping
  gain), `a520-reset-ghost` (the CDS reset sample ten pixels late, 85 %: a dark
  embossed relief with negative trails), `a520-a540-melt` (a transfer efficiency of
  0.99 with vertical clock stalls: magenta drips and stalled stretches) and
  `a520-a530-warp` (horizontal register glitches: sheared bands, the odd ones in false
  magenta).

### Milestone 4: the rest of the bender's reach

The bends a bender makes on the sensor itself and on its reset gate, on the
frame-buffer SDRAM's data pins and its heat, on the compressed JPEG it buffers, on the
AFE's serial programming link and on the body's seal against light, each modelled in
the stage whose hardware it changes, with presets tuned by eye.

#### Added

- The sensor bend, `[bend.sensor]`, in the sensor stage: the CCD's `temperature_c`
  and its `substrate_v`. Heat raises the dark current by the Arrhenius rule, doubling
  every `dark_doubling_c`, with its spread over the photosites and the hot photosites;
  raises the read noise; and lights the output amplifier's glow at the corner the
  readout samples first. The optical-black photosites share the temperature, so the
  black clamp removes the mean dark and the heat shows as grain, hot crosses and the
  glow. A raised substrate bias shrinks the well, so highlights clip; a lowered one
  deepens it and takes the overflow drain's capacity away, so highlights bloom along
  their columns and the movie shutter's smear grows.
- The reset bend, `[bend.reset]`, in the AFE's correlated double sampling: missed
  runs of reset pulses (`drop_hz`, `hold_px`) and weak pulses that clear only
  `reset_frac` of the floating diffusion's charge. The diffusion carries its charge
  across pixels, lines and frames; the CDS cancels what is left until it uses up the
  output stage's swing, after which packets read black, so bright runs end in black
  and a weak reset solarises a bright sky.
- The SDRAM's data pins and heat, in the memory stage's `[bend.memory]`:
  `[[bend.memory.data_faults]]` on the data lines `d0` upward, stuck `low` or `high`,
  `bridge`d, or marginal like the address contacts. A word holds the processor's
  integer sample with its black level, so a stuck line acts on one bit of every
  sample after the black clamp: stuck high it lifts black by the bit's weight and
  posterises, stuck low it folds the highlights down; a marginal contact leaves its
  bit in the word until the next write, so a stale word read back clean still shows
  it. The A520's pins `d10` to `d15` carry no sample bit and change nothing. The
  SDRAM's `temperature_c` shortens its cells' retention, log-normal around a median
  that halves every `retention_halving_c`; a cell that cannot outlast the refresh
  period reads its leakage state, true cells falling to 0 and anti cells rising to 1
  by the SDRAM row, the same cells in every frame: a hot board shows single bright and
  dark sites from about 105 °C and loses a fifth of its samples at 120 °C.
- The serial bend, `[bend.serial]`, in the AFE: a noisy contact on the SDATA line over
  which the processor rewrites the AFE's registers in every vertical blanking (the
  control word, the VGA gain, the four `PxGA` pixel gains, the clamp level), each bit
  flipping with probability `bit_error`. A flipped data bit sets a wrong gain, tint or
  pedestal for the frame, or tristates the outputs; a flipped address bit lands the
  write on another register or loses it, and the intended register keeps the last
  frame's content until a clean write. The registers are AFE state, carried across
  frames; a clean write restores the camera's exact values.
- The light leak, `[bend.leak]`, in the sensor stage: light entering behind the lens
  from one `edge`, `radiance` times reference white at the opening and falling by
  `1/e` over `spread_frac` of the frame, with its `colour` and its near infrared
  `nir`, which reaches the dyes through `[sensor] nir_response` since the IR-cut filter
  is bypassed. Its charge joins the scene's before the well, so it clips, blooms and
  smears like scene light, and in still mode it smears alone, the mechanical shutter
  blocking the scene but not the leak. Scene auto-exposure meters it and stops the
  scene down for it within its two stops.
- The JPEG's entropy-coded scan in the codec: baseline Huffman coding through the
  standard's Annex K.3 tables (PROVISIONAL), MCU by MCU with DC differences, zigzag
  runs, byte stuffing and, with `[jpeg] restart_interval`, restart markers; and a
  decoder that reads a damaged scan as libjpeg does: out of step after a flipped bit,
  MCUs shifted and DC predictions drifting into tints, grey after a stray marker or
  the end of the data, back in step at the next restart marker. The coding is exact:
  without damage the frame is the direct round trip's, byte for byte.
- The compressed buffer in the frame-buffer SDRAM: with `[bend.memory] reaches_jpeg`
  the scan is written at `[memory] jpeg_base` after the frame's development, two
  bytes a word, and read back a frame later by the card writer, through the same
  address and data faults, marginal contacts and hot cells as the raw. Every data pin
  carries scan bits, `d10` to `d15` included; on the A520 at native still size `a11`
  reaches the scan and leaves the raw alone. The switch defaults to off
  (PROVISIONAL: the A520's memory map is unknown, and the Fujifilm S9000's bend left
  its files readable), so the milestone 3 and stage 19 presets keep their looks.
  `Simulator::scan_len` reports the length of the last scan that took this path.
- Camera values for the JPEG buffer: `[memory] jpeg_base` 2^22 words and `[jpeg]
  restart_interval` 0, both PROVISIONAL; the interval must fit a file's 16-bit DRI.
- Camera values in `cameras/a520.toml`: `[sensor]` `reference_temp_c` 25 °C,
  `dark_doubling_c` 6, `read_noise_per_c` 0.003, `amp_glow_e_per_s` 1.0,
  `amp_glow_radius_frac` 0.15, `substrate_v` 12 V, `full_well_frac_per_v` 0.25,
  `drain_loss_v` 2 V and `dark_nonuniformity` 0.3, and `[afe] fd_swing_v` 0.6 V,
  graded by confidence, most of them PROVISIONAL.
- Camera values for the stage 19 bends: `[memory] data_pins` 16, `reference_temp_c`
  25 °C, `retention_s` 128 s, `retention_halving_c` 10, `retention_spread` 0.5 and
  `refresh_ms` 64, and `[afe] serial_data_bits` 24, `vga_bits` 10, `vga_min_db` 6,
  `vga_db_per_code` 0.0351, `pxga_bits` 6, `pxga_max_db` 18, `clamp_bits` 8 and
  `pxga_gain_db` [0, 0, 0, 0], with their confidence letters; the camera's gains and
  pedestal must fit their registers.
- In the app, a "Sensor bend" block on the Sensor panel (temperature in °C and
  substrate bias in V, dimmed at the camera's values, with readouts of the dark
  current's multiple and the full well) and a "Reset gate" block on the AFE panel
  (missed pulses per second, run length in pixels, reset strength in per cent, with
  the swing and the packet size a weak reset shows on); the strip lights Sensor and
  AFE for them; every knob keeps the circuit running. Guide sections for both.
- In the app, a data-pin grid (d0 to d15, the pins without a sample bit dimmed) and a
  retention temperature on the Memory panel, with readouts of the median retention
  and the share of cells and samples that leak; a "Serial link" block on the AFE
  panel (bit error per thousand bits, with the bits a frame, the corrupted writes a
  frame and the share of frames that take one); a "Light leak" block on the Sensor
  panel (edge, radiance, spread, colour and near infrared, with the glow's reach in
  photosites and what is left at the far edge). The strip lights the stages they
  bend; every knob keeps the circuit running. Guide sections for all three.
- In the app, a "Compressed buffer" switch on the Memory panel, under the retention
  block: untouched, or in the bent chip (`reaches_jpeg`). The strip lights the JPEG
  stage while it is thrown, and throwing it keeps the circuit running.
- Four presets: `a520-heat-gun` (mottled shadows and hot crosses in daylight, the
  readout corner's glow on a dark, long exposure), `a520-substrate` (highlights that
  bloom along their columns), `a520-reset-drag` (bright runs ending in black streaks,
  a solarised sky) and `a520-hot-reclock` (the loose-sync oscillator on a hot, grainy
  sensor).
- Five presets for the stage 19 bends: `a520-stuck-bit` (data line d6 stuck high:
  posterised, black lifted), `a520-hot-board` (the sensor and the SDRAM under one heat
  gun at 120 °C: grain, hot crosses and a fifth of the samples' bits lost),
  `a520-serial-noise` (one bit in a hundred of the AFE's serial link flipped: a frame
  in five flashes a gain, a tint, a green maze or a dropped output; seed 17's still
  shows a green maze), `a520-light-leak` (a daylight leak glowing pink from one edge
  over a scene auto-exposure stops down) and `a520-open-body` (the full-spectrum
  optics with daylight through red plastic under grey-world balance: a peach glow
  under a teal sky).
- Two presets for the compressed buffer: `a520-card-rot` (a marginal contact on data
  line d13, which carries no sample bit, so the raw stays clean while the scan loses a
  bit where it closes: the picture holds, then a seam of broken blocks and a shifted,
  green-tinted copy of the scene drifting dark) and `a520-strip-repeat` (a marginal
  `a11`, above the still raw: the raw stays clean while the scan's bursts read across
  the contact's change find the raw, which breaks into bars, or the last frame's
  scan, which repeats strips of the picture shifted along the rows).
- Tests of both bends' physics, replay and reconfiguration (`sensor_bend`, `reset`),
  golden frames of the four presets, and benchmarks of the sensor with a hot and a
  drainless CCD and of the AFE with a weak, flaky reset gate.
- Tests of the stage 19 bends' physics, replay and reconfiguration (`memory`, `serial`,
  `leak`, `stage19_plumbing`), golden frames of their five presets, and benchmarks of
  the frame buffer with stuck and marginal data pins and a hot SDRAM, of the AFE with
  bit errors on its serial link at 0.003 and 0.03, and of the sensor with a light leak.
- Tests of the scan's coding and decoding rules (`huffman`), of the scan in the SDRAM
  (`jpeg_buffer`) and of the path through the chain (`jpeg_path`: the switch off
  renders as before, on without a fault byte for byte as the direct round trip, a
  marginal data contact damages the frame from its first flipped byte, replay from
  reset, the switch kept on a running camera), golden frames of the two presets, and
  benchmarks of the coder and decoder, of the scan through the SDRAM and of whole
  frames through the compressed buffer.
- `docs/research/milestone4-tuning-notes.md`, how the presets were chosen and what
  the sample could not show, with a stage 19 section on the five new presets and the
  SDRAM's retention spread, and a stage 20 section on the compressed buffer's two.

#### Changed

- The dark current gains its own spread over the photosites, `dark_nonuniformity`,
  beside `dsnu_e`, which stays the readout chain's fixed offset pattern; at the
  reference temperature it moves eleven goldens by at most 4 codes. The simulator
  applies the sensor's read-noise rise to the AFE's read noise.
- `vcb presets` names the sensor, reset, serial and leak bends.
- `docs/ARCHITECTURE.md` describes the five bends, the reset and serial streams, the
  diffusion's charge, the AFE's registers and the SDRAM's cell masks, the new
  configuration, their cost and their limits; the README lists the presets.
- The codec quantises to integer coefficients, from which the scan is coded; the
  frames are those of the former floating-point round trip, byte for byte.
  `docs/ARCHITECTURE.md` describes the entropy coder, libjpeg's decoding rules and the
  compressed buffer.
- The existing golden frames are unchanged by the new presets: fourteen by stage 18's
  four, eighteen by stage 19's five, twenty-three by stage 20's two.

### Milestone 3: the bends from the old presets' spirit

The legacy JavaScript presets' looks return as physical models in the stage whose
hardware each bend changes; their normalised knobs become bench quantities and their
coin flips circuits with memory.

#### Added

- The IR-cut filter removal, `[bend.optics]`, in the scene stage: the hot mirror slides
  off the top `ir_cut_pulled_frac` of the sensor behind an out-of-focus shadow, and the
  scene's near infrared, estimated from its linear colours (`nir_weights`, raised on
  foliage by `foliage_nir`, off by default, and scaled by `nir_scale`), defocused and
  added to every dye. Scene auto-exposure and white balance react unchanged, so the
  full-spectrum look comes out of the chain.
- The supply rail, a new `power` stage and `[bend.rail]`: one 3.3 V rail behind the
  source impedance and decoupling, loaded by a steady current, Poisson load spikes and
  the bus bend's own current, with ripple on the source, computed per readout line in
  closed form and carried across frames. The AFE's reference and pedestal follow it,
  and below its lockout the AFE holds its last word and then restores its pedestal;
  the bus drivers, 74HC gates and latch threshold scale with it, and the gates float
  below their minimum supply; the processor browns out for the rest of the frame.
- The master-clock reclock, a new `capture` stage and `[bend.clock]`: the timing
  generator and AFE run from an oscillator at `osc_mhz`, wandering by `drift_ppm` at
  `drift_hz` and following the rail by `ppm_per_v`, while the processor keeps its
  crystal, generates VD and latches the bus on its own clock, with optional HD
  re-synchronisation within `hd_lock_px`. `Timing` carries both clocks:
  `pixel_period_s` and `clock_ratio` for the sensor side, `dsp_pixel_period_s` and
  `frame_period_s` for the processor.
- The SDRAM address-line bend, a new `memory` stage and `[bend.memory]`: the clamped raw
  is written to the frame buffer in readout order and read back a frame period later
  through physical address pins, each carrying a column and a row bit, stuck `low` or
  `high`, `bridge`d, or marginal (`on_frac`, `switch_hz`); the SDRAM keeps its content
  across frames and reconfigurations.
- The connections between the bends: the rail drives the reclocked oscillator; a
  processor brownout stores no more rows, so the frame buffer shows what it held there;
  the processor's black clamp corrects only within `[isp] clamp_range`, so a
  locked-out AFE's held word keeps its colour.
- Camera values in `cameras/a520.toml`: `[power]` (`rail_v` 3.3 V, `source_ohm` 0.5,
  `decoupling_uf` 47, `quiescent_ma` 60, `afe_uvlo_v` 2.7 V, `logic_min_v` 2.0 V,
  `dsp_brownout_v` 2.4 V, `afe_restart_lines` 3), `[memory]` (`column_bits` 9,
  `row_bits` 12, `bank_bits` 2, `raw_base` 0, a 128 Mbit x16 SDRAM),
  `[sensor] nir_response` [1.0, 0.55, 0.5], `[lens] nir_defocus_frac` 0.003 and
  `filter_edge_blur_frac` 0.06, and `[isp] clamp_range` 128, graded by confidence,
  most of them PROVISIONAL.
- Ten presets: `a520-full-spectrum` (the washed full-spectrum photograph),
  `a520-chlorophyll` (aerochrome-ish, foliage glowing), `a520-full-spectrum-hpf` (the
  HPF bend on a full-spectrum camera), `a520-brownout` (breathing bright bands),
  `a520-sieve` (clustered rows dying into solid colour), `a520-dying-battery` (lockout
  stripes, then the frame buffer's earlier content below the brownout),
  `a520-loose-sync` (a held picture that shears and snaps back), `a520-reclock-roll`
  (travelling tears and colour-phase bands), `a520-s9000-tear` (torn bands and stale
  frames) and `a520-mirror-bank` (one solid row pin, a crystalline repeated band).
- Tests of the four bends' physics, replay and reconfiguration (`optics`, `power`,
  `capture`, `memory`, `milestone3_plumbing`), golden frames of the ten presets, and
  benchmarks of `power::track`, `capture::reframe` and `memory::bend` with a bent case
  for each new stage, the scene with the filter removed and the AFE on a sagging rail.
- `docs/research/milestone3-tuning-notes.md`, how the presets and camera values were
  chosen.

#### Changed

- The AFE runs from the rail instead of an ideal supply; on a nominal rail it gives the
  same bytes.
- Sub-line analog constants scale with the processor's period, so a reclocked sensor
  clock leaves them fixed in seconds and a slower oscillator settles more per pixel;
  the AFE's oscillators advance VD to VD over the processor's frame period, and the
  smear's readout time stops at VD.
- `vcb presets` names the new bends and `vcb inspect` the timing generator's clock
  beside the native one; `Simulator::set_preset` keeps the rail, the oscillator's
  drift and the SDRAM's content through any change of the new sections.
- `docs/ARCHITECTURE.md` describes the power, capture and memory stages and the optics
  step, the two clocks, the new seeds and state, and the new configuration; the README
  lists the presets.
- The four existing golden frames are unchanged.

### Milestone 2: the desktop app

#### Added

- `vcb_app`, the desktop app (`vcb-app`): viewport with fit, zoom, pan and
  hold-to-compare; a render worker with latest-wins coalescing, reduced previews
  while dragging and full native renders on release; a readout panel; the bus bend
  as a front panel after the schematic; camera discovery, preset load and save,
  image and first-video-frame input, image export.
- `Simulator::set_preset` and `Simulator::set_scene_size`, which reconfigure a running
  simulator and keep buffers and analog state where the readout geometry and the bus
  wiring allow, with the accessors `preset`, `camera`, `scene_size` and
  `exposure_scale`. Both return a `Reconfigured`: `Kept`, flagging a bus bend returned
  to power-on and a servo that forgot its value, or `Rebuilt` after a new geometry.
- Physical exposure: `[sensor] nominal_exposure_s` (1/125 s on the A520,
  PROVISIONAL) is the exposure at which reference white fills `white_fraction` of the
  well, and the collected charge scales with `exposure_s / nominal_exposure_s`, so a
  longer exposure brightens and clips, raises the dark charge and lowers the smear
  relative to the signal. Auto-exposure scales on top of it and compensates a changed
  time within its two stops; `sensor::Params::white_e` gives reference white's charge.
- `[movie] exposure_s`, the electronic shutter's integration time, at most `1 / fps`
  (1/125 s on the A520, PROVISIONAL).
- The preset's `[sensor]` section with an optional `exposure_s`, which replaces the
  camera's exposure in either readout mode (limited to one frame period in movie mode)
  and takes effect through `set_preset` without a rebuild.
- Bus line capacitance and driver slew, `[adc] line_pf` and `driver_slew_v_per_us`
  (15 pF and 600 V/µs on the A520, PROVISIONAL): the image processor latches each
  line's actual voltage, which can be mid-transition.
- Lagging auto-exposure and auto-white-balance servos, `ae_mode = "servo"` and
  `[isp] wb = "servo"` with `ae_tau_s` and `wb_tau_s`, metered on the bent raw of
  the previous frame; the preset's `[isp]` can set `ae_mode`, `ae_tau_s` and
  `wb_tau_s`.
- Tests of reconfiguration (`interactive`) and of the servos (`servo`), and the line
  capacitance experiment in `docs/research/a520-tuning-log.md`.

#### Changed

- Native is the default sensor resolution; match-input stays as the explicit option
  for large exports.
- The bus circuit's sub-step is the exact response of its network to the sources held
  over it, and a pixel period in which the gate and the protection diodes hold is
  evaluated in closed form.
- The HPF and INV golden frames, which the line capacitance and slew move in a few
  percent of their pixels.
- The movie readout integrates for `[movie] exposure_s` instead of a whole frame
  period: the same brightness, about eight times the smear relative to the signal
  at 15 fps and an eighth of the dark charge. The still goldens are unchanged.
- A servo that the preset turns off forgets its value at once, so the next frame is
  exposed and balanced as the new setting says, not by the stopped servo.
- `docs/ARCHITECTURE.md` describes `vcb_app` among the crates, physical exposure and
  what reconfiguration reports.

### Milestone 1: the validated core

The project is rewritten in Rust as a physical simulation of a circuit-bent CCD
compact camera. The JavaScript editor it replaces is tagged `v0.1.0-js` and kept on
the `legacy-js` branch; its presets and stylised effect modules do not carry over.

#### Added

- `vcb_core`, a sans-I/O, deterministic simulation library: scene preparation with
  highlight reconstruction and vignetting, an interline CCD sensor (shot noise,
  fixed-pattern noise, hot photosites, anti-blooming, smear), still and line-skipped
  movie readout with charge-transfer trails and clock faults, an oversampled analog
  front end (CDS, 1/f read noise, injected oscillators, gain modulation, bandwidth and
  slew), a 12-bit ADC, the A520 data-bus bend as a nodal circuit simulation (DIP
  source bank, coupling capacitor, pot on node F or S, 74HC00 inverter, 74HC74
  divider, input clamp diodes, target selector, DSP latch), the image processor
  (black-clamp loop, white balance, Malvar demosaic, colour matrix, tone curve, noise
  reduction, sharpening) and a JPEG model with the measured Canon tables.
- A time and resolution model that keeps the look independent of the input size.
- `vcb_io`: image decode and encode with EXIF orientation, and video through
  `ffmpeg` pipes.
- `vcb_cli`: the `vcb` command with `render`, `render-video`, `sheet`, `inspect` and
  `presets`.
- `cameras/a520.toml`, the Canon PowerShot A520 in physical units, its values graded
  by confidence and traced to their sources, and the presets `a520-clean`, `a520-hpf`,
  `a520-div` and `a520-inv`.
- `scripts/validate-a520.sh`, which builds the comparison sheet against the reference
  photos of a real bent A520.
- Integration tests of physical behaviour and determinism, golden-image hashes of the
  four presets, and divan benchmarks of every stage.
- `docs/ARCHITECTURE.md`, `docs/PLAN.md`, `docs/RUST-GUIDELINES.md` and
  `docs/POST-STAGE.md`.
