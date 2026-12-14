# Milestone 6 tuning notes (stage 23f)

Tuning of the roller's feel: the clean and destroyed ends of the range table
(`crates/vcb_core/src/random/table.rs`), the weights, caps and archetypes
(`random/tuning.rs`), the word lists and descriptions (`random/naming.rs`) and the
bender's hands for a video (`random/hands.rs`). As in the earlier notes
(`milestone3-tuning-notes.md` to `stage22-tuning-notes.md`) every judgement is by eye,
here on pictures of the user's own photographs at the gallery's thumbnail size, 300
pixels on the long edge, with spot checks at native size. Three photographs carry the
counts: a woman in a rose garden (`XT306762`: faces, foliage, a white statue), a neon
sign at night (`XT306987`: mostly black), and glass towers under a blue sky
(`XT307703`: large flat areas). The sample and a dozen others were looked at along the
way. A scratch program rendered rolls through `vcb_core` directly, into sheets of
labelled tiles, into rows of one section rolled alone in each band, and into rows that
show a roll beside each of its sections alone, which named the section behind a buried
frame. Before is the base commit (`9302ab7`), built from an archive of it beside the
stage's tree; after is this stage. The sheets and clips lived in the session's scratch
space and are not committed.

## What the bands looked like before

**Gentle.** On the rose garden at 300 pixels about half the rolls looked clean. Rolled
alone, the rail showed nothing in any band but the wrecked: its troughs stayed above the
AFE's 2.7 V lockout (2.82 V at the gentle end). The sensor's heat (95 to 100 °C), a
raised substrate bias (12.7 V, half a volt over nominal), the SDRAM's heat (111 °C),
the reset gate (500 Hz of 50-period drops), the serial link (0.01), clusters of defects
and a lens decentred by 0.4 % of the half diagonal all left the thumbnail clean, and so
did a bus bend into D4 or D5, or one with 70 to 80 ohm patch resistors, which 60 % of
gentle buses had. The reclock sheared in gentle rolls, some into a mostly black wedge.

**Broken.** Strong damage, but about one roll in five buried its scene: the reclock
(every broken reclock beside a rail sheared into a wedge), the bus into its top bits
(noise, or a flat pink field), two or more solid SDRAM pins (a shredded frame), the
bloom of a lowered bias (a white frame). A quarter looked gentle, the rail invisible
again. Nearly half the renders carried a magenta cast: the transfer loss (pink from a
few hundred parts per million), colour phase in the reclock's shear, the mosaic maze.

**Wrecked.** The scene survived in about half the rolls. Four sections on average,
three of them compounding, each at an end that by itself "nearly buries the scene",
buried it together; a sixth of the frames were flat, black or white: the rail's
brownout (the frame black from the trough down), the sensor at 126 °C with its well
shrunk by a raised bias (black), the bloom (white), the leak at 1.5 times white
(white), a bus gate into D10 or D11 (flat pink), a data pin at d8 or d9 (pale or flat).

## Section by section

Each section was rolled alone, eight seeds in each band, and then in whole rolls on the
three photographs. A sweep of one value on the rose garden located where a look first
shows at 300 pixels and where it is heavy but leaves the scene.

