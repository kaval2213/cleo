# Clorinda

Clorinda is an 8-voice polyphonic synthesizer whose voice is a model of an analog circuit of 1981, part by part. Each voice has two oscillators with a saw and a pulse, the second restarted by the first and raised by the filter envelope; a mixer of resistors feeds them and one pink noise shared by the voices into two filters, a four-pole and a two-pole low pass, one of them heard, then an amplifier, under two envelopes. One LFO with its sample and hold, a second LFO on the Modulation Panel and two levers reach every voice alike; each voice glides from its own last key. The voices are given in rotation, and in unison all eight play the lowest held key. It plays the notes of its pattern, of 1 to 8 bars, or MIDI notes. The output is stereo, each voice placed by its own pan trim, and is not clipped.

## The panel

Every knob is a position $p$ from 0 to 1, shown 0.0 to 10.0 where its value has no unit of its own. OSC 1 FREQUENCY moves in octaves and OSC 2 FREQUENCY in half steps; every other knob moves continuously, and the switches have the positions they name. Several knobs drive a transistor that turns the knob's $5\,p$ volts into a current, $I$ solving

$$R\,I + V_T \ln\!\left(1 + \frac{I}{I_s}\right) = 5\,p\ \text{V}, \quad V_T = 25.7\ \text{mV},\ I_s = 10\ \text{fA},$$

for its resistor $R$: nothing flows until the transistor's 0.6 V, so these knobs barely act below about 1.0 and are nearly linear above it.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Clorinda has no factory patterns; both can be undone.

**Notes.** The note roll: the pattern's bars of 16 steps against keys C0 to C8, as Astolfo's. A click places a note, a drag right lengthens it, a vertical drag changes its key, a right click deletes; the length button sets 1, 2, 4 or 8 bars. A note's velocity, cutoff and balance are kept with it and change nothing: every note sounds alike.

