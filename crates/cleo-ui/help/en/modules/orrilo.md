# Orrilo

Orrilo is a monophonic synthesizer whose voice is a model of an analog circuit of 1978, part by part. Two oscillators, linear in a control voltage, give a folded triangle, a saw, a pulse of any width or white noise, and a saw, a square, a narrow pulse or a ring modulator of the two; two levels mix them into a high-pass and a low-pass filter in series, each able to scream on its own, then a transistor amplifier. A delayed envelope reaches the pitch, an envelope with a hold time the filters and the amplifier; a modulation generator, a sample and hold, a second amplifier, the noises and two hand controllers are routed by a patch panel of eleven inputs. The highest held key sounds, and the envelopes restart at every change of it. It plays the notes of its pattern's 16 steps, or MIDI notes. The output is mono on both channels.

## The panel

Every knob is a position $p$ from 0 to 1, shown 0.0 to 10.0 where its value has no unit of its own; every knob moves continuously, and the switches have the positions they name. Most knobs are audio-taper pots, whose share of the resistance from the low end is

$$a(p) = \frac{k^p - 1}{k - 1}, \quad k = \left(\frac{1}{0.15} - 1\right)^2,$$

15 % at the middle.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Orrilo has no factory patterns; both can be undone.

**Notes.** The step roll: 16 steps against the pattern's 37 notes, three octaves.

- Edit: a click on an empty cell places a note, a vertical drag on a note changes its pitch, a right click or a right drag deletes notes, Shift+click shows the pattern in the piano roll.
- Link: drag from a note to the next note after it to link them; drag again to remove the link. A linked note sounds with the gate held, legato, so the envelopes do not restart; a link to the same note is a tie. A link shows as an elbow line. PORTAMENTO glides to every new pitch, linked or not.
- A step's gate is high for the first half of the step, and held into the next step when that step is linked.
- A note's level is kept with it and changes nothing: every note sounds alike.

The octave switch beside it sets where the pattern's three octaves lie, from C0–C3 to C3–C6. The switch is part of the pattern: each pattern keeps its own, and it has no MIDI learn and no undo.

**Header.** MASTER TUNE, −213.3 to +213.3 cents on both oscillators, never the filters, shown in cents; in tune at 5.0, where it starts, and linear: ±106.5 cents at 2.5 and 7.5. It belongs to the module, not to the sound: a preset neither stores nor changes it.

The machine's sections follow, left to right, the patch panel last.

