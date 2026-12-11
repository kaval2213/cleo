# Casella

Casella is a monophonic synthesizer whose voice is a model of an analog circuit of the 1970s, part by part. Three oscillators, exponential in a control voltage of 1 V an octave, give rising saws, a square, two pulses of any width, a triangle and a sine, and can modulate one another; coloured noise, a ring modulator, a four-pole low-pass filter that oscillates at its top, an ADSR and an AR envelope, a VCA, a sample and hold on an internal clock, two inverters, a lag and an electronic switch complete it. A patch panel of 42 inputs routes them: each input keeps its normal, takes none, or takes one of 27 sources. The lowest held key sounds, and every key struck triggers the ADSR. It plays the notes of its pattern's 16 steps, or MIDI notes. The output is mono on both channels.

## The panel

Every slider and knob is a position $p$ from 0 to 1, shown 0.0 to 10.0 where its value has no unit of its own; every one moves continuously, and the switches have the positions they name. Some sliders are audio-taper pots, whose share of the resistance from the low end is

$$a(p) = \frac{k^p - 1}{k - 1}, \quad k = \left(\frac{1}{0.15} - 1\right)^2,$$

15 % at the middle.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Casella has no factory patterns; both can be undone.

**Notes.** The step roll: 16 steps against the pattern's 37 notes, three octaves.

- Edit: a click on an empty cell places a note, a vertical drag on a note changes its pitch, a right click or a right drag deletes notes, Shift+click shows the pattern in the piano roll.
- Link: drag from a note to the next note after it to link them; drag again to remove the link. A linked note sounds with the gate held and no trigger, legato, so the envelopes do not restart; a link to the same note is a tie. A link shows as an elbow line. PORTAMENTO, when it is on, glides to every new pitch, linked or not.
- A step's gate is high for the first half of the step, and held into the next step when that step is linked.
- A note's level is kept with it and changes nothing: every note sounds alike.

The octave switch beside it sets where the pattern's three octaves lie, from C0–C3 to C3–C6. The switch is part of the pattern: each pattern keeps its own, and it has no MIDI learn and no undo.

