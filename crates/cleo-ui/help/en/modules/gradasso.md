# Gradasso

Gradasso is a monophonic synthesizer whose voice is a model of an analog circuit of 1971, part by part. Three oscillators, each with six waves, and a white or pink noise meet in a passive mixer, which drives a four-stage transistor ladder low-pass filter with its emphasis loop, then an amplifier, under two contours. Oscillator 3 can leave the keyboard and serve, with the noise, as the modulation source that the MODULATION wheel sends to the oscillators and the filter. The lowest held key sounds, and the contours restart only when a key goes down with none held. It plays the notes of its pattern's 16 steps, or MIDI notes. The output is mono on both channels and is not clipped.

## The panel

Every knob is a position $p$ from 0 to 1, shown 0.0 to 10.0 where its value has no unit of its own; every knob moves continuously, and the switches have the positions they name. Several parts are audio-taper pots, whose share of the resistance from the low end is

$$a(p) = \frac{k^p - 1}{k - 1}, \quad k = \left(\frac{1}{0.15} - 1\right)^2,$$

15 % at the middle.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Gradasso has no factory patterns; both can be undone.

**Notes.** The step roll: 16 steps against the pattern's 37 notes, three octaves.

- Edit: a click on an empty cell places a note, a vertical drag on a note changes its pitch, a right click or a right drag deletes notes, Shift+click shows the pattern in the piano roll.
- Link: drag from a note to the next note after it to link them; drag again to remove the link. A linked note sounds with the gate held, legato, so the contours do not restart; a link to the same note is a tie. A link shows as an elbow line. Whether the pitch glides is GLIDE's alone, linked or not.
- A step's gate is high for the first half of the step, and held into the next step when that step is linked.
- A note's level is kept with it and changes nothing: every note sounds alike.

The octave switch beside it sets where the pattern's three octaves lie, from C0–C3 to C3–C6. The switch is part of the pattern: each pattern keeps its own, and it has no MIDI learn and no undo.

**Header.** TUNE, −270.2 to +279.3 cents on all three oscillators, shown in cents, in tune at the middle, where it starts (below). It belongs to the module, not to the sound: a preset neither stores nor changes it.

The machine's sections follow, left to right.

