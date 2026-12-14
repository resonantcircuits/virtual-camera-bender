# Stage 22 tuning notes (stage 22d)

Tuning of the three presets that use the models of stage 22b
(`docs/research/legacy-presets-audit.md`, section 3, items 2 to 5): `a520-zipper` on the
processor's mosaic phase, `a520-broken-panel` on the CCD's column and cluster defects,
and `a520-tourist` on the JPEG quality and the lens's lateral colour with a decentred
element. Only presets, goldens, the app's controls and documents changed in this stage,
no model and no camera value. As in milestones 3 to 5 (`milestone3-tuning-notes.md`,
`milestone4-tuning-notes.md`, `milestone5-tuning-notes.md`) no reference photos exist
for these faults, so every judgement is by eye: on `samples/sample-01.jpg` at native
still resolution (crops at 1:1 and at four times), at `--long-edge 300` (the gallery's
thumbnail size), and on a movie frame (`--mode movie`, 480 x 640). The sample is the
portrait lake under a clear sky with a dead tree; its sensor columns run across the
upright frame and its readout lines up and down it. Round sheets lived in the
session's scratch space and are not committed.

The legacy presets' descriptions were the brief for the look, never the method: the
legacy modules worked on knobs normalised to the frame, the chain on photosites,
electrons, fractions of the half diagonal and the camera's own JPEG tables.

## Processor: `a520-zipper`

**Zipper Mosaic** (legacy: `bayerFault` with `phaseError` 3, a diagonal misalignment,
and `zipper` 0.6, "misaligned demosaic: green-magenta checkerboards and zipper edges").
In the chain a diagonal phase, `[1, 1]`, swaps red and blue without a checker; the
checker comes from a phase one column or one row off, where the processor develops the
greens as red and blue.

| Round | Change | Effect | Keep / drop |
|---|---|---|---|
| Z1 | 300 px: `[0, 1]` with grey world (`wb = "auto"`), `[0, 1]` at daylight, `[1, 0]` with grey world, `[1, 1]` at daylight | Grey world: a pale green-grey sky over purple water, the whole frame under a coarse grid. Daylight: the same grid under magenta. `[1, 0]`: the same as `[0, 1]`. `[1, 1]`: an orange sky, yellow-green water, no grid | a phase along one axis |
| Z2 | The same at native, crops at four times | `[0, 1]` with grey world: a fine checker of green and grey dots over a desaturated frame, the tree's edges coloured; at the size of the screen a pale green sky over magenta water. Daylight: magenta with dark dots. `[1, 1]`: clean, red and blue swapped | `[0, 1]` with grey world |
| Z3 | The choice in movie mode | Stripes along the readout lines instead of a maze, under the same green sky and purple water: the movie processor bins the columns, which averages the checker along one axis | keep |

The legacy's "green-magenta checkerboards" are reached in two scales: the maze of green
and grey dots at 1:1, and the green sky over the magenta water at the size of the
screen. Daylight white balance gives the full magenta wash, which the header names.
The story is a capacitor on the timing generator's VD line delaying the frame start past
one line pulse; a column off (`[1, 0]`), a start-of-line count, gives the same look.

## Sensor: `a520-broken-panel`