| Section | Before | Change | Why |
|---|---|---|---|
| Rail | Load 70 to 140 mA on 1.4 to 1.8 Ω, ripple 360 to 470 mV at 3 to 30 Hz; the sag one part among three | The sag and the ripple always (`ALWAYS`); load 148 to 177 mA on 1.5 to 1.8 Ω, ripple 380 to 440 mV at 5 to 30 Hz; spikes lowered to leave the rail 0.03 V above the brownout on the deepest trough, left out under 15 mA (`keep_above_brownout`) | A sweep of the trough: 2.80 to 2.70 V shows nothing, 2.66 V a dark bar at each trough, 2.56 V wide bars, 2.50 V with spikes the brownout. The ends now take the trough from 2.70 to 2.54 V. A 3 Hz ripple left a still frame without a trough |
| Reclock | Drift 420 to 1300 ppm, window 1.6 to 0.6 px, free running 0 to 10 %, drift rate drawn freely | Two regimes. Free running (every gentle roll, 1.2 to 0.4 by severity, `FREE_RUN_CHANCE`): drift 10 to 250 ppm. Held: the drift sized from the window, peak slip per line 0.35 to 3 windows (`LOCK_SLIP`). Beside a rail: held, the window no narrower than the ripple's and spikes' slip allows, the drift what the ripple leaves, the oscillator trimmed to the sagging rail's mean. Drift rate 9 to 3 Hz, following the severity | See "The steppers" |
| Bus | Target favoured D4 to D11, sources D7 to D10 (one to three), pot 0.8 to 0.08 kΩ, patch resistors 60 % to 10 %, divide 10 % to 30 % | Target D6 to D11, sources D6 to D9 (one or two), never the target itself; pot 0.8 to 0.3 kΩ; patch resistors 25 % to 5 %; bypass 0.8 to 0.55, invert 0.12 to 0.3, divide 0.08 to 0.15; the gates never on D10 or D11 (`GATE_TOP_PINS`) nor on a common bus | The bridge loads every pin it joins, so the highest of them sets the damage, not the target alone: D9 and D7 into D6 at 0.35 kΩ turned the frame to coloured speckle. A gate on the top bits gave noise (the divider) or a flat field (the inverter). Patch resistors from 70 Ω isolate the pins |
| Sensor | Heat 95 to 126 °C, bias nominal + 0.5 to 3.5 V, bloom 10 % to 50 % with exposure to 10 times, defects 1 to 6 dead columns, 4 to 25 dead clusters a megapixel, one to four kinds | Heat 117 to 123 °C; bias + 2.6 to 3.5 V; bloom 3 % to 15 %, exposure to 4 times; dead columns 1.5 to 4, hot 1.2 to 3, traps 2.5 to 5, dead clusters 12 to 30, hot clusters 8 to 20, one to three kinds | The grain first shows at 300 pixels near 117 °C; a raised bias clips the statue pink from + 2.6 V; at + 4 V with 125 °C the frame went black. Two stops over the daylight exposure already whites out half a daylight frame |
| Memory | Address pins favoured a10 to a7, any pin, one or two; data pins d5 to d7, one or two; contacts 10 % to 50 % at 3 to 40 Hz, marginal 50 % to 60 %; heat 110 to 121 °C | Address pins a10 to a9, a7 at the lowest, one; data pins d6 to d7, d7 at the highest, one; contacts 10 % to 35 % at 3 to 12 Hz, marginal 85 % to 50 %; heat 116 to 122 °C | Column pins (a8 and below) and fast contacts shred a still into power-on noise; d8 washes the frame pale, d9 flat; d3 shows nothing on a thumbnail |
| Readout clocks | Transfer loss 500 ppm to 1.5 %, as likely as the other two faults, one to three faults | Loss 200 ppm to 0.5 %, weight 0.6 to 0.7, one or two faults; stalls 3 to 25 Hz, glitches 15 to 120 Hz | 500 ppm already pinks the whole frame and 1000 ppm turns it magenta; a third of broken rolls were magenta |
| Reset | Drops 500 to 8000 Hz of 40 to 300 periods, weak reset 0.3 to 0.18 | Drops 6 to 50 kHz of 100 to 400 periods, weak reset 0.23 to 0.13 | A thumbnail shows drops from about 6 kHz; a weak reset blackens highlights from 0.21 |
| Serial | 0.008 to 0.05 | 0.025 to 0.06 | A still shows the link only if its one frame takes a flip that lands: one seed in five at 0.01, about half at 0.03. Above 0.05 a flip of the output-disable bit blacks a frame now and then |
| AFE | Injection 12 to 50 mV, gain depth 0.06 to 0.35 | Injection 10 to 50 mV, gain depth 0.12 to 0.4 | A gentle gain modulation at tens of kilohertz showed nothing |
| Optics | Lateral colour 0.4 % to 1.2 % | 0.8 % to 2 % (the knob's end) | Under 0.8 % the fringes are under a pixel at 300 pixels |
| Leak | Radiance 0.2 to 1.5, spread 0.15 to 0.6 | 0.15 to 0.55, spread 0.12 to 0.45 | Past 0.6, or spread past half the frame, the glow whites out a thumbnail |
| Processor | Mosaic: [1, 1] 1 to 0.3, the mazes 0 to 0.35 each | [1, 1] 1 to 0.6, the mazes 0 to 0.2 each | The maze develops under a magenta or green cast that many other bends' colour-phase faults share |

**Composition.** Wrecked rolls aimed for four sections (`SECTIONS` 1 to 4) and a
quarter to two fifths mixed in a second story. Each section at its new wrecked end
still shows the scene; four stacked bury it. A roll now aims for one to three sections
(one, now and then two, gentle; two broken; three wrecked), and a second story mixes in
with a chance of 0.1 at severity 0.5 to 0.25 at 1. The dying battery's core lost the
frame buffer's stale content: it showed only in a brownout, which no band reaches now,
and the frame buffer became the story's first guest. The ribbon damage weighs 1.2 (it
was 1) and the firmware 0.8 (0.7), so the readout's clocks, the rarest family, and the
red and blue swap turn up a little more.