| Control | Group | Formula |
|---|---|---|
| Bend | Controller | the PITCH wheel $b$, $-1$ to 1 (shown −10.0 to 10.0), back to 0 on release; MIDI pitch bend sets it as $(v - 8192) / 8192$: $6\,b$ semitones on the three oscillators, never the filter |
| Mod | Controller | the MODULATION wheel $m$, 0 to 1; MIDI CC 1 sets it as $v / 127$: the share of [the modulation mix](#the-modulation-mix-and-the-wheels) that reaches its destinations, exactly 0 at 0 |
| GLIDE ON | Controller | the glide on; while it is off, the GLIDE foot switch turns it on (below) |
| DECAY | Controller | on: the contours release by their DECAY; off: within 15 ms, unless the DECAY foot switch is held (below) |
| GLIDE | Controller | the glide's time constant $\tau_G = (330\ \Omega + 5\ \text{M}\Omega \cdot a(p)) \cdot 1\ \mu\text{F}$, shown as $\tau_G$: 0.33 ms at 0, 0.75 s at 5.0, 5.0 s at 10 |
| MODULATION MIX | Controller | 0.840, 0.746, 0.608, 0.392 and 0 of oscillator 3 at 0, 2.5, 5.0, 7.5 and 10, the noise mirrored |
| OSCILLATOR MODULATION | Controller | the modulation into the three oscillators at 1 V an octave, oscillator 3 then modulating itself |
| RANGE | Osc 1, Osc 2, Osc 3 | LO, 32', 16', 8', 4', 2': $r = -4, -2, -1, 0, 1, 2$ octaves |
| WAVEFORM | Osc 1, Osc 2, Osc 3 | triangle; shark tooth (oscillator 3: reverse saw); saw; rectangles high for 50, 35 and 15 % of the period |
| FREQUENCY | Osc 2, Osc 3 | $\tfrac{9}{12}(2p - 1)$ octaves, a major sixth either way; oscillator 3 with KEYBOARD CONTROL off $3\,(2p - 1)$ |
| KEYBOARD CONTROL | Osc 3 | off: oscillator 3 ignores the key, 0.682 to 43.7 Hz in LO |
| OSC 1, OSC 2, OSC 3, NOISE | Mixer | each source's level into the filter, a passive sum: −13.2, −7.5 and −3.6 dB at 2.5, 5.0 and 7.5 against full |
| OSC 1 ON, OSC 2 ON, OSC 3 ON, NOISE ON | Mixer | each source into the mixer on or off |
| NOISE COLOR | Mixer | WHITE, PINK: the noise the mixer hears; the modulation hears pink with WHITE and red with PINK |
| CUTOFF | Filter | $625\ \text{Hz} \cdot 2^{\text{oct}}$, CUTOFF −5 to +5 octaves: 18.3 Hz at 0, 625 Hz at 5.0, 21.3 kHz at 10 with the KEYBOARD CONTROLs off (below) |
| EMPHASIS | Filter | the resonance loop's gain: 0.14, 0.34, 0.84, 2.16, 4.00 and 6.32 at 0, 2.5, 5.0, 7.5, 9.0 and 10; the filter rings by itself from 9.06 |
| AMOUNT OF CONTOUR | Filter | 1.98, 3.94, 5.94 and 8.08 octaves at the filter contour's peak at 2.5, 5.0, 7.5 and 10 |
| FILTER MODULATION | Filter | the modulation into the cutoff |
| KEYBOARD CONTROL 1, 2 | Filter | the cutoff following the key by 0.337 and 0.671 octave an octave, both together 1.000 |
| ATTACK | Filter, Loudness contour | the time constant $\tau_A = (100\ \Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 10\ \mu\text{F}$, shown as $\tau_A$ |
| DECAY | Filter, Loudness contour | the time constant $\tau_D = (400\ \Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 10\ \mu\text{F}$, shown as $\tau_D$ |
| SUSTAIN | Filter, Loudness contour | the share of the peak (below), all of it at 10 |

A preset stores every control but TUNE, the two wheels included. The DECAY and GLIDE foot switches, MIDI CC 64 and CC 65, are not controls: they come from MIDI only (below). Channel aftertouch sets nothing.

**TUNE** is a pot across a divider, its wiper into the three oscillators' summers:

$$t(p) = \frac{51.1\ \text{k}\Omega \cdot V}{560\ \text{k}\Omega + 3\,R} - t(0.5), \quad V = 10\ \text{V} \cdot \frac{5.1\ \text{k}\Omega + 5\ \text{k}\Omega \cdot p}{10.1\ \text{k}\Omega}, \quad R = 5\ \text{k}\Omega \cdot \frac{(1 - p)\,(5.1\ \text{k}\Omega + 5\ \text{k}\Omega \cdot p)}{10.1\ \text{k}\Omega}$$

octaves for its position $p$: −270.2, −135.9, 0, +138.1 and +279.3 cents at 0, 2.5, 5.0, 7.5 and 10, a little wider upward. It moves oscillator 3 with KEYBOARD CONTROL off too; the filter does not follow it.

The track's fader is the volume.

## The oscillators, the mixer, the noise, the contours, the amplifier and the glide

**Keys.** The lowest held key sounds. The contours start only when a key goes down with none held: a key struck while another is held changes the pitch without restarting them, and releasing the lowest key falls back to the lowest still held. After the last key is up the pitch stays at that key's, so the next key glides from it when the glide is on. MIDI notes and the pattern's steps follow the same rule.

**Pitch.** Each oscillator runs at 1 V per octave:

$$f = 87.307\ \text{Hz} \cdot 2^{\,(n - 41)/12 + r + k + t + 6 b / 12 + v_m}$$

for MIDI key $n$ (glided), RANGE's $r$, FREQUENCY's $k$ (oscillator 1 has none), TUNE's $t$, the PITCH wheel $b$ and $v_m$ the modulation's volts with OSCILLATOR MODULATION on. So A4, MIDI 69, is 440 Hz at 8' with the knobs at their middle. The keyboard's 44 keys are MIDI 41 to 84, F2 to C6; other keys play too, the scale continuing beyond them, and every frequency is held at 20 kHz. The converters are exact: no tracking error and no drift. With KEYBOARD CONTROL off, oscillator 3 takes $(n - 41)/12 = 0$ and its FREQUENCY spans six octaves, $3\,(2p - 1)$: 0.682 Hz at 0, 5.46 Hz at 5.0 and 43.7 Hz at 10 in LO, a few beats a second. The oscillators run free: a key changes their pitch, never their phase.

**The waves.** The triangle and the saw swing 3.4 V peak to peak around 0, the saw rising; the rectangles go from 0 to 3.5 V, high for the last 50, 35 or 15 % of the period: square, wide and narrow. The shark tooth of oscillators 1 and 2 is $0.825\,v_\text{tri} + 0.175\,v_\text{saw}$, a triangle leaning toward the saw; oscillator 3 has the reverse saw in its place, a falling ramp.

**The mixer** is passive: each VOLUME pot's wiper, through 33 kΩ (the noise's through 12 kΩ), meets the others on the filter's 470 Ω input, so each source's level depends a little on the others' settings, and a switch that opens a branch changes the rest's level. Each source alone at full, at A3: the saw 55.3 mV peak to peak (13.7 mV rms), the triangle 47.5 mV, the shark tooth 27.7 mV, the square 57.5 mV. A capacitor after the mixer cuts below 0.5 to 1.4 Hz, by how many branches are closed.

**Overload.** The mixer feeds the filter's input transistor pair straight, whose $\tanh$ bends loud mixes: at full VOLUME one saw is 0.36 dB below linear in rms, two 0.74 dB, three 1.13 dB, a warm thickening rather than a clip. Loud mixer settings are the way to drive the filter.

**The noise** is white, or pink through a network falling 3.2 dB an octave from 100 Hz to 5 kHz, both 0.489 V rms; NOISE at full gives 19.3 mV rms at the filter's input, above the full saw's 13.7 mV.

**The contours.** Two, the filter's and the loudness's, each one 10 µF capacitor. A trigger charges it from where it stands toward 9.3 V through ATTACK with the time constant

$$\tau_A = (100\ \Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 10\ \mu\text{F}$$

until the peak, which is SUSTAIN's top: 5.00 V for the loudness contour, 3.73 V for the filter's. So the attack ends at $0.771\,\tau_A$ (loudness) and $0.512\,\tau_A$ (filter): the loudness's in 0.77 ms at 0, 1.16 s at 5.0 and 7.71 s at 10. The contour then falls toward SUSTAIN through DECAY with

$$\tau_D = (400\ \Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 10\ \mu\text{F},$$

4 ms at 0, 1.50 s at 5.0, 10.0 s at 10. SUSTAIN's pot is loaded, so its share of the peak is below its position: 0.227, 0.441 and 0.682 at 2.5, 5.0 and 7.5 (loudness), 0.195, 0.408 and 0.655 (filter), all of it at 10.

**The release and DECAY.** When the gate falls, both contours fall toward 0. With DECAY on, each through its DECAY knob, $\tau_D$. With DECAY off, through 1.5 kΩ beside it: at most 15 ms, a quick end without a click. While DECAY is off, holding the DECAY foot switch (MIDI CC 64 at 64 or more) gives the knobs back.

**The amplifier** is linear in the loudness contour, its gain the contour over its 5.00 V peak. Below $10^{-4}$, −80 dB, its output is exactly 0.

**The glide.** The key's voltage charges a capacitor through GLIDE:

$$\tau_G = (330\ \Omega + 5\ \text{M}\Omega \cdot a(p)) \cdot 1\ \mu\text{F},$$

0.33 ms at 0, 0.75 s at 5.0, 5.0 s at 10; an octave lands within one cent after $7.09\,\tau_G$. It is an RC in volts, so the pitch approaches its target exponentially, fast at first. It acts while GLIDE ON is on, or while the GLIDE foot switch (MIDI CC 65 at 64 or more) is held with GLIDE ON off; otherwise the pitch jumps. With no key held the capacitor holds the last key's pitch. The glided key feeds the oscillators that follow the keyboard and the filter's KEYBOARD CONTROLs.

## The filter

**The cutoff.** The filter's four stages sit at

$$f_c = 625\ \text{Hz} \cdot 2^{\text{oct}}, \quad \text{oct} = \frac{1}{G \cdot V_T \ln 2} \sum_i \frac{V_i}{R_i}, \quad V_T = 25.7\ \text{mV},$$

a passive sum onto 1.941 kΩ of each closed branch: CUTOFF's $20\,p - 10$ V through 200 kΩ, the glided key's $(n - 41)/12$ V through 300 kΩ with KEYBOARD CONTROL 1 and through 150 kΩ with KEYBOARD CONTROL 2, the filter contour through AMOUNT OF CONTOUR and 47 kΩ, the modulation through 33 kΩ with FILTER MODULATION on; $G$ is the node's conductance, each pot's own resistance in its branch. With both KEYBOARD CONTROLs on and FILTER MODULATION off, CUTOFF reads octaves, −5 to +5, and the cutoff follows the key an octave an octave: 19.5 Hz to 20.0 kHz at F2. KEYBOARD CONTROL 1 alone follows it by 0.337, a third, and 2 alone by 0.671, two thirds. A branch switched in or out moves the others' scale: with both KEYBOARD CONTROLs off CUTOFF spans 18.3 Hz to 21.3 kHz, and FILTER MODULATION on moves CUTOFF 0 from −5.09 to −4.83 octaves. The cutoff stops at 38.9 kHz, where the ladder's current source saturates.

**AMOUNT OF CONTOUR** passes the filter contour to the cutoff: at the contour's 3.73 V peak 1.98, 3.94, 5.94 and 8.08 octaves at 2.5, 5.0, 7.5 and 10.

**EMPHASIS.** The filter's output returns to its input through EMPHASIS, a reverse audio pot. The loop thins the pass band, with nothing to make it up; even at 0 it feeds back a little. At 200 Hz with a 2 kHz cutoff:

| EMPHASIS | 0 | 5.0 | 7.5 | 9.0 |
|---|---|---|---|---|
| pass band | −1.28 dB | −5.30 dB | −9.96 dB | −13.96 dB |

Two capacitors in the loop, near 15 Hz, turn its phase at the bottom, so the loss falls off below them. From 9.06 the filter oscillates by itself: a sine a little below the cutoff, 0.959 of it at 1 kHz (−73 cents) and 0.944 from 10 to 20 kHz (−99 cents) at EMPHASIS 10, 0.979 and 0.964 at 9.5; its level 0.30 V peak to peak at 9.5 and 0.39 to 0.41 V at 10. With both KEYBOARD CONTROLs on it plays within 26 cents of equal steps from 1 to 20 kHz. Below a cutoff of about 100 Hz the loop's capacitors stop it: at 10 a 100 Hz cutoff rings at 111.3 Hz, a 50 Hz one not at all. A trace of the transistors' own noise starts the oscillation from silence; below the onset silence in gives silence out.

**The filter's output** goes through a transistor pair whose $\tanh$ swings at most ±0.79 V, the output's full scale: one full saw through the open filter peaks near −8 dBFS, 0.63 V peak to peak, 0.25 dB below linear; three, 1.35 V, 1.84 dB below, the input pair, the stages and the output pair bending together.

## The modulation mix and the wheels

**The sources.** Oscillator 3's selected wave, the reverse saw among them, and the noise: pink while the mixer hears white, red while it hears pink. The red noise is the pink through a 106 Hz pole, pink below 100 Hz and falling 8.7 dB an octave above, 0.244 V rms. Both are the same noise source as the mixer's. Oscillator 3 is a modulation source in any range; in LO with KEYBOARD CONTROL off it runs from 0.68 to 44 Hz, and it can be switched out of the mixer while it modulates.

**MODULATION MIX** is a pot with its wiper grounded between the two sources, so turning it fades one in as it shorts the other: oscillator 3 alone at 0, the noise alone at 10, 0.608 of each at 5.0. An amplifier of gain 91/43 follows it.

**The MODULATION wheel** turns a rheostat to ground at the amplifier's output, so its share rises quickly at first and flattens: 0.192, 0.334, 0.443 and 0.529 of the amplifier's output at 2.5, 5.0, 7.5 and 10 (OSCILLATOR MODULATION alone; 0.520 at full with both destinations on), and exactly 0 at 0. The amplifier only sources current upward, so the modulation cannot rise above 1.09, 1.28, 1.48 and 1.69 V at those positions: the triangle and the saws pass, the rectangles are cut at the top. At full wheel, MODULATION MIX 0:

| oscillator 3 | pitch | cutoff |
|---|---|---|
| triangle | $\pm 9.06$ semitones | $\pm 2.17$ octaves |
| saw, reverse saw | $\pm 8.9$ semitones, a ramp up or down | |
| rectangles | 0 to +10.9 semitones | 0 to +2.58 octaves |

The noise at MODULATION MIX 10 moves the pitch by 98 cents rms at wheel 2.5 and 272 cents at 10 when pink, 55 and 151 cents when red.

**OSCILLATOR MODULATION** sends the modulation into all three oscillators at 1 V an octave, whatever oscillator 3's KEYBOARD CONTROL: a triangle in LO gives vibrato, a rectangle a trill, the saw upward glissandi, oscillator 3 at audio rates frequency modulation. Oscillator 3 then modulates itself: a symmetric wave slows it (its triangle in LO at FREQUENCY 5.0 runs at 5.457 Hz alone, 5.355 Hz at wheel 5.0, 5.215 Hz at 10), the saw bends its own ramp, and at audio rates oscillator 3 brightens as the wheel rises.

**FILTER MODULATION** sends the modulation into the cutoff's sum through 33 kΩ, a branch of its own that also moves the other branches' scale ([the filter](#the-filter)).

**The PITCH wheel** bends the three oscillators by $6\,b$ semitones, half an octave either way, linear and unsmoothed, oscillator 3 with KEYBOARD CONTROL off included. It does not move the filter.

## How it works

The voice is solved from its circuit, part by part, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

The oscillators are triangle cores whose saw is the triangle folded and whose rectangles compare it with the width. The saw's and the rectangles' jumps and the triangle's corners are corrected by band-limited steps and ramps (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"), each placed at its exact time within its sample. Their aliases stay below −80 dB from F 32' to C7 2'. See [band-limited steps](page:theory/band-limited-steps).

The mixer is solved as the resistor network it is. Each contour and the glide are one capacitor charging toward a target through their pots, a one-pole each.

The filter is a transistor ladder (Stinchcombe 2008, the ladder's analysis; Huovilainen 2004, its nonlinear equation, which this circuit's is with matched pairs): each stage's capacitor, in units of $2 V_T$,

$$\dot x_k = \omega\,(\tanh x_{k-1} - \tanh x_k), \quad \omega = \frac{I}{4 V_T C}, \quad f_c = \frac{I}{8 \pi V_T C},$$

for the ladder's current $I$ and $C = 0.068\ \mu\text{F}$, the input pair's $\tanh$ the first. The output pair gives $0.79\ \text{V} \cdot \tanh(y / 2 V_T)$ of the top stage's $y$, and EMPHASIS returns $\beta$ of it to the input pair's other side, the loop's gain $15.4\,\beta$. Every capacitor is integrated by the trapezoidal rule prewarped at the corner (Zavalishin 2012, "The Art of VA Filter Design"), and the four unknowns are solved each sample by Newton's method from the sample before, the Jacobian bidiagonal plus the loop's corner, by back-substitution; the loop's coupling capacitors are taken from the sample before. The loop is solved within the sample, so the cutoff and the onset need no tuning tables. The mix is band-limited to 20 kHz, then the input pair and the filter run at four times the sample rate and are filtered back down. See [oversampling](page:theory/oversampling).

The modulation runs once a sample: oscillator 3 first, its frequency from the phase the sample before left, then the mix, the wheel and the other oscillators.

The circuit's values come from its schematics (1970 to 1972), its service manual and its owner's manual (July 1971).
