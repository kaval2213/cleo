# Melissa

Melissa is a 5-voice polyphonic synthesizer whose voice is a model of an analog circuit of 1980, part by part. Each voice has two oscillators, A with a saw and a pulse, B with a saw, a triangle and a pulse, B able to restart A; a mixer of two transconductance amplifiers takes them and one noise source shared by the voices into a four-pole low-pass filter with its resonance, then an amplifier, under two envelopes. Each voice's poly-mod sends its filter envelope and oscillator B into A's pitch, A's pulse width and the filter; one LFO and a second noise reach every voice alike through the MOD wheel. In unison all five voices play the lowest held key and glide. It plays the notes of its pattern, of 1 to 8 bars, or MIDI notes. The output is mono on both channels and is not clipped.

## The panel

Every knob is a position $p$ from 0 to 1, shown 0.0 to 10.0 where its value has no unit of its own. OSC A's FREQUENCY moves in semitones; every other knob moves continuously. Several knobs drive a transistor that turns the knob's $10\,p$ volts into a current, $I$ solving

$$R\,I + V_T \ln\!\left(1 + \frac{I}{I_s}\right) = 10\,p\ \text{V}, \quad V_T = 25.7\ \text{mV},\ I_s = 10\ \text{fA},$$

for its resistor $R$: nothing flows until the transistor's 0.6 V, so these knobs are silent below about 0.06 and steep just above it.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Melissa has no factory patterns; both can be undone.

**Notes.** The note roll: the pattern's bars of 16 steps against keys C0 to C8, as Astolfo's. A click places a note, a drag right lengthens it, a vertical drag changes its key, a right click deletes; the length button sets 1, 2, 4 or 8 bars. A note's velocity, cutoff and balance are kept with it and change nothing: every note sounds alike.

**Header.** MASTER TUNE, −271.5 to +328.5 cents on both oscillators of every voice, shown in cents, in tune at +0.0 ct, where it starts (below). It belongs to the module, not to the sound: a preset neither stores nor changes it.

The machine's sections follow, left to right.

