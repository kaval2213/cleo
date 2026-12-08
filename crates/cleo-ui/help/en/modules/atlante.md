# Atlante

Atlante is a sixteen-voice FM synthesizer whose voice is a bit-level model of a pair of chips of 1983: an operator chip that computes six sine operators a voice in one of 32 algorithms, and an envelope chip that gives each operator its level. Each operator is a sine whose phase another operator's output moves; the algorithm says which operator modulates which, and which are heard. Every number on the way, from the frequency words to the 12-bit output, is an integer as the chips have it, at the chips' own rate of 49096 Hz. It plays the notes of its patterns and MIDI notes, with velocity. The output is mono on both channels and is not clipped.

Atlante ships no sounds: a new module starts from VOICE INIT, a plain sine, and voices come from SysEx files ([Import…](#importing-voices)).

## The panel

The panel is the operator page: the header, the Voice group with the algorithm's picture, six operator rows (operator 1 at the top) and the Function strip. Every control is a field holding the chips' integer steps, showing its value as the instrument's display did. Drag a field up or down, turn the wheel over it, or click it and type a value: the shown text (`C3`, `+LIN`, `SINE`) or the integer. A value out of range is set to the nearest end. Fields take MIDI learn and automation as every control; automation and learned controllers set the nearest step. Nothing is smoothed: a level moves in its 1.5 dB steps, the LFO's speed in its steps, as on the instrument.

Notes are named in the instrument's octaves, C3 being MIDI key 60. A typed bare number in a note field is the key.

**Header.** The voice's NAME (10 characters), TRANSPOSE and POLY MONO, with the preset chooser, Import… and VOICE INIT.

- NAME takes the display's characters, codes 32 to 127, where 92 shows as ¥, 126 as → and 127 as ←; any other character becomes a space, and more than 10 are cut. The name is stored in the preset with the voice.
- VOICE INIT sets the voice to the plain sine below, turns every operator on and silences every voice. It is one undo step.

**Voice group.** ALGORITHM, FEEDBACK and OSC KEY SYNC; the LFO's WAVE, SPEED, DELAY, PMD, AMD, PMS and KEY SYNC; the pitch envelope's R1–R4 and L1–L4, with its curve under them. Right of the group, the algorithm's picture.

**Operator rows.** Each row: the operator's on switch; MODE, COARSE, FINE and DETUNE, with the frequency they give (RATIO's multiple to two decimals, FIXED's in Hz to four digits); OUTPUT LEVEL, KEY VELOCITY and AMS; R1–R4 and L1–L4 with the envelope's drawing and its four stage times under it; BREAK POINT, LEFT and RIGHT DEPTH, LEFT and RIGHT CURVE and RATE SCALING with the scaling curve; the row's copy menu.

**Function strip.** MASTER TUNE, BEND RANGE, BEND STEP, PORTAMENTO MODE, GLISSANDO, PORTAMENTO TIME; the four controllers' RANGE, PITCH, AMP and EG BIAS.

| Control | Range | Formula | An edit sounds |
|---|---|---|---|
| R1–R4 (each operator) | 0–99 | the envelope's rates ([below](#the-envelopes-and-scaling)): full to silence in 319 s at 0, 5.56 ms at 99 | at once |
| L1–L4 | 0–99 | the envelope's levels, 1.5 dB a step | at once |
| OUTPUT LEVEL | 0–99 | 0.75 dB a step from 20: 0, 6.8, 36.9, 59.5 and 90.3 dB below full at 99, 90, 50, 20 and 0 | next note |
| BREAK POINT | A−1 … C8 | the key where the scaling turns, MIDI key $p + 21$ | next note |
| LEFT DEPTH, RIGHT DEPTH | 0–99 | the scaling's depth on each side | next note |
| LEFT CURVE, RIGHT CURVE | −LIN, −EXP, +EXP, +LIN | the scaling's shape on each side | next note |
| RATE SCALING | 0–7 | faster stages toward the high keys | at once |
| AMS | 0–3 | the LFO's and the controllers' amplitude modulation on this operator | at once |
| KEY VELOCITY | 0–7 | velocity's effect on the level | next note |
| MODE, COARSE, FINE | RATIO, FIXED; 0–31; 0–99 | the operator's frequency ([below](#the-operators-and-the-algorithms)) | at once |
| DETUNE | −7 … +7 | 0.88 cents a step | at once |
| on switch | off, on | an operator off is silent | next note |
| ALGORITHM | 1–32 | which operators modulate which | at once |
| FEEDBACK | 0–7 | $\pi\,2^{\mathrm{FB} - 6}$ rad on the feedback operator, none at 0 | at once |
| OSC KEY SYNC | off, on | each note starts the six phases at 0 | next note |
| PITCH EG R1–R4, L1–L4 | 0–99 | the pitch envelope's rates and levels ([below](#the-pitch-envelope-the-lfo-the-controllers-and-the-bend)) | at once |
| LFO WAVE | TRIANGLE, SAW DOWN, SAW UP, SQUARE, SINE, S/HOLD | | at once |
| LFO SPEED, DELAY, PMD, AMD | 0–99 | 0.0645 to 50.9 Hz; the fade-in's delay; the pitch and amplitude depths | at once |
| PMS | 0–7 | the pitch depth's scale | at once |
| LFO KEY SYNC | off, on | each note restarts the LFO | next note |
| TRANSPOSE | C1 … C5 | a note plays the key $n + t - 24$ for TRANSPOSE's step $t$ (C3 is 24, no change) | next note |
| MASTER TUNE | ±75 cents | $(2t - 256) \cdot 1200 / 4096$ cents for its step $t$ 0–255: −75.00, −0.59, 0 and +74.41 at 0, 127, 128 and 255 | at once |
| POLY MONO | POLY, MONO | releases every note | at once |
| BEND RANGE, BEND STEP | 0–12; 0–12 | the bend's reach in semitones; with STEP above 0, steps of STEP semitones | next bend |
| PORTAMENTO MODE | RETAIN / FINGERED, FOLLOW / FULL TIME | the first name in POLY, the second in MONO | next note |
| GLISSANDO | off, on | the glide in semitone steps | at once |
| PORTAMENTO TIME | 0–99 | the glide's time, none at 0 | at once |
| WHEEL, FOOT, BREATH, AFTERTOUCH: RANGE | 0–99 | the controller's depth | at once |
| …: PITCH, AMP, EG BIAS | off, on | where the controller acts | at once |

Two kinds of control. The voice's, the operators' rows, the Voice group, TRANSPOSE and NAME, are what a preset stores, 155 values. The module's own, MASTER TUNE, POLY MONO, the Function strip and the six on switches, belong to the module in the song: a preset neither stores nor changes them, but loading one turns every operator on.

**When an edit sounds.** The rates, levels, frequencies, DETUNE, ALGORITHM, FEEDBACK, RATE SCALING, AMS, the pitch envelope, the LFO, MASTER TUNE and the controllers change the notes that sound at once. OUTPUT LEVEL, the scaling, KEY VELOCITY, the two syncs, TRANSPOSE, the on switches and PORTAMENTO MODE are read when a note starts, so they sound from the next note. BEND RANGE and BEND STEP take effect with the next bend message.

**Loading a voice cuts.** The voice's values are shared by all sixteen voices, so a note cannot finish on the old sound: loading a preset silences every voice at once and turns every operator on. If notes sound, the cut clicks.

**VOICE INIT** is algorithm 1, operator 1 at OUTPUT LEVEL 99 and ratio 1, the other five at 0, every rate 99, the levels 99, 99, 99, 0, the pitch envelope's rates 99 and levels 50, OSC KEY SYNC on, the LFO at SPEED 35 with its triangle, KEY SYNC on and PMS 3, TRANSPOSE C3, the name INIT VOICE. A new module starts from it, with MASTER TUNE at 0 cents, POLY, BEND RANGE 2 and STEP 0, RETAIN, GLISSANDO off, PORTAMENTO TIME 0, the wheel at RANGE 99 on PITCH, the other three controllers at RANGE 0 and off, and every operator on.

**Copy.** Each row's copy menu, "Copy envelope and scaling to OP n", writes the row's R1–R4, L1–L4, BREAK POINT, depths, curves and RATE SCALING into another operator, keeping that operator's frequency, level, KEY VELOCITY and AMS. It silences every voice, as a load does.

**Undo.** A preset's load (an imported voice's too), VOICE INIT and a copy are each one undo step, named "Atlante: load E.PIANO 1", "Atlante: VOICE INIT", "Atlante: copy OP2 envelope to OP5". Undo and redo write the 155 values, the name and the six on switches back, silencing every voice, so undoing a load gives back the voice as it was edited. A single control's edit is not an undo step, as on every module.

**The drawings.** The algorithm's picture, the envelopes, the scaling curves and the pitch envelope's curve follow the values; they show and set nothing.

- The algorithm's picture: the heard operators (the carriers) on the bottom row, each modulator a row above its highest target, a line from a modulator down to each target, a bar under the carriers for the output, and the feedback as a loop from its source back into its target. An operator turned off is dimmed.
- An envelope: R1–R4 and L1–L4 as the envelope chip counts them at C3 with the row's RATE SCALING and the full level (OUTPUT LEVEL and velocity left out: the curve is the shape), from silence to L1, L2 and L3, a gap for the held key, then L4. Levels run 0 to 96 dB below full. Time runs as $\log_2(1 + t / 1\ \text{ms})$ within each stage, so 0.65 ms and 319 s both fit; each stage's time is written under it.
- The pitch envelope's curve: the same, in cents around the key's pitch, at least ±100 cents.
- The scaling curve: the row's level over the keys 0–127 in dB, in steps of three keys, the break point marked.

The track's fader is the volume.

## The operators and the algorithms

**Frequency.** In RATIO mode an operator runs at

$$f = f_{\text{key}} \cdot c\,(1 + \mathrm{FINE} / 100),$$

$c$ COARSE, 0.5 at 0: at A4, 220.06, 440.12, 880.25 and 13640.44 Hz at COARSE 0, 1, 2 and 31, 660.18 and 875.38 Hz at COARSE 1 with FINE 50 and 99. In FIXED mode it takes no key:

$$f = 10^{\,c \operatorname{mod} 4} \cdot 2^{\,136\,\mathrm{FINE} / 4096}\ \text{Hz},$$

1, 10, 100 or 1000 Hz at FINE 0, up to 9.77 times that at 99. DETUNE moves it by 0.88 cents a step, −7 to +7.

The chips work in frequency words, 4096 an octave, and the operator's phase step is the word's exponential, quantized to 1/2048 of its octave: A4 sounds at 440.123 Hz (+0.48 cents), and every key from 12 to 127 at ratio 1 lies within +0.09 to +1.36 cents of equal temperament. The phase is 23 bits. So two operators meant to coincide may lie a fraction of a cent apart and beat slowly, as on the chips.

**The sine.** The phase's top 12 bits plus the modulation address a table of $\log_2 \sin$ in 1/1024 octave; the operator's level is added as an attenuation in the same units, and a table of $2^x$ turns the sum back into a 14-bit sample with its sign. So a level is a pure shift in octaves, and the quietest sample is exactly 0.

**Modulation.** An operator's output moves its target's phase. At OUTPUT LEVEL 99 a modulator swings its target's phase by $4\pi$ rad, two cycles. Several modulators of one target add.

**Feedback.** The feedback operator's last two outputs, summed, return into one operator's phase: FEEDBACK $\mathrm{FB}$ gives $\pi\,2^{\mathrm{FB} - 6}$ rad on their mean at full level, doubling a step, from $\pi/32$ at 1 to $2\pi$ at 7; at 0 none. The feedback is taken after the carriers' compensation (below), so on a carrier it is weaker where the algorithm has several carriers: algorithm 32's operator 6 at FEEDBACK 7 sounds as a lone operator at about 4.4. In algorithms 4 and 6 the feedback is a loop through three operators (6, 5, 4 and back to 6) and two (6, 5 and back to 6), not operator 6 into itself.

**The carriers' compensation.** An algorithm with more carriers turns each down, so their sum stays near full: −6.02, −9.78, −12.04, −14.30 and −15.80 dB for 2 to 6 carriers.

**OSC KEY SYNC** on starts the six phases at 0 with each note, so every note begins alike; off, the phases run on and each note starts where they are.

**The output.** Each voice's sample goes through the chips' converter as a sign, an 11-bit mantissa and a 2-bit exponent, so quiet passages keep their detail; the sixteen voices are summed, then a two-pole low pass at 16 kHz. The chips run at 49096 Hz whatever the device's rate; their own fold-over (sidebands above 24548 Hz reflected down) is part of the sound and kept. The sum is read at the device's rate through a band-limited interpolator. One voice at full is 0 dBFS.

**The 32 algorithms.** Operators drawn as on the panel: carriers at the bottom, the output bar under them, the feedback a loop.

<algorithm n="1"/>
<algorithm n="2"/>
<algorithm n="3"/>
<algorithm n="4"/>
<algorithm n="5"/>
<algorithm n="6"/>
<algorithm n="7"/>
<algorithm n="8"/>
<algorithm n="9"/>
<algorithm n="10"/>
<algorithm n="11"/>
<algorithm n="12"/>
<algorithm n="13"/>
<algorithm n="14"/>
<algorithm n="15"/>
<algorithm n="16"/>
<algorithm n="17"/>
<algorithm n="18"/>
<algorithm n="19"/>
<algorithm n="20"/>
<algorithm n="21"/>
<algorithm n="22"/>
<algorithm n="23"/>
<algorithm n="24"/>
<algorithm n="25"/>
<algorithm n="26"/>
<algorithm n="27"/>
<algorithm n="28"/>
<algorithm n="29"/>
<algorithm n="30"/>
<algorithm n="31"/>
<algorithm n="32"/>

## The envelopes and scaling

**Stages.** A note enters L1 at R1 from wherever the envelope stands (silence for a free voice, its last level for a voice taken while it rings), then L2 at R2 and L3 at R3, which holds until the note ends; then L4 at R4. A stage toward a louder level is an attack, toward a quieter one a decay.

**Levels.** L 0–99 sets the stage's level in steps of 1.5 dB from 20 up (below 20 the steps grow toward silence); two neighbouring values share a step. Silence is 89.9 dB below full: the envelope stops there.

**Rates.** A decay falls in a straight line in dB:

$$0.2819 \cdot 2^{\lfloor q/4 \rfloor} \left(1 + \frac{q \operatorname{mod} 4}{4}\right)\ \text{dB/s}, \qquad q = \left\lfloor \frac{164\,R}{256} \right\rfloor + \text{the rate scaling's term},$$

$q$ at most 63. An attack takes off a step that grows with the distance to full, so it is fast when quiet and near linear in amplitude; it starts no quieter than 40 dB above silence, a jump that makes a slow attack audible at once. From full to silence and back:

| R | 0 | 20 | 25 | 40 | 50 | 60 | 75 | 80 | 99 |
|---|---|---|---|---|---|---|---|---|---|
| decay | 319 s | | 19.9 s | | 1.25 s | | 77.9 ms | | 5.56 ms |
| attack | | 4.94 s | | 494 ms | | 51.5 ms | | 5.48 ms | 0.65 ms |

**Rate scaling.** RATE SCALING $RS$ adds $\lfloor RS \cdot \min(\max(k - 7, 0), 31) / 8 \rfloor$ to every stage's $q$, $k$ the key's group of three keys (C3 is group 19): nothing up to C0, up to 27 at the top with RS 7, so high notes decay faster, as a string's do.

**OUTPUT LEVEL** sets the operator's level at the note's start, 0.75 dB a step from 20 up.

**Level scaling.** Around BREAK POINT each side follows its curve, by groups of three keys counted from the break point's group: LIN $8i$ and EXP $\lfloor 2.1 \cdot 2^{i/4} \rfloor$ (below 10, $i$) at step $i$, held at 255; times $\lfloor 660\,d / 256 \rfloor / 256$ for the side's depth $d$, it is the number of OUTPUT LEVEL's 0.75 dB steps, at most 127. A − curve turns the operator down away from the break point, a + curve up, never past full. The break point's own group already takes the right curve's first step.

**Velocity.** KEY VELOCITY $s$ sets how much MIDI velocity moves the operator's level, against $s = 0$ (velocity ignored):

| KEY VELOCITY | velocity 1 | 16 | 32 | 64 | 100 | 127 |
|---|---|---|---|---|---|---|
| 1 | −5.3 dB | −4.5 | −3.4 | −1.5 | +0.4 | +0.8 |
| 2 | −10.5 | −9.0 | −7.1 | −3.4 | +0.4 | +1.5 |
| 3 | −15.8 | −13.5 | −10.9 | −4.9 | +0.8 | +2.3 |
| 4 | −21.1 | −18.4 | −14.7 | −6.8 | +0.8 | +3.0 |
| 5 | −26.3 | −23.0 | −18.1 | −8.3 | +1.1 | +3.8 |
| 6 | −31.6 | −27.5 | −21.8 | −10.2 | +1.1 | +4.5 |
| 7 | −36.9 | −32.0 | −25.6 | −11.7 | +1.5 | +5.3 |

An operator cannot pass full: at OUTPUT LEVEL 99 with no scaling the loudest is +4.1 dB.

OUTPUT LEVEL, the scaling and velocity are fixed when a note starts and hold for it.

## The pitch envelope, the LFO, the controllers and the bend

These run on a timer of 384.4 Hz, as the instrument's processor did, so their steps are part of the sound: the pitch envelope moves every second tick, up to 75 cents a step at R 99.

**The pitch envelope** moves every voice's pitch (not a FIXED operator's). A note sets it to L4 and runs R1 toward L1, R2 toward L2, R3 toward L3, held until the note ends, then R4 toward L4. The levels are 37.5 cents a step from 17 to 85, 0 at 50; the ends bend further:

| L | 0 | 17 | 50 | 85 | 99 |
|---|---|---|---|---|---|
| cents | −4800 | −1237.5 | 0 | +1312.5 | +4762.5 |

The rates in octaves a second:

| R | 0 | 25 | 50 | 75 | 99 |
|---|---|---|---|---|---|
| octaves/s | 0.0469 | 0.657 | 1.92 | 4.41 | 11.96 |

A stage ends when it comes within a step of its level, then jumps there: a falling stage up to 75 cents early.

**The LFO** is one for the module, shared by the sixteen voices. SPEED sets its frequency, $a = \lfloor 660\,\mathrm{SPEED}/256 \rfloor$ (1 at 0):

$$f = \frac{384.4\ \text{Hz}}{65536} \cdot \begin{cases} 11\,a & a < 160 \\ a \left(\lfloor (a - 160)/4 \rfloor + 11\right) & a \ge 160 \end{cases}$$

0.0645 Hz at 0, 3.29 at 20, 6.65 at 40, 9.94 at 60, 16.9 at 70, 26.6 at 80, 50.9 at 99. The waves are 8-bit: the triangle, the saws down and up, the square, the sine and S/HOLD, a new random value each cycle. KEY SYNC on restarts the LFO with each note.

**DELAY.** With DELAY above 0, each note restarts the delay, then the LFO's depth fades in: from 86 to 180 ms at DELAY 20, 312 to 643 ms at 50, 1121 to 1782 ms at 80, 2661 to 3322 ms at 99. The LFO is one, so a new note restarts the fade for every voice that sounds.

**Pitch modulation.** PMD sets the depth, PMS scales it. At PMD 99 a square's trough:

| PMS | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
|---|---|---|---|---|---|---|---|
| cents | −47.0 | −93.8 | −149.2 | −252.1 | −429.2 | −708.2 | −1182.4 |

**Amplitude modulation.** AMD sets the depth; each operator's AMS sets how much it takes: at AMD 99 the LFO's trough is 42.1 dB below its crest at AMS 3, 21.1 at 2, 10.5 at 1, none at 0; at AMD 50 5.8, 2.9 and 1.5 dB. An operator at AMS 3 follows the LFO linearly in amplitude.

**The controllers.** The modulation wheel (CC 1), the foot controller (CC 4), the breath controller (CC 2) and channel aftertouch, from MIDI on any channel. Each has a RANGE and three switches:

- PITCH: the controller adds its depth $\lfloor \mathrm{RANGE}' v / 256 \rfloor$ ($\mathrm{RANGE}' = \lfloor 660\,\mathrm{RANGE}/256 \rfloor$, $v$ twice the MIDI value) to the LFO's pitch depth, PMD's term and the other controllers on PITCH summed and held at full: at RANGE 99 and full, the LFO at PMS 7 swings +1167.4 cents.
- AMP: the same into the amplitude depth: at full, AMS 3's trough 38.6 dB.
- EG BIAS: at rest the controller turns the operators with AMS down by its range, and opens them as it rises (a breath controller's swell): at RANGE 99, 48 dB at AMS 3 at rest, nothing at full.

So the wheel at RANGE 99 on PITCH, the default, gives a vibrato that the wheel opens.

**The bend.** MIDI pitch bend's coarse 7 bits only, as the instrument: steps of 1/64 of the range. With BEND STEP 0, BEND RANGE 0–12 semitones each way, 21.5 units a semitone: at RANGE 2 the ends are −200 and +198.4 cents. With BEND STEP 1–12 the bend moves in steps of STEP semitones and always spans an octave each way, whatever RANGE. The bend moves every operator, a FIXED one too.

## Voices, POLY and MONO, portamento

**TRANSPOSE** moves the notes by whole keys, C1 to C5 for −24 to +24, C3 none; a key is held within MIDI's 0–127. It moves the scaling and the rate scaling with the pitch.

**POLY.** Each note takes the next voice in turn whose key is not held, so a released note rings until its voice comes round again. A voice ringing or held by the sustain pedal is taken as it stands: its envelope goes on from where it is. With all sixteen keys held, a seventeenth takes the voice that started first, fading it out over 1 ms.

**MONO.** One voice. A key with none other held starts a note; a key played while others are held is legato: the envelopes, the pitch envelope and the LFO go on, and the levels stay those of the first key. The second key sets the direction: up if it is not below the sounding key, else down. From then on a new key sounds only if it lies that way, else it waits; releasing a key with others held sounds the highest held key (up) or the lowest (down). So with two keys the last sounds; with more, the highest after an upward start, the lowest after a downward one.

**POLY MONO** switched, or CC 126 and 127, releases every note. CC 123 releases every note.

**The sustain pedal**, CC 64 at 64 and above: a released key's voice keeps sounding, marked sustained, and may be taken by a new note; lifting the pedal releases them. In MONO the last key released under the pedal keeps the voice until the pedal lifts.

**Portamento** glides while the portamento switch is on: CC 65, on at 64 and above. It starts on and stays so until a CC 65 turns it off. PORTAMENTO TIME sets the glide; CC 5 sets it too. The glide is fast at first and slows by quarter octaves, then moves at a constant step over the last three semitones; a rise is faster than a fall. From the last note's pitch until the new note's sounds:

| TIME | +1 | +12 | −12 | +24 | −24 semitones | glissando +12 |
|---|---|---|---|---|---|---|
| 1 | 7.8 ms | 33.8 ms | 39.0 ms | 44.2 ms | 49.4 ms | 59.8 ms |
| 20 | 18.2 ms | 85.9 ms | 96.3 ms | 112 ms | 122 ms | 65.0 ms |
| 40 | 33.8 ms | 174 ms | 195 ms | 232 ms | 252 ms | 127 ms |
| 60 | 70.2 ms | 382 ms | 419 ms | 507 ms | 554 ms | 273 ms |
| 80 | 164 ms | 908 ms | 1.00 s | 1.20 s | 1.31 s | 648 ms |
| 99 | 1.79 s | 10.0 s | 11.1 s | 13.3 s | 14.5 s | 7.11 s |

At TIME 0 there is no glide. A glide of more than 8 octaves lands at once.

**GLISSANDO** on: the glide moves in semitone steps on the key grid and lands on the key exactly.

**The modes.**

- POLY RETAIN: a new note glides from the last note's pitch, on whichever voice it sounded; the other voices keep theirs.
- POLY FOLLOW: every voice whose key is not held, ringing or sustained, glides to the new note too; held voices keep their pitch. With the sustain pedal down a sustained chord slides into each new note.
- MONO FINGERED: a legato note glides, with the switch on or off; a first key does not.
- MONO FULL TIME: with the switch on every note glides, a first key from where the voice was left.

The switch is read when keys are played: turned off, it lets a glide under way finish.

## Importing voices

Import… in the header reads a SysEx file (`.syx`) of the instrument's voice dumps:

- a single voice, 163 bytes: `F0 43 0n 00 01 1B`, 155 data bytes, the checksum, `F7`;
- a bank of 32 voices, 4104 bytes: `F0 43 0n 09 20 00`, 32 packed voices of 128 bytes, the checksum, `F7`.

Every voice dump in the file is read, on any channel. Each voice becomes a user preset in the song with its name: a bank's 32 in a submenu of the preset chooser named after the file, a single voice at the end of the user presets. The first imported voice is loaded, as a preset's load (one undo step, every voice silenced). A voice with no name takes the file's name and its number in the file.

The import is lenient and says what it read differently, in one notice after the voices are added:

- a bad checksum or none: the voice is loaded;
- a truncated bank: its whole voices are loaded;
- bytes after the checksum: ignored;
- another message (a performance, a parameter change, another maker's): skipped;
- a file of exactly 155 or 4096 bytes without a SysEx header: read as bare voice data;
- a value out of its range: set to the nearest end, naming the voice, the parameter and the value. The ranges: rates, levels, BREAK POINT, depths, OUTPUT LEVEL, FINE, the pitch envelope, LFO SPEED, DELAY, PMD and AMD 0–99; the curves and AMS 0–3; RATE SCALING, KEY VELOCITY, FEEDBACK and PMS 0–7; MODE and the two syncs 0–1; COARSE 0–31; DETUNE 0–14; ALGORITHM 0–31 (shown 1–32); LFO WAVE 0–5; TRANSPOSE 0–48; the name's characters 32–127.

A truncated single voice is refused with a warning; a file with no voice is an error and adds nothing. The name shows the display's three characters of its own: ¥ for 92, → for 126 and ← for 127.

A dump holds no Function settings and no operator switches: they stay as the module has them, and every operator is turned on.

## How it works

The operator chip is modelled from Ken Shirriff's analysis of its die (righto.com, 2021–2022) and US patent 4,554,857: the 23-bit phase adder, the $\log_2\sin$ and exponential tables, each regenerated from its formula and checked bit for bit against the die's rows, the algorithm table's 32 × 6 words read from the die, which route each operator's output into the modulation, the sum or the feedback register, and the output's floating-point converter. Everything the instrument's processor computes, the frequency words, the envelope chip's registers, the level scaling and velocity, the pitch envelope, the LFO, the controllers, the bend, the voice assignment and portamento, follows its firmware (version 1.8, from an annotated disassembly). The envelope chip's die is not published: its counter, rates, attack and tick patterns follow Raph Levien's measurements of the instrument.

Each voice is an integer stream at 49096 Hz, as the chips compute it; nothing in it is floating point, so it is the same on every computer. A sound engine of the same family (Levien's, 2012) served as a check of the frequencies, harmonics, envelopes and LFO, within the differences its own interpolated tables and exact frequencies give. The sum of the voices is read at the device's rate through a windowed-sinc interpolator, band-limited at 20 kHz. See [the interpolator](page:theory/interpolator).
