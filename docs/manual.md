# Grain Swarm Manual

## Overview

Nuffi Grain turns any signal on **in0** into a live cloud of short sound fragments (grains) and draws every grain as a glowing particle on the video output. It is a custom bitstream for the apf.audio Tiliqua (hardware R5), version 0.12.0. It is still in development; version 1.0 has not been reached yet.

- **Live granular effect:** the input is recorded continuously into a 5.4 second buffer. Up to 8 grains at a time read from that recent past, each with its own position, length, pitch, direction and stereo position.

- **Visual feedback:** every grain is a particle on the round screen. Where it sits and how it moves tells you what it does (see *Reading the screen*).

- **Performance controls:** CV for density, size, spread and spray, touch freeze, a loop window set with a touch stopwatch, a loop position pointer, a randomiser on a long encoder press, seven selectable grain envelopes and three CV inputs whose targets you choose.

## Installation

Nuffi Grain ships as one bitstream archive, nuffi-grain-v0.12.0-r5.tar.gz, containing the FPGA bitstream, the firmware and a manifest. It goes into one of the Tiliqua's 8 bitstream slots, next to the stock bitstreams.

**Web flasher (no install):**

1.  Connect the Tiliqua's **top** USB-C port (dbg) to a computer and power the rack.

2.  Open [apfaudio.github.io/tiliqua-webflash](https://apfaudio.github.io/tiliqua-webflash) in Chrome.

3.  Choose *file from your computer*, select the archive and a free slot (0–7).

4.  Flash, then pick **NUFFI-GRAIN** in the bootloader menu with the encoder.

**Command line** (from the Tiliqua repository's gateware folder):

pdm flash archive nuffi-grain-v0.12.0-r5.tar.gz --slot 7

To leave Nuffi Grain, hold the encoder for 3 seconds to return to the bootloader. Flashing from the bootloader avoids audio pops, because the codec is muted there.

## Understanding Nuffi Grain

### How a grain works

A grain is a short slice of the recording, played back with its own pitch, direction, envelope and stereo position. The buffer records in0 all the time; grains read from it at a chosen distance behind 'now'.

<figure>
<img src="media/image1.png" alt="signal flow and grain reading position (schematic, not to scale)" />
<figcaption aria-hidden="true">signal flow and grain reading position (schematic, not to scale)</figcaption>
</figure>

signal flow and grain reading position (schematic, not to scale)

Every grain is fixed when it starts: where it reads (position + a random part of spray), how long it lasts (size, or a number of input periods with follow), how fast it plays (pitch + spread), its direction (reverse) and its stereo position (width; out0 and out1 carry the same mono mix, so this shows on the screen only). Because the recording keeps moving while a grain plays, a grain at original pitch reads at a constant distance behind 'now', a higher one catches up with 'now', a lower or reversed one falls behind.

### Reading the screen

Every grain is a particle: its angle on the orbit shows how far back it reads, its distance from the centre shows its pitch, and its size and brightness follow its envelope.

The ring is the loop window: a full circle is the length set with loop (default 5.4 s). The accent-coloured arc on the ring is the spawn window (position to position + spray). The 60 needles inside show the recording; the accent-coloured needle with a short tail is the loop pointer, which runs once around per loop. The middle (8) shows the symbol of the selected grain envelope with the last value you changed below it.

<figure>
<img src="media/image2.png" alt="orbit view, schematic" />
<figcaption aria-hidden="true">orbit view, schematic</figcaption>
</figure>

orbit view, schematic

In the **field** view (VIEW → style) the same applies on straight axes: time runs from 'now' at the right edge towards the past on the left, pitch runs upwards, and the buffer waveform sits as bars along the bottom. Colours depend on VIEW → color and the palette; with *pitch* colouring, low grains take the start of the palette's gradient and high grains its end.

## Input/Output Jacks

Before you play, check what is patched where. The table lists the eight jacks, A to H, top to bottom as on the panel: four inputs (in0 to in3) and four outputs (out0 to out3). Touch functions work only while nothing is plugged into that jack.

CV inputs only act while a cable is plugged in; unpatched, they read as 0 V. The input range is ±8 V.

| Jack                | Function                                                                                           | Range / behaviour                                                                                                                                |
|:--------------------|:---------------------------------------------------------------------------------------------------|:-------------------------------------------------------------------------------------------------------------------------------------------------|
| A · in0             | Audio input, recorded into the buffer                                                              | Audio or any signal                                                                                                                              |
| B · in1             | **Assignable CV input.** Its target is chosen with CV1 in the MORE ring (factory setting: density) | Added to the setting of its target (density is replaced instead); see "CV inputs" below the table                                                |
| B · in1 (unpatched) | Touch freeze: hold a finger on the jack to freeze                                                  | While touched                                                                                                                                    |
| C · in2             | **Assignable CV input.** Its target is chosen with CV2 in the MORE ring (factory setting: spread)  | As for in1, see "CV inputs" below the table                                                                                                      |
| D · in3             | **Assignable CV input.** Its target is chosen with CV3 in the MORE ring (factory setting: spray)   | As for in1, see "CV inputs" below the table                                                                                                      |
| E · out0            | Mono mix: dry + grains, identical to out1                                                          |                                                                                                                                                  |
| F · out1            | Mono mix: dry + grains, identical to out0                                                          | No touch function                                                                                                                                |
| G · out2            | Grains only (wet), mono                                                                            | No touch function                                                                                                                                |
| H · out3            | Trigger pulse for every new grain                                                                  | 5 V, 10 ms. Touch (no cable): stopwatch for the loop length. Touching starts it at 0, letting go stops it, and that time becomes the loop length |

**CV monitor:** in the middle of the ring three lines show what the CV inputs do, for example in1 +1.2V dens 1.20/s. From left to right: the jack, the voltage received there, the parameter it controls, and that parameter's current value including the CV. A jack without a cable shows ---. Each jack has one line; its target is chosen with the CV1, CV2 or CV3 entry in the MORE ring. The text is grey. The values refresh about four times per second. The monitor is shown when VIEW → centre is set to cv; with the default (logo) the middle shows the envelope symbol instead.

**CV inputs:** the targets are not fixed. in1, in2 and in3 can each control any one of the parameters listed below, or nothing (off). Choose the target of each jack with the CV1, CV2 and CV3 entries in the MORE ring. The factory setting is in1 = density, in2 = spread, in3 = spray; your choices are stored with SAVE, and RSET and WIPE bring the factory setting back. Only a plugged-in jack counts; a jack without a cable leaves its target at the menu value. Two jacks can control the same target: their effects add up (for size the factors multiply; for density the jack with the higher number wins). Not available as CV targets: loop, quantize, blur, envelope, freeze and the VIEW entries. RAND does not change the CV choices. Targets and scaling:

- **density:** replaces the setting, 0 V = 0 grains/s, +5 V = 10 grains/s.

- **size:** 1 V/octave, +1 V doubles the grain length, −1 V halves it (150–2000 ms).

- **position, spray:** +1 V = +1 s (0–5 s). Spray, whether set in the menu or by CV on any jack, also sets the grain length: each extra second of spray makes grains 0.4 octave longer (no change at the factory 0.5 s), within 150–2000 ms, on top of size and any size CV.

- **pitch:** 1 V/octave, +1 V = +12 semitones.

- **spread:** +1 V = +2 semitones (0–24).

- **reverse, mix, width:** +5 V = +100 %.

- **feedback:** +5 V = 95 %.

- **off:** the jack does nothing.

The video output (HDMI/DVI) shows the swarm.

## Navigating

Everything is controlled with the encoder, through a radial selector around the outer edge of the round screen. In standby it is hidden: the screen shows only the swarm and the envelope symbol with the last changed value below it. Turning or pressing the encoder brings the selector back for 4 seconds.

1.  **Turn** to move through the entries. The ring of labels turns, so the selected entry always sits at 6 o'clock in large type, with a marker above it.

2.  **Press** to grab the selected entry. The middle of the screen shows its name and value, and a white arc inside the ring shows where the value sits in its range. Turn to change it (numeric values move three steps per click, except density with 1 grain/s and spray with 0.5 s per click; choice lists move one entry and stop at the ends), press again to let go. Switches (FRZ, RAND, RSET, SAVE, WIPE) act on the first press.

3.  **MORE**, the last entry of the main ring, opens a second ring with white labels for the less used entries. **BACK** returns to the main ring.

4.  **Hold** for 1.5 seconds until RAND appears at the top, then let go before 3 seconds to randomise the sound (see Randomise and reset). Hold for 3 seconds to return to the bootloader.

The middle of the screen shows the effective value, that is, after CV. If it differs from the stored setting, the setting appears below it as *set …*. **FROZEN** appears at the bottom of the screen while the buffer is frozen. HELP in the second ring shows the built-in summary and jack layout; a press leaves it.

| Ring          | Entries (label = parameter)                                                                                                                                                                                                                                      |
|:--------------|:-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Main          | ENV envelope · SIZE size · BLUR blur · DENS density · POS position · SPRY spray · SPRD spread · QUAN quantize · REV reverse · MIX mix · FDBK feedback · MORE                                                                                                     |
| Second (MORE) | PTCH pitch · LOOP loop · FRZ freeze · RAND randomise · RSET reset · WIDT width · STYL style · PALT palette · RING rings · WAVE wave · COLR color · CNTR centre · TRAL trail · GLOW glow · CV1, CV2, CV3 input targets · SAVE save · WIPE wipe · HELP help · BACK |

## SWARM page

Every grain takes a snapshot of these values when it starts, so changes affect the next grains, not the ones already playing.

| Parameter | Range                                                              | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
|:----------|:-------------------------------------------------------------------|:-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| density   | 1–20 grains/s                                                      | How many grains start per second. 1 grain/s per click, default 1. With only 8 voices, density × size above 8 s cuts grains short (see Limits).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| size      | 150–2000 ms                                                        | Length of each grain. Short = grainy, buzzy; long = smooth, pad-like.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| position  | 0–4.5 s                                                            | How far back in time grains start reading. 0 = right behind 'now'.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| spray     | 0–4 s                                                              | Random extra distance back, added per grain. Spreads the cloud out in time. 0.5 s per click, default 0.5 s.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| loop      | 0.5–5.4 s                                                          | Loop window (default 5.4 s = the whole buffer). Grains never read further back than this, and the ring on the screen shows exactly this length as a full circle. Set it to the length of your loop so the same material does not sit in the buffer twice. Easiest: touch out3 and hold it for one loop (a stopwatch is shown in the middle), then let go.                                                                                                                                                                                                                                                                                |
| freeze    | on / off                                                           | Stops recording. The buffer keeps its content and the swarm keeps playing from it.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| envelope  | hann, triangle, plateau, gauss, expodec, rexpodec, schniep, puppet | Shape of every grain's volume curve (ENV, first entry of the main ring; default hann). hann is smooth and soft; triangle is slightly sharper; plateau is flat in the middle with soft edges; gauss is a bell; expodec starts abruptly and fades out (plucked, percussive); rexpodec swells up and ends abruptly (reversed); schniep and puppet are two novelty shapes, puppet is a smooth half-sine swell whose symbol is a monkey puppet's head. The randomiser never picks schniep or puppet. The levels are matched to hann, only the percussive shapes are quieter. The symbol in the middle of the screen shows the selected shape. |

## PITCH page

| Parameter | Range                                     | What it does                                                                                         |
|:----------|:------------------------------------------|:-----------------------------------------------------------------------------------------------------|
| pitch     | −24–+24 semitones                         | Base transposition of all grains.                                                                    |
| spread    | 0–24 semitones                            | Random pitch offset per grain, up or down.                                                           |
| quantize  | free, semi, fifths, octaves, major, minor | Snaps the final pitch (pitch plus random spread) to a scale (default: fifths). *free* = no snapping. |
| reverse   | 0–100 %                                   | Probability that a grain plays backwards.                                                            |

## MIX page and freeze

| Parameter | Range   | What it does                                                                                                                                                                                                                                                                                           |
|:----------|:--------|:-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| mix       | 0–100 % | Dry/wet balance on out0/out1 (mono mix), equal-power. 0 = input only, 100 = grains only. mix always starts at 50 % after power-up, whatever was saved.                                                                                                                                                 |
| feedback  | 0–95 %  | Sends the grains back into the buffer. Textures build up and evolve; above about 60 % they take on a life of their own.                                                                                                                                                                                |
| blur      | 0–100 % | Reverb behind the swarm (BLUR in the main ring, off by default). The wet signal is sent into a four-line shuffling feedback delay with a tail of about 1.3 s and its result is added to the grains, also into the feedback path and out2. 0 % = no reverb, higher = more send. The tail time is fixed. |
| width     | 0–100 % | Random stereo position per grain, shown on the screen (pan colour). out0 and out1 are a mono mix, so you do not hear it.                                                                                                                                                                               |

**Freeze:** the **freeze** option (FRZ in the second ring of the radial menu) stops recording. With nothing plugged into in1, touching the jack also freezes while your finger is on it; release to resume recording. Either one freezes.

While frozen, grains at original pitch stand still on screen, forward grains drift towards 'now' and reversed grains drift away from it.

## Randomise and reset

**Randomise:** hold the encoder for 1.5 s until RAND appears at the top of the screen, then let go before 3 s. All sound parameters get new random values: density 1–8 grains/s, spray 0–2 s in 0.5 s steps, a random grain envelope and a new palette (never the current one). Loop and quantize stay as they are. Let go before 2.5 s for the cleanest result: from 2.5 s the audio drops out briefly, and from 3 s the module returns to the bootloader. A long press never grabs an entry or flips a switch. Nothing is rolled at power-up.

There is one set of values; the former scene B is gone and touching out1 or out2 does nothing. Randomising cannot be undone, so press SAVE first if you want to keep a sound.

| Entry | What it does                                                 |
|:------|:-------------------------------------------------------------|
| RAND  | Same as the long press: rolls new values as described above. |
| RSET  | Back to the default values. Nothing is written to flash.     |

**Demo:** the module has no built-in demo any more. The ten demo tracks play from the browser preview (Nuffi Grain Preview): press Dry out there and patch its output into in0, then use mix, loop and the other controls as with any live signal. Track 1 plays two loops of the A-minor phrase without bass; from the third loop a bass note marks the 1 of every loop, following a composed line.

## VIEW page

| Parameter | Values                                         | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
|:----------|:-----------------------------------------------|:----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| style     | orbit / field                                  | **orbit:** a grain's angle shows how far back it reads, counter-clockwise from 'now' at 12 o'clock; a grain playing backwards therefore turns counter-clockwise, a normal one clockwise. The needles of the recording run the other way round. **field:** time runs right to left on a horizontal axis, 'now' at the right edge.                                                                                                                                                                                                                          |
| palette   | aurora, cobalt, coral, wismut, ember, phosphor | Colour scheme (default: coral). Each sets a pitch gradient (low to high) and an accent colour.                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| rings     | on / off                                       | A ring expands from every grain as it starts.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| wave      | on / off                                       | Shows the recording as a ring of 60 radial needles inside the orbit (a needle grows and gets brighter with the level of that moment of the buffer; all needles have the same colour, except the one the loop pointer is on. That needle is lit in the accent colour with a short tail behind it, and the pointer runs once around the ring in exactly one loop length, set with the loop parameter. A shorter loop means a faster round) or as bars along the bottom (field). The ring is auto-gained, so it uses its full range even for quiet material. |
| color     | pitch / pan / voice / mono                     | What colours a particle: its pitch, stereo position, voice number, or one fixed colour.                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| centre    | logo / cv                                      | What fills the middle of the ring (default: **logo**). **logo:** a stylised symbol of the selected grain envelope (ENV), drawn by the video hardware as an overlay. It is completely static: no flicker, no trails, and it costs the processor nothing. It is hidden while the radial menu is in use. Below it a row shows the last value you changed by hand (name and value); while out3 is touched it shows the stopwatch instead. **cv:** the three-line CV monitor instead. Only the round 720×720 screen shows the symbol.                          |
| trail     | 1–80                                           | Length of the light trails (default 64). Higher = longer persistence.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| glow      | 1–8                                            | Particle size.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |

| Palette  | Low pitch → high pitch                              | Accent                         |
|:---------|:----------------------------------------------------|:-------------------------------|
| aurora   | blue → cyan → mint → violet → pink                  | cyan                           |
| cobalt   | cobalt blue → near white → sodium orange            | orange                         |
| coral    | teal → white → coral                                | coral                          |
| wismut   | white grains (no pitch colours), violet buffer rays | golden yellow, wider spawn arc |
| ember    | dark red → orange → amber                           | turquoise                      |
| phosphor | greens, like an old oscilloscope                    | amber                          |

## Save and wipe

MIDI control (USB host and MIDI learn) is not part of the menu in this version. What remains of this page are the two memory functions:

| Parameter | What it does                                                                                             |
|:----------|:---------------------------------------------------------------------------------------------------------|
| save      | Stores all settings (swarm, pitch, mix, view, CV targets) in flash. They are restored at the next start. |
| wipe      | Resets everything to defaults and erases the stored settings.                                            |

Without **save**, all changes are lost at power-off.

## Recipes

Starting points; values not listed stay at their defaults.

| Recipe       | Settings                                              | Result                                 |
|:-------------|:------------------------------------------------------|:---------------------------------------|
| Cloud        | size 400 ms, density 20, spray 2 s, width 100 %       | Wide, soft wash of the recent past     |
| Shimmer      | pitch +12, spread 12, quantize octaves, feedback 50 % | Rising octave halo that builds up      |
| Stutter      | size 150 ms, density 20, position 0, spray 0          | Glitchy machine-gun repeats            |
| Reverse room | reverse 70 %, size 800 ms, mix 70 %                   | Backwards swells around the dry signal |
| Freeze pad   | play a chord, touch in1, then turn spread and pitch   | Sustained pad from a frozen moment     |

## Troubleshooting and limits

| Symptom                                           | Cause / fix                                                                                                                                                      |
|:--------------------------------------------------|:-----------------------------------------------------------------------------------------------------------------------------------------------------------------|
| No grains audible                                 | mix at 0 % while nothing is plugged into in0.                                                                                                                    |
| Grains click                                      | Very short sizes click by nature; use a larger size. Clicks at high density: density × size is above 8 s, so the oldest grain is cut off; lower density or size. |
| Cloud gets very loud with feedback                | Lower feedback; above about 60 % the buffer saturates.                                                                                                           |
| MIDI knobs do nothing                             | MIDI control is not available in this version: USB and LRN were taken out of the menu because MIDI input did not work in tests.                                  |
| Settings gone after restart                       | Press **save** in the second ring of the radial menu (SAVE).                                                                                                     |
| density and spray back at default after an update | Since v0.11.2 both use a new scale, so older saved values are ignored once. Set them again and press SAVE; all other saved settings are kept.                    |
| Picture flickers or stutters                      | Lower glow and turn off rings or wave; every drawn pixel costs time.                                                                                             |

**Limits:** 8 grains at a time (the oldest is cut off when a new one starts, so above density × size = 8 s, for example 20 grains/s with 2 s grains, each grain lives only about 0.4 s and can click softly), 5.4 s of buffer at 48 kHz, grain length 150 ms to 2 s, pitch ±24 semitones plus CV.