| Control | Group | Formula |
|---|---|---|
| Bend | Controller | the PITCH wheel $b$, $-1$ to 1 (shown −10.0 to 10.0), back to 0 on release; MIDI pitch bend sets it as $(v - 8192) / 8192$: $7\,b$ semitones on both oscillators |
| Mod | Controller | the MOD wheel $m$, 0 to 1; MIDI CC 1 sets it as $v / 127$: the depth of [wheel-mod](#poly-mod-the-lfo-wheel-mod-and-the-wheels) |
| GLIDE | Controller | the glide's slew in UNISON (below): five octaves in 4.4 ms at 0, 0.61 s at 6.0, 36.5 s at 10 |
| UNISON | Controller | all five voices on the lowest held key (below) |
| RELEASE | Controller | off: both envelopes' releases at their shortest, 0.443 ms, unless the footswitch is held |
| FILT ENV, OSC B | Poly-Mod | poly-mod's two sources, the filter envelope and B's switched-on waves: at the envelope's peak 0.66, 2.25, 5.49 and 13.5 V at FILT ENV 1, 2, 4 and 10 |
| FREQ A, PW A, FILTER | Poly-Mod | poly-mod into A's pitch at 0.332 octaves a volt, A's pulse width at −0.348 a volt, the cutoff at 1.82 octaves a volt |
| FREQUENCY | LFO | 0.049, 0.25, 1.27, 6.46 and 32.8 Hz at 0, 2.5, 5, 7.5 and 10 |
| SAW, TRIANGLE, SQUARE | LFO | the LFO's shapes, any together, summed; the saw and the square bend upward only |
| SOURCE MIX | Wheel-Mod | from the LFO alone at 0 to the noise alone at 10 |
| FREQ A, FREQ B, PW A, PW B, FILTER | Wheel-Mod | wheel-mod's destinations: 0.549 octaves a volt on a pitch, 0.697 a volt on a pulse width, 7.52 octaves a volt on the cutoff |
| FREQUENCY | Oscillator A | −24 to +24 semitones; A4 is 440 Hz at +0 st |
| SAW, PULSE | Oscillator A | each wave into the mixer on or off |
| SYNC | Oscillator A | B's reset restarts A |
| PULSE WIDTH | Oscillator A, B | the pulse high for the last $w = \min(1.046\,p, 1)$ of the period: 52.3 % at 5.0, none at 0, all from 9.56 |
| FREQUENCY | Oscillator B | $\operatorname{round}(48\,p)$ semitones, A4 at 440 Hz at 5.0; with LO FREQ $\operatorname{round}(108\,p)$ |
| FINE | Oscillator B | 0 to +100 cents, continuous |
| SAW, TRI, PULSE | Oscillator B | each wave into the mixer and into poly-mod's OSC B on or off |
| LO FREQ | Oscillator B | B 7.5 octaves down with FREQUENCY over nine octaves: 0.090 to 46 Hz with KEYBOARD off |
| KEYBOARD | Oscillator B | off: B ignores the key |
| OSC A, OSC B, NOISE | Mixer | each source's current into the filter (below) |
| CUTOFF, KEYBOARD | Filter | $440\ \text{Hz} \cdot 2^{10 p + K + E - 5.75}$: 8.2 Hz at 0, 261.6 Hz at 5.0, 8.37 kHz at 10 (below) |
| RESONANCE | Filter | the resonance current $10\,p\ \text{V} / 200\ \text{k}\Omega$; the filter rings by itself from 7.0 |
| ENV AMOUNT | Filter | 1.23, 5.56, 12.9 and 27.7 octaves at the envelope's peak at 1, 2.5, 5 and 10 |
| ATTACK, DECAY, RELEASE | Filter envelope, Amplifier | the time constant $\tau = 0.4432\ \text{ms} \cdot 10^{5.048 p}$, shown as $\tau$ |
| SUSTAIN | Filter envelope, Amplifier | $p$ of the peak |

A preset stores every control but MASTER TUNE, the two wheels included. The footswitch, MIDI CC 64, is not a control: it comes from MIDI only (below).

The track's fader is the volume.

## The oscillators, the mixer, the envelopes, the amplifier and the glide

**Pitch.** Both oscillators run at 1 V per octave:

$$f = 16.352\ \text{Hz} \cdot 2^{V}, \quad V = \min\!\left(\max\!\left(k + \tfrac{s}{12}, 0\right), 10.67\right) + \tfrac{\varphi}{12} - 7.5\,L + m$$

with $k = (n - 36) / 12$ for MIDI key $n$ (0 with B's KEYBOARD off), $s$ FREQUENCY's semitones from the knob's bottom (A's shown value plus 24; B's $\operatorname{round}(48\,p)$, or $\operatorname{round}(108\,p)$ with LO FREQ), $\varphi$ B's FINE from 0 to 1 semitone, $L$ 1 with B's LO FREQ on and $m$ the sum of MASTER TUNE, the PITCH wheel and wheel-mod in octaves. So A4, MIDI 69, is 440 Hz with FREQUENCY at its middle. The keyboard's five octaves are MIDI 36 to 96, C2 to C7; other keys play too, held by the converter's range at 16.35 Hz below and 26.6 kHz above. The converters are exact: no tracking error and no drift. With LO FREQ on and KEYBOARD off, B is a slow oscillator from 0.090 Hz at FREQUENCY 0 to 46 Hz at 10; with KEYBOARD on its rate rises with the key. The oscillators run free: a key changes their pitch, never their phase.

**The waves.** The saw rises from 0 to 10 V and falls back at the end of each period. The pulse is high for the last $w$ of the period, $w = \min(1.046\,p, 1)$ at PULSE WIDTH $p$: at the ends it is a constant, silent. B's triangle is shifted to swing from −4.54 to +5.46 V.

**Sync.** With SYNC on, each fall of B's saw restarts A at the start of its period: its saw at 0, its pulse low. A then repeats at B's pitch with its own wave's shape inside each period; sweeping A's FREQUENCY sweeps the harmonics. A wide pulse with B well above A stays low, since B restarts A before its high part comes.

**The mixer.** Each oscillator feeds its own transconductance amplifier, the saws at its + input, the pulses and B's triangle at its − input, so the pulses and the triangle are inverted against the saws. The amplifier's $\tanh$ bends the full saw by 6 % at its top and adds a little even harmonic content. OSC A and OSC B set their amplifier's current through the transistor of [the panel](#the-panel): silent below about 0.06; at 0.5, 1 and 5 the output current is 0.147, 2.28 and 21.9 µA against 46.6 µA at full. Each wave alone at full: A's saw and B's saw 21.79 µA peak to peak (5.43 µA rms), A's pulse at 50 % 21.55 µA (9.17 µA rms), B's triangle 20.10 µA (5.70 µA rms), B's pulse 21.51 µA (9.15 µA rms).

**The noise** is one white source for the instrument: every voice hears the same noise. NOISE at full gives ±10.3 µA into each voice's filter, 5.5 dB above the full saw's rms.

**The envelopes.** Two a voice, the amplifier's and the filter's, each one capacitor charged and discharged toward a target. A rate knob $p$ gives the time constant

$$\tau = 0.4432\ \text{ms} \cdot 10^{5.048\,p}$$

0.443 ms at 0, 148 ms at 5.0, 473 ms at 6.0, 49.5 s at 10. The attack charges toward 1.3 times the peak and ends at the peak, reaching it in $1.466\,\tau$: 0.650 ms at 0, 217 ms at 5.0, 72.5 s at 10. The decay falls toward SUSTAIN, $p$ of the peak, and the release toward 0, each exponentially with its $\tau$. A new note restarts the attack from where the envelope stands; a voice taken from another key fades out over 1 ms and attacks from 0.

**RELEASE and the footswitch.** With RELEASE on, both releases follow their knobs. With RELEASE off, both releases are at their shortest, 0.443 ms: a quick end with no click. While RELEASE is off, holding the footswitch (MIDI CC 64 at 64 or more) gives the knobs back; the footswitch holds no note.

**The amplifier** is a transconductance amplifier whose current the amplifier envelope sets through the same kind of transistor: its gain is the current at the envelope's voltage over the current at the peak, linear above about 1 V and nearly nothing below 0.6 V. So a low sustain is silent: −7.3 dB at SUSTAIN 5.0, −20.6 dB at 2.0, −55.8 dB at 1.0, −138 dB at 0.5; and a release fades out before its envelope reaches 0. Once a voice is released and its envelope below 1 mV, its output is exactly 0.

**Voices.** Voice 1 takes the first key, then voices 2 to 5. A key struck again takes the voice it had. A new key takes, among the voices whose keys are released, the one whose key went on earliest; with all five held, it takes the voice of the key held longest.

**UNISON.** All five voices play the lowest held key together, their outputs summed: louder than one voice. Their envelopes restart only when a key goes down with none held, so a legato line neither restarts them nor stops the glide. Switching UNISON on or off releases every voice; keys held through the change sound again with the next key.

**The glide** acts in UNISON only. The key's voltage slews toward the lowest held key at a constant rate and settles in its last fifty millivolts as a capacitor would:

$$\dot v = \frac{0.82\,I}{0.1\ \mu\text{F}} \tanh\frac{v_u - v}{2 V_T}, \quad I = \min\!\left(\frac{0.48\ \text{mA}}{1 + e^{0.0263 \cdot 10 p / V_T}}, 0.143\ \text{mA}\right)$$

octaves a second for GLIDE $p$: 1173 octaves a second at 0, 8.48 at 6.0, 0.142 at 10. It is linear in pitch. It also carries the filter's KEYBOARD in UNISON, so the cutoff glides with the oscillators.

## The filter

**The cutoff.** The filter's four poles sit at

$$f_c = 440\ \text{Hz} \cdot 2^{\,10 p + K + E - 5.75}$$

for CUTOFF $p$, with $K = \min(\max((n - 36) / 12, 0), 10.67)$ for MIDI key $n$ with KEYBOARD on (0 off), the voice's key or, in UNISON, the glided key; $E$ ENV AMOUNT's octaves, plus poly-mod's and wheel-mod's. So CUTOFF gives 8.2 Hz at 0, 261.6 Hz at 5.0 and 8.37 kHz at 10, and KEYBOARD moves the cutoff an octave an octave. The control circuit holds the cutoff between 2.9 Hz and 67.5 kHz, and the filter stops it at 0.3 times the circuit's rate, 52.9 kHz at 44.1 kHz. The cutoff's control voltage is smoothed at 856 Hz, and CUTOFF, KEYBOARD in UNISON and wheel-mod also at 159 Hz.

**ENV AMOUNT** is a third transconductance amplifier, set by the knob through the transistor of [the panel](#the-panel), passing the filter envelope to the cutoff: at the envelope's 5 V peak 0.03, 1.23, 5.56, 12.9 and 27.7 octaves at 0.5, 1, 2.5, 5 and 10. So the knob's useful range is its lower third, its bottom 6 % does nothing, and at full the envelope sweeps the filter from any cutoff to the top. The filter envelope has its own ATTACK, DECAY, SUSTAIN and RELEASE, as the amplifier's, with RELEASE and the footswitch alike.

**Resonance.** The filter's output returns to its input through a transconductance amplifier whose current RESONANCE sets. The loop thins the pass band, with nothing to make it up:

| RESONANCE | 3.0 | 5.0 | 6.0 | 6.9 |
|---|---|---|---|---|
| pass band | −9.3 dB | −12.1 dB | −13.1 dB | −13.9 dB |

From 7.0 the filter oscillates by itself: a sine at the cutoff within 0.03 % from 1 to 20 kHz (0.5 % high at 100 Hz, 1.7 % at 30 Hz), its level set by the amplifier's current, 3.8 V peak to peak at 8.0 and 6.9 V at 10, as loud as the open saw. With KEYBOARD on it follows the keys an octave an octave: at CUTOFF 2.0 it rings at 440 Hz on A5 and 880 Hz on A6. A trace of the chip's own noise starts the oscillation from silence; below 7.0 silence in gives silence out.

**The filter's input** takes the mixer's currents and the noise as they are: A's full saw gives 1.98 V peak to peak at the filter's output and 6.59 V after its output amplifier. A capacitor after the filter cuts below 1.06 Hz, inside the resonance loop.

## Poly-mod, the LFO, wheel-mod and the wheels

**The LFO** is one oscillator for the instrument, free running: no key restarts it. Its rate follows its own converter's law, about 0.94 octaves for each step of 1.0: 0.049 Hz at FREQUENCY 0, 1.27 Hz at 5.0, 32.8 Hz at 10. Its shapes meet at one node, any together: the triangle, $\pm 10.3$ mV there, centred; the saw, 0 to 22.3 mV, rising; the square, 0 to 23.2 mV. The saw and the square are one-sided, so they bend the pitch or the cutoff up from where it stands, never down.

**The wheel noise** is a second noise source, not the voices', through a 159 Hz low pass: a dark rumble.

**SOURCE MIX** crossfades the LFO and the wheel noise with one control: the LFO's amplifier from 1.401 mA at 0 to none at 10, the noise's from none to 1.140 mA, through 1.027 and 0.230 mA at 2.5, 0.654 and 0.532 mA at 5.0, 0.282 and 0.836 mA at 7.5.

**Wheel-mod.** Both amplifiers drive one bus, and the MOD wheel takes its share:

$$W = 9.09\ \text{k}\Omega \cdot (I_\text{LFO} + I_\text{noise}) \cdot 0.098\,m$$

volts, $m$ the wheel from 0 to 1, 0.098 the part of its potentiometer the wheel turns. The five switches send $W$ to A's pitch and B's pitch at 0.549 octaves a volt, to A's and B's pulse widths at 0.697 a volt and to the cutoff at 7.52 octaves a volt. At full wheel:

| | pitch | cutoff | pulse width |
|---|---|---|---|
| triangle | $\pm 1.33$ semitones | $\pm 1.51$ octaves | $\pm 0.14$ |
| saw, square | 0 to +2.8 semitones | 0 to +3.2 octaves | 0 to +0.30 |
| noise | 44 cents rms | 0.50 octaves rms | |

Wheel-mod is one signal for the five voices: every voice moves alike. The pitch paths are smoothed at 159 Hz.

**The PITCH wheel** bends both oscillators by $7\,b$ semitones, a fifth either way at its ends, linear, through a 15.9 Hz low pass that also smooths MIDI's steps. It does not move the filter.

**Poly-mod** is each voice's own. Its two sources meet on one resistor:

$$\text{PMOD} = 30\ \text{k}\Omega \cdot (I_\text{env} + I_\text{osc})$$

held within ±13.5 V. FILT ENV passes the voice's filter envelope through an amplifier that saturates above 2.53 V, so the envelope's upper half arrives flattened; OSC B passes B's waves that B's own switches turn on, the saw and the pulse upright. At full OSC B, PMOD swings −0.28 to +3.53 V with B's saw, −1.56 to +1.87 V with its triangle, −0.29 to +3.47 V with its pulse. Both knobs are silent below about 0.06. FILT ENV at the envelope's peak:

| FILT ENV | 0.5 | 1 | 2 | 4 | 10 |
|---|---|---|---|---|---|
| PMOD | 0.011 V | 0.657 V | 2.246 V | 5.488 V | 13.5 V |
| into FREQ A | +0.04 st | +2.62 st | +8.95 st | +21.88 st | +53.82 st |
| into FILTER | +0.02 oct | +1.20 oct | +4.09 oct | +10.00 oct | +24.59 oct |
| into PW A | −0.004 | −0.228 | −0.780 | −1.907 | −4.691 |

FREQ A is exponential frequency modulation: a deep amount raises A's mean pitch, as the circuit's does; with B at audio rates it gives bells and metallic tones, and with SYNC the swept sync. PW A narrows A's pulse as PMOD rises. FILTER moves the cutoff. B with LO FREQ on is each voice's own LFO, its rate rising with the key when KEYBOARD is on.

## Unison and the spread

**The voices' spread.** The machine tuned each of its ten oscillators, at power-on, by setting each bit of its pitch converter that did not take it above its reference: each ends at most a 128th of a semitone, 0.781 cent, flat. Melissa keeps that: each oscillator has a fixed offset, A and B, voice 1 −0.273 and −0.664 cents, voice 2 −0.586 and −0.508, voice 3 −0.039 and −0.430, voice 4 −0.742 and −0.195, voice 5 −0.352 and −0.117, and a fixed starting phase. They are the same in every Melissa and every render, in every mode, so unison and chords beat slowly: the widest pair, 0.703 cent apart, beats every 18.8 s at C3 (131 Hz) and every 4.7 s at C5. In UNISON the ten oscillators sum, over 6 s at C3 with A's and B's saws, to an rms that wanders between 1.16 and 1.32 V; all in tune and in phase they would be one voice five times as loud, 5.42 V.

**MASTER TUNE** moves both oscillators of every voice with the PITCH wheel, not the filter:

$$m = 100\ \text{k}\Omega \cdot \left(\frac{5\,p\ \text{V}}{1\ \text{M}\Omega + 100\ \text{k}\Omega \cdot p\,(1 - p)} - \frac{5\ \text{V}}{2.21\ \text{M}\Omega}\right)$$

octaves for its position $p$: −271.5, −124.3, +21.2, +170.2 and +328.5 cents at 0, 2.5, 5.0, 7.5 and 10, 0 at 4.64, where the module starts.

## How it works

The voice is solved from its circuit, part by part, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

The oscillators are triangle cores whose saw is the triangle folded and whose pulse compares it with the width. The saw's and the pulse's jumps, the triangle's corners and sync's restarts are corrected by band-limited steps and ramps (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"), each placed at its exact time within its sample, also under poly-mod's frequency modulation. Their aliases stay below −80 dB from 16.35 Hz to 8.37 kHz, C0 to C9. See [band-limited steps](page:theory/band-limited-steps).

The transistors that turn a knob's voltage into a current are solved from the diode law against their emitter resistors. Each envelope is one capacitor, each segment a one-pole toward its target with $\tau = R_X C_X \cdot 10^{-V / 60\ \text{mV}}$ for its rate voltage $V$.

The filter is four current-gain stages, each $C\,\dot v_k = -g\,\operatorname{floor}(x_k)$ with $x_k$ its node's current in volts, $g$ set by the cutoff and the floor a smooth knee where the stage's input diode stops conducting, so a stage slews faster one way than the other; each stage's buffer saturates at ±6 V. The resonance amplifier's current, $-I_{CR} \tanh(G\,v / I_{CR})$, enters the first node. Every capacitor is integrated by the trapezoidal rule prewarped at the corner (Zavalishin 2012, "The Art of VA Filter Design"), and the four unknowns are solved each sample by Newton's method from the sample before, the Jacobian bidiagonal plus the loop's corner, by back-substitution; the capacitor in the loop is taken from the sample before. Each voice's mix is band-limited to 20 kHz, then the mixer's $\tanh$, the filter and the amplifier run at four times the sample rate and are filtered back down. See [oversampling](page:theory/oversampling).

The circuit's values come from its technical manual and owner's manual and from its chips' data sheets (1979 and 1980).