**Header.** MASTER TUNE, about ±2.4 half steps on both oscillators of every voice and, with TRACK, on the cutoff, shown in cents; in tune at 5.0, where it starts, and nearly still around it ([below](#the-voice-rotation-unison-and-the-spread)). PAN 1 to PAN 8, each voice's place from L 100 % to R 100 %: voices 1 to 4 start fully left, 5 to 8 fully right. They belong to the module, not to the sound: a preset neither stores nor changes them.

The machine's sections follow, left to right.

| Control | Group | Formula |
|---|---|---|
| PITCH BEND | Controller | the lever $b$, $-1$ to 1 (shown −10.0 to 10.0): $b$ octaves on both oscillators, $b / 6$ with NARROW; MIDI pitch bend sets it as $(v - 8192) / 8192$ |
| MODULATION | Controller | the lever $l$, 0 to 1: the Modulation Panel's LFO $w$ on the oscillators switched on, $0.196 \cdot 11 \cdot 0.493\,l\,w$ octaves, ±1.43 at 10; MIDI CC 1 sets it as $v / 127$ |
| RATE | Controller | the Modulation Panel's LFO, $20\ \text{Hz} \cdot (0.006 + 0.994\,p)$: 0.119 Hz at 0, 10.06 Hz at 5.0, 20 Hz at 10 |
| WAVE | Controller | the Modulation Panel's LFO: triangle, saw (rising, at twice RATE), square, ±1.35 V |
| DEPTH | Controller | $0.196 \cdot 11 \cdot 0.104\,d\,w$ octaves, ±0.30 at 10, added to the lever's |
| OSC 1, OSC 2 | Controller | the oscillators the Modulation Panel's LFO and the bend move |
| NARROW | Controller | the bend a whole step either way instead of an octave |
| OSC 2 ONLY | Controller | the bend leaves OSC 1 alone |
| VOLUME | Control | the voices' sum times $(14.07\,p - 0.6) / 13.47$, clamped to 0–1: 0.478 at 5.0, silent below 0.43 |
| PORTAMENTO | Control | an octave in $1\ \text{s} \cdot 2^{-10\,(1 - p)}$, shown as that time: 0.98 ms at 0, 31.3 ms at 5.0, 1 s at 10 |
| MODE | Control | Linear or Quantized ([below](#the-lfo-the-modulation-panel-and-portamento)) |
| OFFSET | Control | voice $k$ (1 to 8) glides $1 + 0.1\,(k - 4.5) / 3.5$ times as fast |
| UNISON | Control | all eight voices on the lowest held key ([below](#the-voice-rotation-unison-and-the-spread)) |
| RATE | Modulation | the LFO, $0.1\ \text{Hz} \cdot 2^{7.78\,p}$: 0.1 Hz at 0, 1.48 Hz at 5.0, 21.9 Hz at 10 |
| WAVE | Modulation | Sine (the triangle, ±2.872 V), Square (4.12 V while the triangle falls, else 0), S/H (the noise taken once a period) |
| FREQUENCY DEPTH | Modulation | $L = R \cdot I(5\,p) \cdot \tanh(0.0319\,v / 2 V_T)$ volts for the LFO's $v$, $R$ 22 kΩ in parallel with the destinations: $-0.124\,L$ octaves on the oscillators, $L$ on the cutoff ([below](#the-lfo-the-modulation-panel-and-portamento)) |
| OSC 1, OSC 2, FILTER | Modulation | FREQUENCY DEPTH's destinations |
| PULSE WIDTH DEPTH | Modulation | the LFO on the pulse widths switched on: at 10 from 22.4 to 77.6 % about the square |
| PW OSC 1, PW OSC 2 | Modulation | the pulse widths it moves |
| OSC 1 FREQUENCY | Oscillators | 0 oct to +4 oct: $o = 0$ to 4 octaves |
| OSC 1 WAVE | Oscillators | saw 0–10 V, pulse 0–7.82 V |
| PULSE WIDTH | Oscillators | both pulses high for $w = 0.5 + 0.369\,p$ of the period: 50 % at 0, 68.4 % at 5.0, 86.9 % at 10 |
| SYNC | Oscillators | OSC 2 restarted at OSC 1's reset |
| F-ENV | Oscillators | OSC 2 raised by the filter envelope through a diode: an octave at MODULATION 10 and the 5 V sustain |
| OSC 2 FREQUENCY | Oscillators | $s = -24$ to $+36$ half steps, shown in semitones: in unison with OSC 1 at +2 oct at 0 st |
| DETUNE | Oscillators | OSC 2 by ±30 cents at the ends, linear, exactly 0 from 4.75 to 5.25, shown in cents; its light is out there |
| OSC 2 WAVE | Oscillators | as OSC 1's |
| FREQUENCY | Filter | the corner $16.352\ \text{Hz} \cdot 2^{\,5 p + K + E + L}$: five octaves, 16.4 to 523 Hz without TRACK ([below](#the-two-filters)) |
| RESONANCE | Filter | the four-pole's resonance current $(0.5 + 5\,p)\ \text{V} / 100\ \text{k}\Omega$, the two-pole's damping current $5\,(1 - p)\ \text{V} / 33\ \text{k}\Omega - 15.2\ \mu\text{A}$, none from 9.0 |
| MODULATION | Filter | $E = 100\ \text{k}\Omega \cdot I(5\,p) \cdot \tanh(k\,v_e / 2 V_T)$ octaves for the filter envelope's $v_e$ volts, $k = 1/48$, $R = 47\ \text{k}\Omega$: 1.45, 3.97, 6.51, 9.06 octaves at 2.5, 5.0, 7.5, 10 at the envelope's peak; also F-ENV's source |
| OSC 1 | Filter | OSC 1 into both filters |
| OSC 2 HALF, OSC 2 FULL | Filter | OSC 2 into both filters, HALF 7.10 dB under FULL; both on sound FULL |
| NOISE | Filter | the pink noise, 1.4 V rms, into both filters |
| 4-POLE | Filter | on: the four-pole, −24 dB an octave; off: the two-pole, −12 dB |
| TRACK | Filter | $K$: the glided key's octaves above C2 and MASTER TUNE's on the cutoff |
| ATTACK, DECAY, RELEASE | Filter envelope, Loudness envelope | $\tau = 1.128\ \text{ms} \cdot 10^{4.058\,p}$, shown as $\tau$: 1.13 ms at 0, 11.7 ms at 2.5, 121 ms at 5.0, 1.25 s at 7.5, 12.9 s at 10; the attack peaks at $1.466\,\tau$ |
| SUSTAIN | Filter envelope, Loudness envelope | $p$ of the 5 V peak |

A preset stores every control but MASTER TUNE and the pan trims, the levers, the Modulation Panel and the portamento modes included. The HOLD pedal (MIDI CC 64) is not a control: it comes from MIDI only ([below](#the-voice-rotation-unison-and-the-spread)). Channel aftertouch and CC 65 set nothing.

The track's fader comes after VOLUME.

## The oscillators, the mixer, the envelopes and the amplifier

**Pitch.** Each key gives both oscillators a voltage from 0 to 5.33 V, and both run at 1 V an octave:

$$f = 16.352\ \text{Hz} \cdot 2^{\,V}, \quad k = \min\!\left(\max\!\left(\tfrac{n - 36}{12}, 0\right), \tfrac{64}{12}\right), \quad V_1 = k + o + m, \quad V_2 = k + 2 + \tfrac{s}{12} + \delta + e + m$$

for MIDI key $n$ (glided), OSC 1 FREQUENCY's $o$ octaves, OSC 2 FREQUENCY's $s$ half steps, DETUNE's $\delta$, F-ENV's $e$ and $m$ the sum of MASTER TUNE, the oscillator's residual ([below](#the-voice-rotation-unison-and-the-spread)), the bend and the modulations in octaves. So A4, MIDI 69, is 440 Hz with OSC 1 at +2 oct and OSC 2 at 0 st. Keys from C2 to E6, MIDI 36 to 100, each have their own voltage; lower keys play as C2 and higher ones as E6. The oscillators run free: a key changes their pitch, never their phase; each voice's oscillators start at fixed phases, the same in every Clorinda.

**The waves.** Each oscillator picks a saw, rising from 0 to 10 V, or a pulse from 0 to 7.82 V, high for the last $w$ of the period at PULSE WIDTH's $w = 0.5 + 0.369\,p$: a square at 0, "progressively thinner" to 86.9 % at 10. An oscillator switched off in the Filter group (OSC 1, or both OSC 2 HALF and FULL) is left out of the mix but keeps running, so OSC 1 off still restarts OSC 2.

**Sync.** With SYNC on, each reset of OSC 1 restarts OSC 2: OSC 2 locks onto a harmonic of OSC 1, and sweeping OSC 2's pitch sweeps the harmonics.

**DETUNE** moves OSC 2 by up to 30 cents either way, linearly, around a dead zone from 4.75 to 5.25 where it is exactly in tune and its light goes out.

**F-ENV** raises OSC 2 by the filter envelope as MODULATION scales it, through a diode: an octave exactly at MODULATION 10 with the envelope at the 5 V sustain. The diode makes a threshold: at the envelope's peak MODULATION 2.0, 3.0, 5.0 and 7.5 give 0.057, 0.168, 0.402 and 0.700 octave; at MODULATION 10 the envelope at 0.25, 0.5, 1 and 2.5 V gives 0.056, 0.160, 0.360 and 0.781 octave. So the end of a decay or release stops moving OSC 2 before the envelope reaches 0.

**The mixer.** Each filter has its own input of resistors, so the mix is linear: OSC 1 and OSC 2 at FULL reach each filter at nearly the same level, the two-pole 6.6 dB less of the oscillators than the four-pole but the same noise. OSC 2 HALF sounds 7.10 dB under FULL. The inputs are AC coupled at 0.13 Hz, charged to the sources' mean when a voice starts.

**The noise** is one source for the instrument: all eight voices hear the same noise. It is pink, falling 3 dB an octave from 20 Hz to 20 kHz, 1.4 V rms, 9.8 dB under OSC 1's saw at the four-pole.

**The envelopes.** Two a voice, the filter's and the loudness one, each one capacitor. The attack charges toward a target above the 5 V peak and reaches it in $1.466\,\tau$: 1.65 ms at ATTACK 0, 177 ms at 5.0, 18.9 s at 10. The decay falls toward SUSTAIN's $p$ of the peak and the release toward 0, each exponentially with its knob's $\tau$ (the table), 1/e of its fall in $\tau$. A new note attacks from where the envelope stands; a gate's fall goes to the release from any stage.

**The amplifier.** Its gain is the loudness envelope's current through a transistor ($R = 24\ \text{k}\Omega$ on the envelope's volts), nearly linear above about 1 V: −7.2 dB at SUSTAIN 5.0, −19.8 dB at 2.0, −44.8 dB at 1.0, −121 dB at 0.5. So a sustain below about 1.0 is silent, and a release fades out before its envelope reaches 0. Its input bends loud signals a little, and a pole at 10.6 kHz follows it. Once a voice is released and its loudness envelope is below 1 mV, its output is exactly 0.

**VOLUME** scales the voices' sum: 1 at 10, 0.478 at 5.0, silent below 0.43. Full scale is 10 V after VOLUME. With the default sound, both saws through the open four-pole, one voice on C2 is 1.40 V rms.

## The two filters

Each voice has both filters, each with its own input; 4-POLE picks the one heard, and only that one runs: the other starts from rest when it is picked.

**The cutoff.** Both filters sit at

$$f_c = 16.352\ \text{Hz} \cdot 2^{\,5 p + K + E + L}$$

for FREQUENCY $p$, TRACK's $K$, MODULATION's $E$ and the LFO's $L$, all in octaves (the table). FREQUENCY spans five octaves, 16.4 to 523 Hz without TRACK. TRACK adds the glided key an octave an octave above C2, and MASTER TUNE: at C5 FREQUENCY spans 131 Hz to 4.19 kHz, at C7 up to 16.7 kHz. With TRACK, FREQUENCY 0 and RESONANCE 10 both filters ring at the key's pitch two octaves down: 130.8 Hz at C5. MODULATION sweeps up to 9.06 octaves at 10 for the envelope's 5 V peak, 0.07 octave at 1.0. The corner stops at 0.3 times the filters' rate of four times the sample rate, 52.9 kHz at 44.1 kHz.

**The four-pole** (4-POLE on) falls 24 dB an octave. RESONANCE raises a peak at the corner and thins the pass band: −3.2 dB at RESONANCE 0, −10.9 dB at 5.0, −13.5 dB at 9.0, so the four-pole gets quieter as RESONANCE rises. It oscillates by itself only from about 9.86, weakly (0.55 V peak to peak at 10, a sine at the corner), and at low corners it builds up too slowly to be heard.

**The two-pole** (4-POLE off) falls 12 dB an octave and gets louder with RESONANCE: its pass band rises 1.4 dB and its peak grows. At 10 it rings, a whistle on the noise, but never oscillates: its Q is about 86 at 1 kHz and about 10 at 10 kHz, where a capacitor damps it. Two diodes limit its peak, so a loud ring stays under about 11 V peak to peak. Its resonance current is 0 from RESONANCE 9.0 up, so the last tenth of the knob changes only the four-pole.

A 1 kHz corner, levels against the input at 0.1, 0.5, 1, 2 and 4 times it:

| | 0.1 × | 0.5 × | 1 × | 2 × | 4 × |
|---|---|---|---|---|---|
| 4-pole, RES 0 | −3.2 dB | −3.6 dB | −11.0 dB | −28.0 dB | −49.3 dB |
| 4-pole, RES 5.0 | −10.9 dB | −8.2 dB | −3.4 dB | −27.8 dB | −49.3 dB |
| 4-pole, RES 9.0 | −13.5 dB | −11.3 dB | +13.1 dB | −27.7 dB | −49.4 dB |
| 2-pole, RES 0 | −1.3 dB | −1.9 dB | −4.7 dB | −13.0 dB | −24.3 dB |
| 2-pole, RES 5.0 | −0.8 dB | 0.0 dB | −0.6 dB | −11.1 dB | −23.8 dB |
| 2-pole, RES 9.0 | +0.2 dB | +2.6 dB | +38.6 dB | −9.6 dB | −23.6 dB |

## The LFO, the Modulation Panel and portamento

**The LFO.** One for the instrument, free running from a fixed phase: a triangle of ±2.872 V at $0.1\ \text{Hz} \cdot 2^{7.78\,p}$, 0.1 Hz at RATE 0, 1.48 Hz at 5.0, 21.9 Hz at 10; no key restarts it. WAVE picks what it sends: Sine, the triangle, rounded by the amplifiers it passes into a near sine (harmonic 3 at −26.8 dB); Square, 4.12 V while the triangle falls and 0 while it rises, so it moves one way only; S/H, the pink noise taken at the square's rise and held for a period, σ about 1 V, holding 0 V until the first rise. The steps are not smoothed.

**FREQUENCY DEPTH** sends the LFO through a transconductance amplifier into the oscillators and the filter switched on. Its output resistor is loaded by each destination, so the more are on, the less each gets. The triangle's peak in octaves:

| FREQUENCY DEPTH | 2.5 | 5.0 | 10 |
|---|---|---|---|
| OSC 1 alone | 0.079 | 0.218 | 0.501 |
| both oscillators | 0.077 | 0.213 | 0.488 |
| the filter alone | 0.533 | 1.481 | 3.402 |
| all three, on the oscillators | 0.063 | 0.176 | 0.404 |

With all three on, the filter gets 3.256 octaves at 10. The oscillators take it inverted: the LFO's positive half lowers the pitch and raises the cutoff, and the square drops the pitch by a step, at most half an octave, while it raises the cutoff. DEPTH begins to act at about 1.0: ±0.03 octave of vibrato at 1.6 on both oscillators.

**PULSE WIDTH DEPTH** sends the LFO into the pulse widths switched on, clamped to 0–100 %: at 10 one width swings 22.4–77.6 % at PULSE WIDTH 0 and 40.9–96.0 % at 5.0; both on, 24.9–75.1 % and 43.3–93.5 %.

**The Modulation Panel** has its own LFO at $20\ \text{Hz} \cdot (0.006 + 0.994\,p)$, 0.119 Hz at RATE 0 to 20 Hz at 10, free running: a triangle, a rising saw at twice RATE, or a square, each ±1.35 V. DEPTH sends it at up to ±0.30 octave and the MODULATION lever (or MIDI CC 1) at up to ±1.43 octaves, the two added, ±1.73 at both full, to the oscillators its OSC 1 and OSC 2 switches pick.

**The bend.** PITCH BEND (or MIDI pitch bend) moves both oscillators by $b$ octaves, an octave either way at its ends, or a whole step with NARROW; with OSC 2 ONLY it leaves OSC 1 alone, which with SYNC sweeps OSC 2's harmonics. It has no dead zone at the centre.

**Portamento.** Each voice slides from its own last key to its new one at a constant rate, linear in pitch: an octave in $1\ \text{s} \cdot 2^{-10\,(1 - p)}$, 0.98 ms at 0, nearly at once, 31.3 ms at 5.0, 1 s at 10, so five octaves take 5 s. There is no off switch: PORTAMENTO 0 is too fast to hear. A voice's first note does not slide, and a voice freed mid-slide starts its next slide from where it stopped. Quantized MODE rounds the glided key to half steps, so the voices climb in half steps at the same rate. OFFSET on gives each voice its own rate, voice 1 10 % slower and voice 8 10 % faster: an octave at 10 takes 1.11 s on voice 1 and 0.91 s on voice 8, easiest heard in UNISON. TRACK's key glides with the oscillators.

## The voice rotation, unison and the spread

**The rotation.** A key takes the next voice after the last one given, in the order 1 to 8, among the voices whose key is up, in their release or silent. A key struck again is a new key: it takes the next voice while its former one rings on in its release. With eight keys held a ninth steals the oldest held note's voice, which fades out in 1 ms and restarts its envelopes. With the factory pan, notes played in turn sound four on the left, then four on the right, and one key struck repeatedly moves across.

**UNISON.** All eight voices play the lowest held key. The envelopes start when a key goes down with none held and release when all are up: a lower key moves the pitch without restarting them, and releasing the lowest key falls back to the lowest still held. After the last key the voices keep its pitch through their release. With portamento each voice glides at its own OFFSET rate. The level is not compensated: on C2 with the default sound the eight voices are 12.3 dB above one. Switching UNISON while keys are held releases them.

**The HOLD pedal** (MIDI CC 64 at 64 or more): the notes played keep their gates up while the pedal is down. The rotation skips the voices it holds, and gives them up, oldest first and without a fade, before stealing a voice whose key is held. Releasing the pedal releases the voices whose keys are up. A pattern change, Play and Stop end every note.

**The voices' spread.** The machine tunes each of its sixteen oscillators to the nearest step of a converter, 0.208 cent a step, so each is off by up to 0.104 cent, the same for every key. Clorinda keeps that: each oscillator has a fixed offset, the same in every Clorinda and every render. In cents, OSC 1 / OSC 2: voice 1 −0.046 / +0.033, 2 −0.007 / −0.072, 3 +0.072 / −0.020, 4 −0.098 / +0.046, 5 −0.033 / +0.020, 6 +0.007 / +0.085, 7 −0.059 / −0.085, 8 +0.098 / +0.059. The widest pair, 0.195 cent apart, beats every 68 s at C5 and every 17 s at C7: the voices sound in tune.

**MASTER TUNE** (the header) moves both oscillators of every voice through two diodes, which make a dead zone at the centre: −239.6, −90.9, −1.8, 0, +1.8, +90.9, +239.6 cents at 0, 2.5, 4.5, 5.0, 5.5, 7.5, 10, within ±2 cents from 4.5 to 5.5. With TRACK on it moves the cutoff by as much.

**The pan trims** (the header) place each voice from fully left at L 100 % to fully right at R 100 %, left $\cos\theta$ and right $\sin\theta$ for $\theta = (\text{pan} + 1)\,\pi / 4$: a voice in the centre is −3.01 dB on each side.

## How it works

The voice is solved from its circuit, part by part, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

The oscillators are triangle cores whose saw is the triangle folded and whose pulse compares it with the width. The saw's and the pulse's jumps and sync's restarts are corrected by band-limited steps and ramps (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"), each placed at its exact time within its sample. Their aliases stay below −80 dB from 16.35 Hz to 8.37 kHz. See [band-limited steps](page:theory/band-limited-steps).

The transistors that turn a knob's voltage into a current are solved from the diode law against their emitter resistors, and every transconductance amplifier is a $\tanh$ of its input; F-ENV's and MASTER TUNE's diodes are solved by Newton's method. Each envelope is one capacitor, each segment a one-pole toward its target with $\tau = R_X C_X \cdot 10^{-V / 60\ \text{mV}}$ for its rate voltage $V$. The pink noise is white noise through fifteen pole-zero pairs, one an octave.

The four-pole is four current-gain stages, each $C\,\dot v_k = -g\,\operatorname{floor}(x_k)$ with $x_k$ its node's current in volts, $g$ set by the cutoff and the floor a smooth knee where the stage's input diode stops conducting; the resonance amplifier's current enters the first node, its coupling capacitor taken from the sample before. The two-pole is the same chip wired as a state variable filter: a summing stage and two integrators, the resonance loop through two diodes with a capacitor across them. Every capacitor is integrated by the trapezoidal rule prewarped at the corner (Zavalishin 2012, "The Art of VA Filter Design"); the four-pole's four unknowns are solved each sample by Newton's method by back-substitution, the two-pole's three by Newton's method in closed form. Each voice's mix is band-limited to 20 kHz, then the filter and the amplifier run at four times the sample rate and are filtered back down. See [oversampling](page:theory/oversampling).

The LFO, the Modulation Panel's LFO, the sample and hold, the levers and the noise run once for the instrument; each voice adds their octaves to its pitch and cutoff and slides its key. The voices render in two groups of four.

The circuit's values come from its service manual (third edition) and owner's manual and from its chips' data sheets.