**Header.** TUNING ON (OFF, ON) and TUNING lift every key ([below](#the-keyboard-the-oscillators-the-noise-the-ring-modulator-the-envelopes-and-the-vca)). They belong to the module, not to the sound: a preset neither stores nor changes them. The module starts with TUNING off.

The machine's sections follow, left to right in two rows: Controller, VCO-1, VCO-2, VCO-3, Noise, Ring modulator, VCF, Envelopes, VCA and Mixer above; S/H, Internal clock, Electronic switch, Inverter 1, Inverter 2 and Lag below. Each patch input stands beside the slider that scales it ([Patch panel](#patch-panel)). The defaults are in brackets.

| Control | Group | Formula |
|---|---|---|
| Bend | Controller | $-1$ to 1 (shown −10.0 to 10.0), back to 0 on release; MIDI pitch bend sets it, the last wins: $\pm 1/6$ V on the keyboard's CV after PORTAMENTO, two semitones at 1 V an octave |
| PORTAMENTO | Controller | $\tau = 500\ \text{k}\Omega \cdot a(p) \cdot 1\ \mu\text{F}$, shown as $\tau$: 0 at 0, 22 ms at 2.5, 75 ms at 5.0, 500 ms at 10 [0] |
| PORTAMENTO ON | Controller | off or on [off]; MIDI CC 64 also turns it on while held |
| TONE INTERVAL | Controller | at VARIABLE the keyboard's span over its four octaves: 1.772, 2.294, 3.249, 5.570, 10.84 V at 0, 2.5, 5.0, 7.5, 10; 4.00 V at 6.13 [6.13] |
| TONE INTERVAL MODE | Controller | VARIABLE (TONE INTERVAL's span) or FIXED (exactly 1 V an octave) [FIXED] |
| INITIAL FREQ | VCO-1, VCO-2, VCO-3 | the frequency at the low C with every input at 0, shown in Hz: 10, 44.6, 178, 884, 8318 Hz at 0, 2.5, 5.0, 7.5, 10 [3.198: 65.41 Hz, so A4 is 440 Hz] |
| FINE TUNE | VCO-1, VCO-2, VCO-3 | 0 to +529 cents, shown in cents [0] |
| FM 1, FM 2, FM 3 | VCO-1, VCO-2, VCO-3 | audio-taper sliders, at 10 0.970, 0.441, 0.206 octaves a volt, at 7.5 0.314, 0.160, 0.079 [0] |
| AUDIO / LF | VCO-1, VCO-2, VCO-3 | LF: the frequency times 1/333, the KBD CV's normal broken [AUDIO] |
| PULSE WIDTH | VCO-2, VCO-3 | the pulse high for 10 % to 90 % of the period, linear, shown in percent [50 %] |
| PWM | VCO-2 | the PWM input at 11.08 % of the period a volt at 10 [0] |
| COLOR | Noise | −6.0 dB an octave above 30 Hz at 0, −2.3 dB at 5.0, white at 10 [10] |
| LEVEL | Noise | an audio-taper slider: the white at 4.79 V rms at 10 [10] |
| X, Y | Ring modulator | each input's share, linear [10] |
| AUDIO / DC | Ring modulator | AUDIO couples X through 235 ms and Y through 90 ms; DC passes their means [AUDIO] |
| RING MOD, VCO 1 SQUARE, VCO 2 PULSE, VCO 3 SAW, NOISE | VCF | the five audio sliders, audio taper: unity through the open filter at 10 [VCO 3 SAW 10, the others 0] |
| ADSR, VCO 2 SINE | VCF | the cutoff's control inputs: 1.050, 0.663, 0.420 octaves a volt at 10, 7.5, 5.0 [0] |
| INITIAL FREQ | VCF | the pole, shown in Hz: 10.9, 54.8, 246, 1390, 15711 Hz at 0, 2.5, 5.0, 7.5, 10 [10] |
| FINE TUNE | VCF | −573 to +573 cents, 0 at 5.0, shown in cents [5.0] |
| RESONANCE | VCF | the pass band −7.9, −11.7, −14.0 dB at 2.5, 5.0, 6.9; oscillation from about 6.9 [0] |
| ATTACK | Envelopes | the ADSR's $\tau_A = (1\ \text{k}\Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 2\ \mu\text{F}$, shown as the attack's time, $0.434\,\tau_A$: 0.87 ms, 131 ms, 0.869 s at 0, 5.0, 10 [0] |
| DECAY | Envelopes | $\tau_D = (300\ \Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 2\ \mu\text{F}$, shown as $\tau_D$: 0.60 ms, 301 ms, 2.00 s at 0, 5.0, 10 [5.0] |
| SUSTAIN | Envelopes | 0 V below 0.6, then 1.047 V a step of 1.0 to 9.84 V at 10 [6.0: 5.65 V] |
| RELEASE | Envelopes | $\tau_R = (100\ \Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 2\ \mu\text{F}$, shown as $\tau_R$: 0.20 ms, 300 ms, 2.00 s at 0, 5.0, 10 [3.0] |
| AR ATTACK, AR RELEASE | Envelopes | $\tau_A = (2.48\ \text{k}\Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 1\ \mu\text{F}$, $\tau_R = (300\ \Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 1\ \mu\text{F}$, shown as $\tau$: 2.48 and 0.30 ms at 0, 152 and 150 ms at 5.0, 1.00 s at 10 [0, 3.0] |
| GATE | Envelopes | KEYBOARD: the keys gate and trigger the envelopes; EG GATE: the EG GATE input does, the clock's square by its normal [KEYBOARD] |
| MANUAL START | Envelopes | on while pressed: the gate on both envelopes, and the ADSR triggered at the press, whatever GATE selects |
| VCF, RING MOD | VCA | the audio inputs, `+` and `−`, audio taper [VCF 10, RING MOD 0] |
| AR, ADSR | VCA | the control inputs, linear: AR into the linear gain, unity at 10 V; ADSR into the exponential gain, 10 dB a volt, unity at 10 V [AR 0, ADSR 10] |
| INITIAL GAIN | VCA | added to the linear gain: unity at 10 [0] |
| VCF, VCA | Mixer | audio taper: −0.4608, −0.1504, −0.0619 at 10, 7.5, 5.0 [VCF 0, VCA 10] |
| LEVEL | S/H | the share of the input sampled: 0.676 at 10, 0.307 at 5.0 [10] |
| CLOCK RATE | Internal clock | shown in Hz: 0.239, 10.06, 21.89, 38.95, 83.60 Hz at 0, 2.5, 5.0, 7.5, 10 [5.0] |
| INPUT 2 LEVEL, INPUT 4 LEVEL | Inverter 1 | the gain $-1$, $-0.632$, $-0.400$, 0 at 10, 7.5, 5.0, 0 [0] |
| INPUT 1 LEVEL | Inverter 2 | as Inverter 1's [0] |
| LAG TIME | Lag | $\tau = (990\ \Omega + 1\ \text{M}\Omega \cdot a(p)) \cdot 0.1\ \mu\text{F}$ (a source's 1 kΩ beside the input's 100 kΩ), shown as $\tau$: 0.099, 4.54, 15.1, 40.2, 100.1 ms at 0, 2.5, 5.0, 7.5, 10 [0] |
| the 42 inputs | each beside its slider | each input's normal, none, or one of the 27 sources ([Patch panel](#patch-panel)) [the normal] |

A preset stores every control but TUNING ON and TUNING: the 42 patch choices and Bend included. MANUAL START is on only while pressed, so a preset holds it off. Channel aftertouch and CC 1 set nothing.

**TONE INTERVAL.** At FIXED the keyboard is exactly 1 V an octave: MIDI key $n$ gives $(n - 36)/12$ V, 0 V at the low C, MIDI 36. At VARIABLE the knob sets the current through the keys' resistor chain, and with it the span of the 48 half steps from the low C to the high C, from 1.772 V at 0 (less than two octaves over four of keys) through 4.00 V at 6.13 (the standard interval) to 10.84 V from 9.2 up, where the current source saturates:

$$I = \min\left(\frac{4.062\ \text{V}}{1\ \text{k}\Omega + 10\ \text{k}\Omega\,(1 - p)},\ \frac{10.84\ \text{V}}{4.8\ \text{k}\Omega + R_t}\right), \quad V(n) = I \cdot \left(R_t + 4.8\ \text{k}\Omega \cdot \frac{n - 36}{48}\right),$$

for every MIDI key, below the low C too. At FIXED $I$ is the current that gives exactly 4.00 V over the four octaves.

**TUNING.** With TUNING ON the chain's low end returns through TUNING's 1 kΩ rheostat, $R_t = 1\ \text{k}\Omega \cdot p$, so every key rises by $I \cdot R_t$: at FIXED +0.417 V at 5.0 (500 cents on a VCO's KBD input) and +0.833 V at 10; at VARIABLE it scales with the current. Off, $R_t$ is 0. It is the module's tuning, as a master tune: the VCOs' and the filter's keyboard inputs all follow it.

**MANUAL START** gates the envelopes by hand: while it is held the ADSR's and the AR's gate is high whatever GATE selects, and its press triggers the ADSR. With GATE at KEYBOARD the keys still trigger while it is held.

The track's fader is the volume, and its pan is the machine's PAN.

## The keyboard, the oscillators, the noise, the ring modulator, the envelopes and the VCA

**Keys.** The lowest held key sounds: a key struck above it does not change the pitch. Every key struck sends a trigger, one above the sounding key too, on which the ADSR repeats its attack and decay from where it stands; the AR, which takes only the gate, goes on. The gate is high while any key is held. Releasing the sounding key while others are held falls back to the lowest still held, with no trigger. After the last key is up the pitch stays at that key's, so the next key glides from it. Before the first key the pitch is C4's. MIDI notes follow the same rules. A pattern's linked step changes the pitch with no trigger.

**PORTAMENTO** charges a capacitor toward the new key's voltage with $\tau$ (the table), when PORTAMENTO ON is on or CC 64 is held. The CV is 1 V an octave, so the glide is exponential in octaves, up and down alike, and lands within a cent of its end after $\tau \ln 1200 \approx 7.1\,\tau$, 3.5 s at 10. Bend adds its $\pm 1/6$ V after the glide.

**Pitch.** Each oscillator is a rising ramp from 0 to 10 V whose frequency is exponential in the sum of its inputs:

$$f = 10\ \text{Hz} \cdot 2^{\,o}, \quad o = o_{\text{INITIAL}} + o_{\text{FINE}} + v_{\text{KBD}} + \sum_{i=1}^{3} g_i\, v_i,$$

with INITIAL FREQ's $o_{\text{INITIAL}}$ (0 to 9.70 octaves), FINE TUNE's $o_{\text{FINE}}$ (0 to +529 cents), the KBD CV input's $v_{\text{KBD}}$ volts at 1 V an octave unattenuated, and each FM input's $v_i$ volts through its slider at $g_i$ octaves a volt (0.970, 0.441, 0.206 at 10). So INITIAL FREQ spans ten octaves from 10 Hz; both INITIAL FREQ and FINE TUNE at 10 give 11.3 kHz. The default INITIAL FREQ, 3.198, puts every VCO at 65.41 Hz on the low C and A4, MIDI 69, at 440 Hz. The ADSR, FM 2's normal, moves a VCO up to 4.41 octaves. LF divides the frequency by 333 (0.03 to 25 Hz over INITIAL FREQ, 33.9 Hz with INITIAL FREQ and FINE TUNE at 10) and breaks the KBD CV's normal: an LF oscillator does not follow the keys unless a source is patched into its KBD CV input.

**Cross modulation.** The FM inputs' normals are the S/H, the ADSR and VCO 2's sine for VCO 1; the S/H, the ADSR and VCO 1's square for VCO 2; the noise, the ADSR and VCO 2's sine for VCO 3. VCO 2's sine into VCO 1 and VCO 1's square into VCO 2 make a loop: the three oscillators run together each sample, each modulator's wave taken from the sample before. A VCO's wave patched into any VCO's KBD CV or FM input joins the same loop.

**The waves.** The saws rise from 0 to 10 V and fall at once. The pulses are 0 or 10.27 V, high while the saw is below a threshold: VCO 1's square at 50 %, VCO 2's pulse at PULSE WIDTH's 10 % to 90 % plus PWM's 11.08 % of the period a volt (at 10), vanishing at 0 % and 100 %, VCO 3's at its PULSE WIDTH. VCO 2's triangle is its saw folded, ±5 V, +5 V at the saw's reset and −5 V at its middle. VCO 2's sine is the triangle rounded by a square-law pair, $x\sqrt{2 - x^2}$, flat beyond its full scale, which the triangle passes by 10 %: ±5 V, in opposite phase to the triangle, its distortion −41.3 dB, the least the circuit gives. Every wave's alias stays below −80 dB from C2 to C7.

**The noise.** The source is white and Gaussian, clipped at ±10 V: 4.79 V rms at LEVEL 10 and COLOR 10. COLOR pans from a filtered noise falling 6 dB an octave above 30 Hz (at 0, 1.84 V rms) to the white (at 10), −2.3 dB an octave at 5.0. LEVEL is an audio-taper slider after the clipping, so lowering it never clips.

**The ring modulator** multiplies X by Y: $x\,y / 5$ for volts at its inputs, so two 5 V inputs give nearly 5 V. With AUDIO each input is coupled, X through 235 ms and Y through 90 ms, so a saw and a sine give their sums and differences and neither input; with DC their means pass too, so the saw's 5 V mean lets the sine through. X passes a transistor pair, which compresses it a little at high levels, −0.57 dB at 5 V and −2.0 dB at 10 V.

**The ADSR.** A trigger with the gate high starts the attack, which charges toward 14.2 V and ends at exactly 10 V; the decay falls toward SUSTAIN's 0 to 9.84 V; with the gate low the release falls to 0. Each stage is exponential with its slider's $\tau$ (the table) on the envelope's 2 µF. A trigger while the gate holds restarts the attack from where the envelope stands. A gate without a trigger (as the EG GATE input can give) goes to SUSTAIN at DECAY's rate. The sustain capacitor shares its charge with the envelope's, so a fast decay passes SUSTAIN and settles back in about 48 ms.

**The AR** takes the gate only: it rises toward 10 V with AR ATTACK's $\tau$ while the gate is high and falls to 0 with AR RELEASE's after it. A key struck while the gate holds changes nothing.

**The VCA** amplifies its `+` input less its `−` input (the VCF and the ring modulator by the normals) by

$$g = \frac{v_{\text{AR}}}{10\ \text{V}} + \text{INITIAL GAIN} + 10^{(v_{\text{ADSR}} - 10\ \text{V}) / 2\ \text{V}},$$

each input after its slider: the linear input unity at 10 V, as INITIAL GAIN at 10, the exponential input 10 dB a volt, unity at 10 V and −100 dB at 0 V, so the VCA never closes completely. A gain above 1 (the AR and INITIAL GAIN both up) is not limited. The input passes a transistor pair: a 10 V peak-to-peak sine leaves at 9.85 V with its 3rd harmonic at −48.8 dB. It is coupled down to DC.

## The VCF

The filter is a four-pole low pass, about 24 dB an octave far above its pole, behind a mixer of five audio inputs and with a resonance loop that makes it oscillate.

**The inputs.** The five audio sliders (the ring modulator, VCO 1's square, VCO 2's pulse, VCO 3's saw and the noise by the normals) each give unity through the open filter at 10. Their sum drives a transistor pair, so one input at 10 V peak to peak leaves at 9.85 V with its 3rd harmonic at −48.7 dB, and two at once (20 V) at 18.9 V with −36.9 dB: several inputs up press the limiter.

**The cutoff.** The pole is

$$f_c = 10.868\ \text{Hz} \cdot 2^{\,o},$$

$o$ the octaves of INITIAL FREQ (0 to 10.5: 10.9 Hz to 15.7 kHz), FINE TUNE (±573 cents), the KBD CV input at 1 V an octave unattenuated, and the two control inputs (the ADSR and VCO 2's sine by the normals) at 1.050 octaves a volt at 10, so the ADSR's 10 V moves the filter 10.5 octaves. With INITIAL FREQ at 10 the filter is open.

**RESONANCE** feeds the output back to the input. As it rises the pass band falls, −7.9, −11.7 and −14.0 dB at 2.5, 5.0 and 6.9, and the peak at the pole grows. From about 6.9 the filter oscillates by itself (6.87 for a pole at 10 Hz, 7.12 at 1 kHz, 9.64 at 10 kHz): a near sine at about 0.92 of the pole, about 13 V peak to peak up to 1 kHz. At RESONANCE 10 with INITIAL FREQ 0 it oscillates at 10 Hz; played from the keyboard it runs a little sharp, 38 cents at 784 Hz, as the circuit does. Levels against an input slider at 10 for a pole at 1 kHz:

| | 0.1 × | 0.5 × | 1 × | 2 × | 4 × | 8 × |
|---|---|---|---|---|---|---|
| RESONANCE 0 | −0.17 dB | −3.85 dB | −11.97 dB | −27.84 dB | −49.07 dB | −72.37 dB |
| RESONANCE 2.5 | −7.79 dB | −5.37 dB | −7.92 dB | −27.66 dB | −49.09 dB | −72.37 dB |
| RESONANCE 5.0 | −11.63 dB | −9.20 dB | −0.99 dB | −27.52 dB | −49.11 dB | −72.37 dB |
| RESONANCE 6.5 | −13.47 dB | −11.33 dB | +11.08 dB | −27.44 dB | −49.12 dB | −72.37 dB |

The output clips at ±13.5 V and goes to the VCA's `+` input by its normal.

## The sample and hold, the clock and the mixer

**The S/H** takes its input's value at each rising edge of its clock and holds it exactly until the next; it starts at 0 V. Its input is the noise by the normal, through a pole at 5.12 kHz, so the noise's COLOR and LEVEL shape the samples too; LEVEL passes 0.676 of it at 10 and 0.307 at 5.0. White noise at LEVEL 10 gives samples of 1.96 V rms. Its output is the first FM input's normal on VCO 1 and VCO 2: random pitches at the clock's rate, unquantized.

**The internal clock** runs free from the module's start; keys never reset it. CLOCK RATE sets it from 0.239 Hz to 83.6 Hz, linear in the slider above 0.8 (the table). Its square is 0 or 10.27 V, high for the first half of each period, and its rising edge is the trigger that clocks the S/H by the EXT CLOCK input's normal and always toggles the electronic switch.

**GATE.** At KEYBOARD the keyboard's gate and trigger drive the envelopes. At EG GATE the EG GATE input does, the clock's square by its normal: the ADSR attacks at each rising edge, the AR follows the square's high half, so the envelopes repeat at the clock's rate while the keys set only the pitch.

**The mixer** sums the VCF (through VCF) and the VCA (through VCA), inverted: −0.4608 at 10, clipped at ±13.5 V. Its output is the module's: 10 V is full scale, so the output clips at +2.6 dBFS. With VCF up, the filter's output passes ungated beside the VCA.

## The voltage processors and the electronic switch

**The inverters.** Inverter 1 sums four inputs and inverts them: INPUT 1 and INPUT 3 at exactly −1, INPUT 2 and INPUT 4 through their LEVEL sliders at −1, −0.632, −0.400 and 0 at 10, 7.5, 5.0 and 0. INPUT 2's normal is −10 V, so INPUT 2 LEVEL alone gives up to +10.24 V; INPUT 4's is the keyboard's CV, so INPUT 4 LEVEL gives up to $-\text{CV}$, the keyboard turned over. Inverter 2 has INPUT 1 through its LEVEL, normalled to +10 V (up to −10.24 V), and INPUT 2 at −1. Both clip at ±13.5 V.

**The lag** is a one-pole low pass, 6 dB an octave: its $\tau$ from 0.1 ms to 0.1 s over LAG TIME (the table), its −3 dB point from 1.6 kHz to 1.6 Hz. It passes 0.990 of its input at DC. LAG IN has no normal: patch a source into it.

**The electronic switch** joins A or B to C, in turn: each trigger of the internal clock toggles it, so A and B alternate at half CLOCK RATE (10.95 Hz at 5.0); it starts on A. A cord into EXT CLOCK does not move it. At each change the leaving side opens at once and the joining side starts to conduct 1.1 to 1.8 ms later (later for a higher signal), fully on about 0.5 ms after that, passing 0.99728: a short gap at every change. It works either way: a terminal with a source patched into it is an input, one without is an output. So C out is whichever of A and B is joined, and A or B out is C while it is joined, 0 V otherwise.

## Patch panel

Each input keeps its normal, takes none, or takes one source. A source may feed any number of inputs. The 27 sources: VCO 1 SAW, VCO 1 SQUARE, VCO 2 SAW, VCO 2 TRIANGLE, VCO 2 SINE, VCO 2 PULSE, VCO 3 SAW, VCO 3 PULSE, NOISE, RING MOD, VCF, VCA, ADSR, AR, S/H, CLOCK (the clock's square), KBD CV (the keyboard's CV after PORTAMENTO and Bend), KBD GATE (10 V while a key is held), KBD TRIG (10 V for 1 ms at each key struck), INVERTER 1, INVERTER 2, LAG, SWITCH A, SWITCH B, SWITCH C, MIXER VCF OUT and MIXER VCA OUT. A patched input shows its source in the accent colour.

- **none** is a dummy plug: on an input with a slider it equals that slider at 0; on one without, nothing goes in (a KBD CV input at 0 V, EXT CLOCK never sampling, EG GATE never gating).
- **The mixer's jacks.** MIXER VCF OUT and MIXER VCA OUT are the mixer's sliders' outputs: the input times the slider's share. Using one as a source takes its slider out of the mixer.
- **The switch's terminals.** A terminal is an input or a source, never both: a terminal with a source patched into it leaves every list of sources, and a terminal some input takes as a source has its own selector disabled, its tooltip naming the inputs that take it.
- **EXT CLOCK and EG GATE** take sharp rising edges: the input passes a 47 µs high pass and triggers where that crosses 1.2 V upward, so a pulse, a gate or a square triggers once per rising edge and a slow wave, a 10 V sine below about 400 Hz, never. EG GATE's gate is high while its input is above 1.2 V.
- **Feedback.** A patch that feeds a source back into itself through another block, as the VCA into VCO 1's FM 1, takes the fed-back value one sample late; a VCO's wave into a VCO's input runs in the oscillators' loop instead ([above](#the-keyboard-the-oscillators-the-noise-the-ring-modulator-the-envelopes-and-the-vca)).

| Input | Normal | What it drives |
|---|---|---|
| VCO-1 KBD CV input | KBD CV (broken in LF) | VCO 1 at 1 V an octave |
| VCO-1 FM 1, FM 2, FM 3 input | S/H, ADSR, VCO 2 SINE | VCO 1 through FM 1, FM 2, FM 3 |
| VCO-2 KBD CV input | KBD CV (broken in LF) | VCO 2 at 1 V an octave |
| VCO-2 FM 1, FM 2, FM 3 input | S/H, ADSR, VCO 1 SQUARE | VCO 2 through FM 1, FM 2, FM 3 |
| VCO-2 PWM input | NOISE | VCO 2's pulse width through PWM |
| VCO-3 KBD CV input | KBD CV (broken in LF) | VCO 3 at 1 V an octave |
| VCO-3 FM 1, FM 2, FM 3 input | NOISE, ADSR, VCO 2 SINE | VCO 3 through FM 1, FM 2, FM 3 |
| Ring modulator X input, Y input | VCO 2 SINE, VCO 1 SAW | the ring modulator through X, Y |
| VCF RING MOD, VCO 1 SQUARE, VCO 2 PULSE, VCO 3 SAW, NOISE input | RING MOD, VCO 1 SQUARE, VCO 2 PULSE, VCO 3 SAW, NOISE | the filter's input through the five audio sliders |
| VCF KBD CV input | KBD CV | the cutoff at 1 V an octave |
| VCF ADSR input, VCO 2 SINE input | ADSR, VCO 2 SINE | the cutoff through the two control sliders |
| Envelopes EG GATE | CLOCK | the envelopes' gate and trigger at GATE's EG GATE |
| VCA VCF input, RING MOD input | VCF, RING MOD | the VCA's `+` and `−` inputs |
| VCA AR input, ADSR input | AR, ADSR | the VCA's linear and exponential gain |
| Mixer VCF input, VCA input | VCF, VCA | the mixer through VCF, VCA |
| S/H IN | NOISE through a 5.12 kHz pole (a source patched in takes its place) | the S/H through LEVEL |
| S/H EXT CLOCK | the internal clock's trigger | the S/H's sampling |
| Electronic switch SWITCH A, B, C | none | each an input or a source |
| Inverter 1 INPUT 1, INPUT 3 | none | Inverter 1 at −1 |
| Inverter 1 INPUT 2 | −10 V | Inverter 1 through INPUT 2 LEVEL |
| Inverter 1 INPUT 4 | KBD CV | Inverter 1 through INPUT 4 LEVEL |
| Inverter 2 INPUT 1 | +10 V | Inverter 2 through INPUT 1 LEVEL |
| Inverter 2 INPUT 2 | none | Inverter 2 at −1 |
| Lag LAG IN | none | the lag |

## How it works

The voice is solved from its circuit, part by part, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

The keyboard is a current source into a chain of 48 resistors, a key shorting its node onto the CV line, so the lowest key wins; the glide is one capacitor charged toward it. Each oscillator is a capacitor charged by an exponential pair and emptied at once: an ideal rising ramp, its reset a band-limited step (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"). The pulses' edges and the triangle's corners take band-limited steps and ramps too, each at its exact time within its sample. See [band-limited steps](page:theory/band-limited-steps). The sine's square law and the ring modulator's product run at twice the sample rate and are filtered back down. See [oversampling](page:theory/oversampling). The noise is Gaussian at the sample rate.

Each envelope is a capacitor charged and discharged through its sliders; the ADSR's latch ends the attack at 10 V. The VCA is a transistor pair whose tail current is the sum of a linear and an exponential converter.

The filter is four transistor pairs, each driving an integrating capacitor, behind an input pair; the resonance network feeds the fourth stage back to the input. Its four outputs are solved each sample by Newton's method, each capacitor integrated by the trapezoidal rule (Zavalishin 2012, "The Art of VA Filter Design"), at four times the sample rate. The circuit sets the pole and the onset of oscillation itself, so they need no tuning tables. A noise of 1 µV at its input lets the oscillation start from silence.

The S/H holds its sample exactly; the clock is its capacitor's ramp between two thresholds. The switch's two transistors conduct linearly from their pinch-off, each gate driven through its own slow RC. The patch panel's blocks run in the order their inputs need, once a sample.

The circuit's values come from its service manual and owner's manual and from its modules' drawings and its chips' data sheets.