| Control | Group | Formula |
|---|---|---|
| CONTROL WHEEL | Controller | the wheel $b$, $-1$ to 1 (shown −10.0 to 10.0), back to 0 on release; MIDI pitch bend sets it as $(v - 8192) / 8192$: $5\,b$ volts, a patch source only ([below](#the-modulation-generator-the-controllers-and-the-patch-panel)) |
| MOMENTARY | Controller | on while pressed; MIDI CC 64 sets it, on at 64 or more: a source for the three trigger inputs only |
| PORTAMENTO | Controller | the glide's time constant $\tau_P = (980\ \Omega + 2\ \text{M}\Omega \cdot a(p)) \cdot 0.22\ \mu\text{F}$, shown as $\tau_P$: 0.22 ms at 0, 66 ms at 5.0, 440 ms at 10 |
| WAVEFORM | VCO-1 | Triangle (with a flat top), Saw, Pulse (its width by PW), Noise (white) |
| PW | VCO-1 | the pulse high for $0.5 + v_t / 2A$ of the period: 50.04 % at 0, 74.7 % at 5.0, 94.3 % at 9.0, 99.3 % at 10 |
| SCALE | VCO-1 | 32', 16', 8', 4': $s = -2, -1, 0, 1$ octaves |
| WAVEFORM | VCO-2 | Saw, Square, Narrow pulse (low for 11.8 % of the period), Ring (the ring modulator) |
| PITCH | VCO-2 | −1.121, −0.449, 0, +0.449, +1.121 octaves at 0, 2.5, 5.0, 7.5, 10, shown in cents |
| SCALE | VCO-2 | 16', 8', 4', 2': $s = -1, 0, 1, 2$ octaves |
| MG/T.EXT | Frequency modulation | TOTAL EXT on both oscillators, at 10 1.185 octaves a volt: the MG's triangle gives ±0.135, 0.421, 1.024, 3.137 octaves at 2.5, 5.0, 7.5, 10 |
| EG1/EXT | Frequency modulation | FREQ on both oscillators alike: EG 1 at rest, −5 V, gives −0.251, −0.783, −1.904, −5.848 octaves at 2.5, 5.0, 7.5, 10 |
| VCO-1 LEVEL, VCO-2 LEVEL | VCO mixer | each oscillator's wave into the mixer: −27.4, −17.5, −9.8 dB at 2.5, 5.0, 7.5 against 10, silent at 0 |
| HIGH PASS CUTOFF FREQUENCY, LOW PASS CUTOFF FREQUENCY | High pass filter, Low pass filter | 1.049 octaves a volt at the chip: the corner 7.7, 67.6, 506.8, 3720, 25400 Hz at 0, 2.5, 5.0, 7.5, 10 |
| HIGH PASS PEAK, LOW PASS PEAK | High pass filter, Low pass filter | the loop gain 0.72, 1.20, 1.41, 1.58, 1.85, 2.21 at 1.0, 3.0, 5.0, 7.0, 9.0, 10: self-oscillation from about 9.0 |
| HIGH PASS MG/T.EXT, LOW PASS MG/T.EXT | High pass filter, Low pass filter | TOTAL EXT on the corner: the MG's triangle gives ±0.219, 0.689, 1.687, 5.130 octaves at 2.5, 5.0, 7.5, 10 |
| HIGH PASS EG2/EXT, LOW PASS EG2/EXT | High pass filter, Low pass filter | HP or LP CUT OFF FREQ on the corner: EG 2's 5.07 V peak gives +1.31 octaves at 5.0, +9.64 at 10 |
| DELAY TIME | EG 1 | the delay before the attack: 0 at 0, 1.55 s at 5.0, 10.3 s at 10 |
| ATTACK TIME, RELEASE TIME | EG 1 | $\tau_A = (300\ \Omega + 2\ \text{M}\Omega \cdot a(p)) \cdot 3.3\ \mu\text{F}$, $\tau_R = (967\ \Omega + 2\ \text{M}\Omega \cdot a(p)) \cdot 3.3\ \mu\text{F}$, shown as $\tau$: 1.0 and 3.2 ms at 0, 0.99 s at 5.0, 6.60 s at 10 |
| HOLD TIME | EG 2 | the gate held after its end for $0.76\,\tau_H$, $\tau_H = (500\ \Omega + 2\ \text{M}\Omega \cdot a(p)) \cdot 10\ \mu\text{F}$: 3.8 ms at 0, 2.31 s at 5.0, 17.0 s at 10 |
| ATTACK TIME | EG 2 | $\tau_A = (578\ \Omega + 2\ \text{M}\Omega \cdot a(p)) \cdot 6.8\ \mu\text{F}$ toward 8.87 V, ended at the 5.07 V peak; shown as the time to the peak: 3.3 ms at 0, 1.73 s at 5.0, 11.5 s at 10 |
| DECAY TIME | EG 2 | $\tau_D = (1.3\ \text{k}\Omega + 1\ \text{M}\Omega \cdot a(p) + R_S) \cdot 6.8\ \mu\text{F}$ with SUSTAIN LEVEL's $R_S$, shown as $\tau_D$ at SUSTAIN LEVEL 5.0: 28 ms at 0, 1.05 s at 5.0, 6.83 s at 10 |
| SUSTAIN LEVEL | EG 2 | 0 to 4.96 V, linear: 2.48 V at 5.0 |
| RELEASE TIME | EG 2 | $\tau_R = (300\ \Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 6.8\ \mu\text{F}$, shown as $\tau_R$: 2.0 ms at 0, 1.02 s at 5.0, 6.80 s at 10 |
| MG WAVEFORM | MG | a falling ramp at 0, the triangle at 5.0, a rising saw at 10, the rate unchanged; the rectangle high 98.6 % to 1.4 % of the period |
| MG FREQUENCY | MG | linear: 0.0938, 5.065, 10.019, 14.983, 19.989 Hz at 0, 2.5, 5.0, 7.5, 10 |
| MG RATE | MG | a lamp, lit while the MG's triangle rises |
| FREQ … MVCA CONTROL | Patch panel | each input's normal, or one of the thirteen sources ([below](#the-modulation-generator-the-controllers-and-the-patch-panel)); a patched input shows its source in the accent colour |
| TRIGGER | Patch panel | a lamp, lit while TRIG IN's line is on and for 50 ms after each trigger |

A preset stores every control but MASTER TUNE, the eleven patch choices, the CONTROL WHEEL and MOMENTARY included. Channel aftertouch and CC 1 set nothing.

The track's fader is the volume.

## The keyboard, the oscillators, the envelopes and the amplifier

**Keys.** The highest held key sounds, and releasing it falls back to the highest still held. Both envelopes restart at every change of the sounding key: a key struck with none held, a key struck higher than those held and the fall back to a lower one alike; a key struck below the highest changes nothing. After the last key is up the pitch stays at that key's, so the next key glides from it. The pattern's link is the exception: a linked step's note changes the pitch without restarting the envelopes.

**Pitch.** Each key gives a control voltage $V(n) = 8.39\ \text{V} \cdot 2^{(n - 84)/12}$ for MIDI key $n$, so C6 is 8.39 V and C5 half of it, and both oscillators are linear in it:

$$f = 440\ \text{Hz} \cdot \frac{V(t)}{V(69)} \cdot 2^{\,s + m}$$

for the glided voltage $V(t)$, SCALE's $s$ octaves and $m$ the sum of MASTER TUNE, VCO-2's PITCH and the frequency modulation in octaves. So A4, MIDI 69, is 440 Hz at 8' with the knobs at their middle. The machine's 37 keys are C3 to C6, MIDI 48 to 84; other keys play too, the scale continuing beyond them. The converters are exact: no tracking error and no drift. The oscillators run free: a key changes their pitch, never their phase.

**PORTAMENTO** charges a capacitor toward the new key's voltage with $\tau_P$ (the table): the voltage, and with it the frequency in hertz, approaches the new key's exponentially, so a glide up is quicker than the same glide down. An octave up passes its half octave at $0.53\,\tau_P$ and lands within a cent at $6.8\,\tau_P$; an octave down passes its half at $0.88\,\tau_P$ and lands at $7.5\,\tau_P$, up to 3.0 and 3.3 s at 10. Every new pitch glides; at 0 the glide is too fast to hear. With no key held the capacitor holds the last pitch.

**The frequency modulation.** MG/T.EXT and EG1/EXT send TOTAL EXT and FREQ into both oscillators, 1.185 octaves a volt each at 10, positive volts up; both knobs are audio pots, so most of their depth is in the last quarter (the table). FREQ's normal is EG 1, which rests at −5 V: with EG1/EXT up a note starts below its pitch and rises to it as EG 1's attack ends, 0.78 octave at 5.0, 5.85 at 10. TOTAL EXT's normal is the MG's triangle: vibrato. The sum is limited to ±14.5 octaves, and neither oscillator goes above half the sample rate.

**VCO-1's waves.** The triangle is the saw folded, with a flat top for 14 % of the period. The saw falls from +3.54 to −3.54 V and jumps back. The pulse is high while the saw is under PW's threshold, from a square at 0 to "so narrow as to virtually disappear" at 10. Noise is the white noise ([below](#the-modulation-generator-the-controllers-and-the-patch-panel)).

**VCO-2's waves.** The saw; the square; the narrow pulse, low for 11.8 % of the period; and Ring, the exclusive-or of VCO-1's pulse (with its PW) and VCO-2's square. An exclusive-or of two square waves is their product: sums and differences of their odd harmonics and neither fundamental. With both oscillators on one pitch, Ring is silent; at 150 and 250 Hz it holds 100 Hz, 400 Hz 0.98 dB under it and 200 Hz 8.55 dB under it.

**The mixer.** VCO-1 LEVEL and VCO-2 LEVEL are audio pots: −9.8, −17.5 and −27.4 dB at 7.5, 5.0 and 2.5, silent at 0. At equal LEVELs VCO-2's saw is 9.5 dB louder than VCO-1's. Peak to peak and rms at 10, in microamperes into the mixer:

| VCO-1 | Triangle | Saw | Pulse (square) | Noise |
|---|---|---|---|---|
| peak to peak | 23.3 | 27.3 | 17.9 | 70.0 |
| rms | 7.5 | 6.8 | 7.6 | 8.2 |

| VCO-2 | Saw | Narrow pulse | Ring |
|---|---|---|---|
| peak to peak | 81.5 | 70.7 | 14.2 |
| rms | 20.2 | 19.4 | 6.0 |

**EG 2** drives the amplifier and, through EG2/EXT, the filters. It is one capacitor: the attack charges it toward 8.87 V and ends at the 5.07 V peak, a little over a time constant; the decay falls toward SUSTAIN LEVEL's 0 to 4.96 V and the release toward 0, each exponentially with its knob's $\tau$ (the table). A trigger restarts the attack from where the envelope stands. HOLD TIME keeps the gate up after it falls, at least 3.8 ms.

**EG 1** reaches the pitch through FREQ and the MVCA through MVCA CONTROL. At each trigger its delay starts again (DELAY TIME, nothing at 0); after the delay, while the gate holds, it attacks to its full height and stays there: it has no decay and no sustain. When the gate falls, during the delay too, it releases. Its outputs: TO VCO from −5 V at rest to 0 at the top, EG-1 OUT and TO MVCA from 0 to +5 V, EG 1 REVERSE OUT from +5 V to 0.

**The amplifier** is one transistor whose gain follows EG 2 nearly linearly: 4.48 at EG 2's peak, 2.43 at half of it, 1.27 at a quarter, and exactly 0 at 0. Its gain bends with the signal, so loud signals gain even harmonics: a 0.16 V sine at its input comes out with the second harmonic at −28.7 dB, 0.32 V at −22.8 dB, 0.64 V at −17.0 dB. Full scale is 1 V at its output, the machine's specified 2 V peak to peak; the output clips only at ±13.5 V, +22.6 dBFS. The default sound, VCO-1's saw at 8' through both open filters at EG 2's peak, is 0.434 V rms, −7.3 dBFS.

## The high pass and the low pass

The mixer feeds the high pass, the high pass the low pass, the low pass the amplifier: with one open and the other closing in they are a band pass. The default leaves both open, the high pass at CUTOFF 0, 7.7 Hz, and the low pass at 10, 25.4 kHz; the voice still passes through both chips and their diodes.

**The cutoff.** Each filter's corner is $7.7\ \text{Hz}$ at CUTOFF 0 and rises 1.049 octaves a volt of its summer: 67.6 Hz at 2.5, 507 Hz at 5.0, 3.72 kHz at 7.5, 25.4 kHz at 10, 11.7 octaves. EG2/EXT adds EG 2 (or the CUT OFF FREQ input) through an audio pot, up to +9.64 octaves at 10 at EG 2's peak, +1.31 at 5.0; MG/T.EXT adds TOTAL EXT alike. Each summer clips at ±13.5 V, which EG2/EXT at 10 reaches first. The keyboard does not reach the filters unless KBD CV is patched into a CUT OFF FREQ input; MASTER TUNE never does.

**PEAK** feeds the filter's output back through a pot loaded by a resistor, so it rises fast at first and the last third brings the scream. Past 8.3 the filters would grow on the smallest signal, and from about 9.0 they oscillate by themselves (at 8.0 not): a near sine at the corner, about 0.46 V peak to peak at the filter whatever the corner (0.31 V at 9.0). At CUTOFF 5.0 and PEAK 10 both sing at 500 Hz. Levels against the pass band at CUTOFF 5.0, at 0.1, 0.5, 1, 2 and 4 times the corner:

| | 0.1 × | 0.5 × | 1 × | 2 × | 4 × |
|---|---|---|---|---|---|
| low pass, PEAK 0 | +1.35 dB | −2.25 dB | −7.12 dB | −14.29 dB | −23.77 dB |
| low pass, PEAK 5.0 | +1.53 dB | +3.45 dB | +7.48 dB | −8.26 dB | −21.90 dB |
| low pass, PEAK 7.5 | +1.52 dB | +3.83 dB | +17.27 dB | −7.79 dB | −21.80 dB |
| high pass, PEAK 0 | −16.52 dB | −5.37 dB | −2.43 dB | +0.14 dB | +1.86 dB |
| high pass, PEAK 5.0 | −16.34 dB | +0.33 dB | +12.17 dB | +6.16 dB | +3.73 dB |
| high pass, PEAK 7.5 | −16.35 dB | +0.70 dB | +21.96 dB | +6.63 dB | +3.83 dB |

The low pass falls 12 dB an octave well above its corner, the high pass about 6 dB an octave below its own. At very low corners the oscillation takes about a second to build up.

**The diodes.** Each filter's amplifier has two diodes across its feedback, so a loud mix is squared off at every frequency, the pass band too, with odd harmonics: a sine of 1, 2 and 4 V at the mixer comes out of the open high pass at 0.25, 0.42 and 0.56 V peak to peak, its third harmonic at −37.3, −23.9 and −16.5 dB; through the open low pass too at 0.28, 0.41 and 0.47 V, the third at −30.0, −18.8 and −13.4 dB. Both oscillators at full LEVEL are already well into them.

## The modulation generator, the controllers and the patch panel

**The MG** (the modulation generator) is free running: keys never restart it. Its triangle swings ±2.7 V at MG FREQUENCY's rate, linear from 0.094 Hz at 0 to 20 Hz at 10. MG WAVEFORM tilts it at the same rate, from a falling ramp at 0 through the triangle at 5.0 to a rising saw at 10. Its rectangle is 0 or 4.98 V, high while the triangle falls: 98.6 % of the period at WAVEFORM 0, 50 % at 5.0, 1.4 % at 10, a short pulse, the clock for the sample and hold. The MG RATE lamp is lit while the triangle rises.

| MG WAVEFORM (FREQUENCY 5.0) | 0 | 2.5 | 5.0 | 7.5 | 10 |
|---|---|---|---|---|---|
| rise / fall | 1.38 / 98.44 ms | 25.64 / 74.17 ms | 49.91 / 49.91 ms | 74.17 / 25.64 ms | 98.44 / 1.38 ms |

**The noise.** WHITE is the noise of VCO-1's Noise wave, 5 V peak to peak. PINK is it through one pole at 32.9 Hz, falling 6 dB an octave above it, about 7.9 V peak to peak.

**The sample and hold** follows S/H IN while S/H CLOCK is above 1.36 V, settling in about 0.1 ms, and holds exactly while it is below. So the MG's rectangle takes a new value once a period, KBD TRIG one at each note, and an unpatched clock holds forever. Its output is clipped at ±13.5 V.

**The MVCA** passes MVCA IN with a gain set by MVCA CONTROL through a lamp and a light-dependent resistor: nothing below 0.175 V, then nearly linear to unity at 5 V (0.067, 0.171, 0.482 at 0.5, 1, 2.5 V). The resistor lags, rising with a time constant of 3 ms and falling with 30 ms: a step to 5 V reaches 90 % in 6.9 ms and falls back to 10 % in 69 ms. Its normal control is EG 1, so a patched MVCA IN gets a delayed fade-in: patch the MG's triangle into it and the MVCA's output into FREQ for delayed vibrato.

**The controllers.** The CONTROL WHEEL gives −5 V to +5 V, 0 at the centre; the MOMENTARY switch is a trigger while pressed, and no voltage, so it is offered only to the trigger inputs. MIDI pitch bend moves the wheel and CC 64 the switch. With nothing patched they do nothing: where each acts is its patch.

**Triggers.** A trigger input is on while its voltage is below 2.42 V, and triggers at the moment it turns on. TRIG IN triggers both envelopes; EG1 TRIG IN triggers EG 1, normalled to TRIG IN. So patching TRIG IN takes the keyboard out of both envelopes, and patching EG1 TRIG IN out of EG 1 only. The MG's rectangle triggers once a period, at its fall; EG-1 OUT is on at rest and off at its top. The TRIGGER lamp is lit while TRIG IN's line is on and for 50 ms after each trigger.

**KBD CV** is the glided control voltage $V(t)$, up to 13.5 V; **KBD TRIG** is 0 V while a key is held and 5 V otherwise, high for 2 ms at each change of the sounding key.

**The patch panel.** Each input keeps its normal, or takes one source: the MG's triangle and rectangle, EG-1 OUT, EG 1 REVERSE OUT, EG 2 REV OUT (0 to −5.07 V), PINK, WHITE, S/H OUT, MVCA OUT, the CONTROL WHEEL, MOMENTARY (the trigger inputs only), KBD CV, KBD TRIG. A source may feed any number of inputs. A patch that feeds a source back into itself, as S/H OUT into S/H IN, takes the fed-back value one sample late.

| Input | Normal | What it drives |
|---|---|---|
| FREQ | EG 1 TO VCO (−5 V to 0) | both oscillators through EG1/EXT |
| TOTAL EXT | the MG's triangle | the three MG/T.EXT: the oscillators' and both filters' |
| HP CUT OFF FREQ | EG 2 TO VCF | the high pass's EG2/EXT |
| LP CUT OFF FREQ | EG 2 TO VCF | the low pass's EG2/EXT |
| INITIAL GAIN | none | the amplifier: added to EG 2, positive volts only, the sum held at 5.07 V |
| TRIG IN | the keyboard's trigger | EG 1 and EG 2 |
| EG1 TRIG IN | TRIG IN's line | EG 1 |
| S/H IN | none (0 V) | the sample and hold's input |
| S/H CLOCK | none (holds) | the sample and hold's clock |
| MVCA IN | none (0 V) | the MVCA's input |
| MVCA CONTROL | EG 1 TO MVCA (0 to +5 V) | the MVCA's gain |

## How it works

The voice is solved from its circuit, part by part, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

The keyboard is a resistor ladder trimmed to an exact exponential voltage, and the glide one capacitor charged toward it. Each oscillator is a capacitor discharged by an exponential pair and recharged at once: an ideal falling ramp, its reset a band-limited step (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"). The triangle's knees, the pulses' edges, the ring modulator's every edge and the MG's corners and edges take band-limited steps and ramps too, each at its exact time within its sample; the oscillators' aliases stay below −80 dB from C2 to C7. See [band-limited steps](page:theory/band-limited-steps). The white noise is Gaussian at the sample rate.

Each envelope is a capacitor charged and discharged through its knob, the delay and the hold capacitors ending at a Schmitt trigger's threshold. The amplifier's transistor is solved by the Ebers–Moll equations, its emitter node by Newton's method each sample.

Each filter is a chip of three transistors, by the Ebers–Moll equations, with an amplifier whose diodes limit the loop. Its four unknowns are solved each sample by Newton's method, every capacitor integrated by the trapezoidal rule (Zavalishin 2012, "The Art of VA Filter Design"), each step limited and backtracked so the diodes and junctions converge. The circuit sets the corner and the onset itself, so they need no tuning tables. At PEAK 10 with CUTOFF above 9.0, at 44.1 and 48 kHz, Newton's method stops short of its tolerance on some samples; the sound stays finite. A noise of 1 µV at each chip's input lets the oscillation start from silence. The filters and the amplifier run at eight times the sample rate and are filtered back down. See [oversampling](page:theory/oversampling).

The MG is its integrator as two slopes between its comparator's thresholds. The MVCA's resistor follows its lamp's current with a rise and a fall time constant. The patch panel's sources run in the order their inputs need, once a sample.

The circuit's values come from its service manual and owner's manual and from its chips' data sheets.