## The steppers

**The reclock.** A sweep at a 1.5-pixel window, zero detune, a drift of 450 to 1300 ppm
at 3, 6 and 10 Hz and two seeds: with one seed the picture held to 700 ppm at 3 Hz and
sheared into a wedge at 820; with the other it held at 450 and was fully sheared at 520
at every rate. Once a line lets go the slip adds up until the drift brings it back, so
the step from held (nothing to see) to sheared (much of the frame) is sharp and depends
on the drift's phase; a fast drift snaps back sooner and gives the V of
`a520-loose-sync`, a slow one the wedge of `a520-reclock-roll`. No held setting gives a
gentle look. Free running, with the window shut, the line counter adds up the slip and
the look grades: 8 to 30 ppm bands the frame with colour phase (an odd offset swaps the
mosaic's colours) and leaves its geometry, 100 to 150 ppm wobbles it, 220 to 500 ppm
leans it behind a wedge of blanking. So a gentle reclock runs free, a broken one runs
free or holds near the step, and a wrecked one rolls. A reclock beside a rolled rail
follows the rail: at 1000 ppm per volt a 400 mV ripple is 400 ppm of wander and the
sag of 0.26 V a steady 260 ppm, which sheared every broken reclock story before. The
roller trims the oscillator to the sagging rail's mean, as a bender trims it until
the picture holds, and widens the window to what the ripple's slip allows at the
severity. The dead frame of a steady detune (0.05 % shears a still past reading) stays
out of reach: the detune is 2 to 40 ppm.

**The rail.** Soft bands until a trough crosses the lockout, then a dark (or pink,
where the clamp leaves the held word coloured) bar at each trough, wider as the trough
falls, then the brownout. The ends now hold the trough between 2.70 and 2.54 V, a
twentieth of the frame in bars to a third, and the spikes are lowered so that one on
the deepest trough leaves the rail at least 0.03 V above the processor's 2.4 V. A test
checks both bounds over 1200 rail rolls.

**The bus.** What keeps a gentle bus gentle: a target of D6 to D8, sources a bit or two
around it and never the target itself (a pin bridged into itself changes nothing, and
that was a gentle miss), a pot near 0.65 kΩ, and no patch resistors, which from about
70 Ω leave the frame clean. The highest pin of the bridge sets the damage, since the
bridge loads its sources as much as its target; a pot on node S loads them harder,
which is the seed sensitivity stage 23a saw.

## Miss counts

By eye, on sheets at 300 pixels, 100 different rolls per band split over the three
photographs (rose garden seeds 0 to 33, night 34 to 66, towers 67 to 99), the same
seeds before and after. Gentle misses are rolls that look clean and rolls that are no
longer a photograph; broken misses rolls whose scene does not read and rolls that look
gentle; wrecked misses flat, black or white frames and frames where nothing of the
scene survives.

| Band | Miss | Before | After |
|---|---|---|---|
| Gentle | looks clean | 44 (17 garden, 16 night, 11 towers) | 20 (4, 12, 4) |
| Gentle | too strong | 9 | 6 |
| Broken | scene buried | 19 (10, 4, 5) | 5 (3, 0, 2) |
| Broken | looks gentle | 26 (8, 12, 6) | 20 (6, 10, 4) |
| Wrecked | flat, black or white | 14 (5, 4, 5) | 4 (2, 1, 1) |
| Wrecked | nothing of the scene | 37 (15, 8, 14) | 16 (8, 2, 6) |

The night photograph accounts for most of what is left in gentle and broken: bars,
speckle and stripes over black do not show, and only the sign carries the damage. The
gentle rolls that look clean in daylight are a faint bus speckle (D5 to D7), a gain
modulation that aliases away, and a few with a single thin bar. Gentle's too-strong
rolls are now mostly the free-running reclock over the flat sky, where the colour-phase
bands turn whole stretches magenta and teal; before they were reclock wedges. Broken's
buried rolls are a reclock on a rail at the top of the band, a dark bus with SDRAM pins
and a white frame. Wrecked's remaining flat frames: an open body with a serial flip
(white), a bus into D11 with a9 low and d7 high (pink), a serial flip that disabled
the AFE's output (black), and a white frame on the towers.

A cruder count by metrics over all 300 renders per band (each of 100 seeds on each of
the three photographs), against the clean camera at 300 pixels: block-averaged
structure gone (correlation of luminance under 0.3 and of edges under 0.25) in 3, 30
and 138 renders before and 0, 6 and 53 after for gentle, broken and wrecked; renders
barely different from the clean camera (mean difference under 5 levels, under 3 % of
pixels changed) 88 gentle before and 36 after. On the test scene of `tests/random.rs`
the mean distance from the clean camera is 24, 51 and 78 levels (22, 61 and 100 at
stage 23a) and the sections per roll 1.8, 2.4 and 2.9 (1.8, 2.8 and 3.8).

**Magenta.** A magenta shift of the frame's mean over 15 levels went from 10 % to 8 %
of gentle renders, 47 % to 31 % of broken and 58 % to 53 % of wrecked. The camera's
colour-phase faults all land there: an odd offset of a reclock's line start, a stalled
row, an SDRAM row pin, the mosaic maze, the transfer loss's pink, the rail's pink held
word, the IR on foliage. A broken roll is no longer a third magenta; a wrecked roll
still mostly is.

## Balance

Sections in 200 rolls per band, seeds 0 to 199 (gentle / broken / wrecked):

| Section | Before | After |
|---|---|---|
| processor | 73 / 96 / 141 | 61 / 64 / 92 |
| sensor | 61 / 81 / 108 | 56 / 64 / 81 |
| memory | 35 / 71 / 95 | 35 / 50 / 63 |
| rail | 21 / 61 / 82 | 19 / 52 / 68 |
| optics | 33 / 36 / 50 | 33 / 35 / 40 |
| afe | 31 / 32 / 37 | 30 / 31 / 33 |
| bus | 28 / 38 / 45 | 27 / 34 / 41 |
| clock | 17 / 22 / 30 | 17 / 23 / 30 |
| clocks | 2 / 42 / 67 | 4 / 37 / 55 |
| leak | 14 / 16 / 33 | 13 / 15 / 21 |
| serial | 15 / 22 / 30 | 15 / 23 / 29 |
| reset | 8 / 14 / 27 | 8 / 15 / 27 |

Over 2000 rolls the processor's share falls from 40, 52 and 73 % to 34, 36 and 50 %,
and the sensor's from 29, 38 and 57 % to 26, 29 and 39 %. In a session of twenty rolls
a person sees on average 8.2 of the nine families in gentle (the readout, 4 % of gentle
rolls, is the one most often missing) and all nine in broken and wrecked, and 8.6 of
the ten stories. The card rot (5 %) and the firmware (8 %) remain the rarest stories;
the stories' shares follow their weights and did not change otherwise.

## Thumbnails against the full render

Twenty rolls per band rendered at 300 pixels and at native size (2272 pixels), side by
side. Most land in the same band. Where they differ the thumbnail is the harsher:

- The sensor's and the SDRAM's heat speckle per photosite and per sample: at 300
  pixels a gentle 117 °C reads as grain, at native size fitted to the screen it is
  nearly clean, visible only at 1:1.
- The defects keep their count per megapixel on a small sensor, so a thumbnail shows
  every column as a bold line and a native render a few hairlines. A broken knock is a
  frame of lines in the gallery and fringes with a few lines at native size.
- An SDRAM address contact folds a thumbnail's small raw differently from a native
  one, and a marginal contact's band of power-on noise in a thumbnail can be a band of
  posterised copies at native size.

The other way: a reclock fed by a rail shows lobes of colour phase at native size that
the thumbnail lacks. The ranges cannot make both sizes agree for the per-photosite
bends; the ends follow the thumbnail, where rolls are chosen, so the gallery's gentle
heat gun opens as a cleaner photograph. Card rot still seldom shows on a thumbnail,
whose scan is short.

## Names and descriptions

Two hundred names and descriptions read before and after, fifty per band. The camera
word named a part three times in twelve (`Sensor`, `Lens`, `Memory`), so `"Loose
Lens-24: a decentred lens"` named the lens twice; those became `Clicker`, `Cam` and
`Snapshot`. Two adjectives named a fault the camera might not have (`Humming`, `Leaky`)
and became `Rusty` and `Dented`. The descriptions name each part once and use a
photographer's words: the sensor's heat, bias and defects in one phrase (`a sensor
heated to 121 °C and biased to 15.3 V with bad columns`, where it was `a 121 °C sensor,
the substrate bias at 15.3 V and a CCD with bad columns`), the SDRAM as `a memory chip
at 120 °C with pin a9 flickering low`, the card rot as `memory pin d11 flickering low
under the saved JPEG`, `readout clocks with smeared charge, stalled rows and sheared
bands`, `the reset level sampled 10 pixels late` for the CDS lag, `auto white balance`,
`harsh` or `flat contrast`, `red and blue swapped`, `a misaligned colour mosaic`,
`oversharpened edges`, `JPEG at normal quality`, `a wandering pixel clock` or `a pixel
clock following the ripple`. Frequencies have two or three digits (`36 kHz`, not
`36.0 kHz`) and take "an" where they are read with a vowel (`an 83 kHz sine`). The
longest of the two hundred is 198 characters; a test checks that no description names
one of eleven parts twice.

## The bender's hands

`random::roll_drift` (stage 23d) rolled the wander along the severity and drew the
speed anywhere between 0.2 and 3 Hz. Eight cameras per band, rolled with hands from the
same seeds, were rendered in movie mode on a 4-second pan of the rose garden with their
hands and without, and compared frame by frame.

- The hands add no frame-to-frame flicker beyond the camera's own: 22, 33 and 31 levels
  of mean change between frames with them against 22, 34 and 32 without (18.5 for the
  clean camera, the pan's motion). The rail's bars and the reclock's shear move from
  frame to frame in any case, since the ripple and the drift do not lock to the 15 fps
  frame rate.
- One knob strobed: the CDS lag. It is read in whole pixel periods, so a wandering lag
  flips the reset sample between the mosaic's colours and the frame flooded green and
  back every few frames. It is a capacitor on the clamp's timing line and now holds
  still with the bus's capacitor; the mix stays the knob.
- Gentle hands were barely there (0 to 3.5 levels from the camera without hands on
  smooth bends), as they should be; wrecked hands moved smooth bends (the leak, the
  optics, the bus) by 7 to 17 levels, little for a bender who cannot leave the knobs
  alone, while a speed of 3 Hz let a stepping bend cross its threshold six times a
  second.

So the speed now follows the severity like the wander, from 0.2 Hz (a new heading
every five seconds) to 1.5 Hz at the wrecked end, and the wrecked wander reaches 0.65
of a knob's working span (0.5). Over 400 seeds per band the mean wander is 0.13, 0.36
and 0.58 (0.11, 0.28 and 0.45 before), the mean speed 0.27, 0.58 and 1.2 Hz, and 66,
114 and 175 rolls jog, at most every 30, 13 and 7 seconds, unchanged. On the clips the
broken AFE's green flashes are gone, the wrecked AFE breathes slowly between dark and
striped, and no hand adds more than 2.4 levels of flicker (4.3 before).

The `Motion::Fixed` list otherwise stands. On the bus a hand turns the pot, the only
knob of the bend; the capacitor and the patch resistors are soldered, and the pot moves
the look only near its steps, so the bus's hands show mostly through the DIP-switch
jogs. Widening the pot's motion would need a working span apart from the roller's
ends, which drift shares by design. `vcb roll --hands` writes rolled hands into a
file, as the app's *New camera* does with a video loaded.

## What the roller cannot reach

- A gentle reclock that is not colour. Held, the reclock shows nothing until it shears
  much of the frame; free running, its mildest look is bands of colour phase, which
  over a flat sky turn whole stretches of it magenta.
- A gentle card rot in the gallery: the thumbnail's scan is too short for the contact
  to meet it.
- A serial link that always shows in a still: the one frame shows it only if a flip
  lands, and now and then the flip turns the AFE's output off, a black frame.
- Heat, defects and SDRAM contacts that read alike at 300 pixels and at native size
  (above).
- A wrecked roll without magenta most of the time, while the colour-phase faults are
  the camera's commonest failures.
- A night photograph's gentle and broken rolls that always show: over black, bars,
  speckle and stripes leave no trace.
- A bus bend that wanders visibly under the hands (above).

## Open questions for the user's testing round

- Is the gentle band now where it should be: a photograph with one thing wrong that
  you see at a glance in the gallery, or is the free-running reclock's colour too much
  for gentle?
- Does the rail's bar read as gentle, and its moving bars in a video as the rail's
  physics or as a strobe?
- Wrecked keeps the scene in about four rolls in five: is that "nearly gone" enough,
  or should a wrecked roll stack more?
- Should the dying battery reach its brownout in the wrecked band after all (the frame
  dead from the trough down, with the frame buffer's stale content), against the rule
  that no band reaches a dead frame?
- The thumbnail exaggerates heat and defects: should the gallery's look or the full
  render's decide those ends?
- Do the hands feel like a hand: barely there in gentle, restless in wrecked, never a
  strobe? Should the bus pot wander further than the roller's range?
- Are the descriptions in your words, and do any phrases repeat too often for you
  (`red and blue swapped`, `JPEG at normal quality`)?