**Broken Panel** (legacy: `sensorNoise` with dead columns 0.85 and dead clusters 0.55,
`memoryFault` with scanline dropouts, "stuck columns, dead pixel clusters, and dropped
scanlines on a failing display"). The chain's defects belong to the unit: the sites
are hashed from the camera's `unit_seed`, so a density decides how many and the unit
where; in these renders a higher density kept the lower one's lines and added more.

| Round | Change | Effect | Keep / drop |
|---|---|---|---|
| B1 | The stage 22b agent's start: dead 1, hot 1, traps 2 at 4000 e, dead and hot clusters 4 each, per MP | 300 px: five dark lines from a point to the right edge, a lavender line, coloured specks. Native: hairlines; at 1:1 a dead column is a dotted black-and-white pair on the water and the sky | reads, a little sparse |
| B2 | Dead 2, hot 1.5, traps 3, clusters 6 and 6 | 300 px: nine lines, busier | between B1 and B2 |
| B3 | B1 with a weak supply, 3 ohm and spikes of 230 mA at 6 Hz for 0.5 ms; then 250 mA at 8 Hz for 1 ms | 230 mA: no row dropped on seeds 1 to 3. 250 mA: a faint band of one held colour along a readout line, vertical in the portrait, at a place that depends on the seed | dropouts left out |
| B4 | Traps 4 at 8000 e | One more dotted line in the dark grass at the foot of the frame; none more on the water | traps 2 at 4000 e |
| B5 | Traps 2 at 500 e against no traps, native | 2 of the sampled pixels change by more than 25 levels; at 4000 e, 530 | 4000 e |
| B6 | Dead 1.5, hot 1, traps 2 at 4000 e, clusters 5 and 5; each kind switched off in turn to name the lines | The lavender line in the water and a dotted line in the grass are traps; this unit's three hot columns sit near the edge in the bright grass and hardly show | more hot columns |
| B7 | Hot 2 and 3 | 300 px: bright lines, white and pink over the sky, orange over the hills, pink in the water; 3 adds one line in the grass | hot 2 |
| B8 | The choice in movie mode | Faint thin lines, a few specks | keep |

The final unit has 6 dead, 11 hot and 3 trap columns and 88 dead and 53 hot photosites
in clusters (the Sensor panel's readout). On the 160 x 120 golden the defects are
bold: columns from a point to the bottom edge, two hot columns whose sites lie behind
the clipped disc running cyan below it, dark columns, a trap through the black
rectangle, specks.

The look is reached at thumbnail and preview sizes, where a defect is one bold virtual
column; a native still shows it as a one-photosite line, a fault to find at 1:1, as a
real damaged CCD shows. The legacy's dropped scanlines are a supply fault, not a sensor
fault: the rail's lockout holds a word along a readout line, which crosses the columns
at right angles, and at this preset's scale it shows only on some seeds. `a520-sieve`
has them.

## Readout and optics: `a520-tourist`

**Tourist Compact '03** (legacy: `dctCrunch` at quality 0.48 with an OSD datestamp,
"overcompressed vacation snap with white datestamp and HUD burn-in") and **Almost Fine**
(`chromaShift` 0.08, mild `dctCrunch`, "plausibly bad: faint chroma split, mild
compression"). The chain's coarsest JPEG is the camera's own Normal table, and the
chroma split is the lens's lateral colour; the datestamp is a post-stage candidate the
user has not approved and is left out.

| Round | Change | Effect | Keep / drop |
|---|---|---|---|
| T1 | The stage 22b agent's start: Normal, red 0.4 % out and blue 0.3 % in, the axis 0.3 of the half width off centre, the filter seated | Native at 1:1: the corners at the foot of the frame, the far side from the axis, in rainbow fringes several photosites wide on the rocks and the grass, red and blue facing each other with green between; the top corners clean. At the size of the screen fine | too strong for almost fine |
| T2 | 0.2 % and −0.15 %, 0.3 % and −0.2 % at 0.3; 0.15 % and −0.1 % at 0.4 | 0.2 %: red and blue outlines on the rocks, 3.4 and 2.6 photosites at the far corner. 0.3 %: wider, more colour. 0.15 % at 0.4: faint | 0.2 % and −0.15 % at 0.3 |
| T3 | The JPEG quality alone, native | The Normal tables take the sky's grain into soft blotches; the rocks hold | keep |
| T4 | `--long-edge 640` for T2's first two | The sky flat and blotchy, the rocks blockier, cyan and blue rims on them | the size left to the user |
| T5 | 300 px and the movie readout | 300 px: no fringe (a quarter of a pixel), the sky smooth. Movie: almost fine; the movie writes Normal anyway | keep |

The decentred axis moves the vignetting too: the frame's mean is unchanged, the sky's
quarter 5 % brighter and the foot's 10 % darker than the clean camera's, which reads as
a slightly heavier foreground. The tourist is the camera's L size at Normal: a
640-pixel sensor would show the blocks larger against the frame, as the camera's
640 x 480 setting does, but the chain's long edge stands in a smaller sensor where the
camera scales the full one down in the processor, so the preset keeps the native size
and its header names the long edge.

## Final settings

| Preset | Sections | Settings | Golden hash |
|---|---|---|---|
| `a520-zipper` | `[isp]` | `cfa_phase = [0, 1]`, `wb = "auto"` | `361b0b78d8c6c1c8` |
| `a520-broken-panel` | `[bend.sensor]` | dead 1.5, hot 2, traps 2 at 4000 e, dead and hot clusters 5 each, per MP | `cb3a21ce3f3bfba1` |
| `a520-tourist` | `[readout]`, `[bend.optics]` | `jpeg = "normal"`; filter seated, `lateral_ca_frac = [0.002, -0.0015]`, `decentre_frac = [0.3, 0.0]` | `af056074315755dc` |

All seed 1, native still. The goldens (160 x 120 at match-input resolution) show each
model: the zipper's maze over a frame turning from green to magenta, the broken panel's
columns and specks, and the tourist close to the clean camera's, 5.5 levels apart on
average, most of it the vignetting centred on the moved axis (4.7 with the lens alone,
2.5 with the Normal tables alone), its fringes a quarter of a pixel at the far corner.
The 32 earlier goldens are unchanged.

## What the models show, and their limits

1. **The maze and the wrong white balance.** One axis off, the processor's daylight
   gains land on the wrong sites, so the cast is a property of the phase, not a second
   fault: grey world takes it back exactly, and only the maze remains. In movie mode the
   processor's column binning turns the maze into stripes along the readout lines.
2. **Defects are fixed at the unit.** A density sets how many, the unit seed where, so
   a preset cannot place a line; raising one density can bring a kind into view, as the
   hot columns here, and the preset's seed does not move them. Hot columns at the
   camera's 25 °C add 2 % to 50 % of a well, so on bright ground they hardly show; their
   leak follows the dark current, so heat on the sensor raises them.
3. **Traps show where the charge is low**, which on a daylight frame is the water's red
   and the grass, and not the sky; at the core's 500 e they hardly show at all.
4. **Lateral colour is a fraction of the frame**, so a thumbnail shows none of it and a
   native still shows it only at 1:1 near the far side; a figure large enough to show in
   a thumbnail wrecks the native still's corners.
5. **Normal JPEG at native** is mild: the A520's Normal tables smooth grain and soften
   gradients, and its blocks show only on a small sensor.

## Findings

No defect in the four models blocked the presets. Observations for later stages:

1. The Optics panel's section default pulls the filter, so a lens-only state must write
   `ir_cut_pulled_frac = 0`; the panel's two switches do this, and a lens-only section
   loads with the filter seated. A preset written by hand still needs the line.
2. The trap capacity's default, 500 e, lives in `vcb_core` as a crate-private constant;
   the panel mirrors it (`DEFAULT_TRAP_CAPACITY_E`) and a test checks that the mirrored
   value renders the bytes of a preset without it. Stage 23a's knob ranges could carry
   it instead.
3. The app's window could not be captured in this session (`VCB_APP_SCREENSHOT` waits
   for a painted window, and the display was asleep); the new controls were checked in
   headless passes of the real inspector, their rows, labels, reset buttons and
   readouts placed within the panel.
