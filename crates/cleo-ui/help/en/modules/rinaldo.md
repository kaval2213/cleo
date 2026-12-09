# Rinaldo

Rinaldo is an 8-voice polyphonic synthesizer whose voice is a model of an analog circuit of 1981, part by part. Each voice has two oscillators, VCO-1 with a triangle, a saw, a pulse and a square, VCO-2 with a sine, a saw, a pulse and the noise; VCO-2 can be restarted by VCO-1 and can bend VCO-1's pitch. A source mixer feeds a high pass and a four-pole low-pass filter with a two-pole tap, then an amplifier, under two envelopes. One LFO with its delay, the bender and the touch pad reach every voice alike. The voices are assigned with first note priority, nothing stolen, in four modes: two polyphonic, unison and solo. It plays the notes of its pattern, of 1 to 8 bars, or MIDI notes. The output is mono on both channels and is not clipped.

## The panel

Every slider and knob is a position $p$ from 0 to 1, shown 0.0 to 10.0 where its value has no unit of its own. VCO-2's RANGE moves in half steps; every other slider and knob moves continuously, and the switches have the positions they name. Most depth sliders drive a transistor that turns the slider's $5\,p$ volts into a current, $I$ solving

$$\frac{R}{\beta}\,I + V_T \ln\!\left(1 + \frac{I}{I_s}\right) = 5\,p\ \text{V}, \quad g(p) = \frac{I(5\,p)}{I(5)}, \quad \beta = 200,\ V_T = 25.85\ \text{mV},\ I_s = 10\ \text{fA},$$

for its base resistor $R$: nothing flows until the transistor's 0.6 V, so these sliders do nothing below about 1.2 and are nearly linear above it.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Rinaldo has no factory patterns; both can be undone.

**Notes.** The note roll: the pattern's bars of 16 steps against keys C0 to C8, as Astolfo's. A click places a note, a drag right lengthens it, a vertical drag changes its key, a right click deletes; the length button sets 1, 2, 4 or 8 bars. A note's velocity, cutoff and balance are kept with it and change nothing: every note sounds alike. Since nothing is stolen, a ninth note sounding at once is not heard ([the assign modes](#the-assign-modes-and-the-spread)).

**Header.** MASTER TUNE, −50 to +50 cents on both oscillators of every voice, $50\,(2p - 1)$, shown in cents, in tune at +0.0 ct, where it starts. It belongs to the module, not to the sound: a preset neither stores nor changes it.

The machine's sections follow, left to right.

| Control | Group | Formula |
|---|---|---|
| Bend | Controller | the BENDER lever $b$, $-1$ to 1 (shown −10.0 to 10.0), back to 0 on release; MIDI pitch bend sets it as $(v - 8192) / 8192$ |
| BENDER VCO | Controller | $b\,p$ octaves on the VCOs switched on: an octave at 10 |
| VCO-1, VCO-2 | Controller | which VCOs the bender moves |
| BENDER VCF, BENDER VCF ON | Controller | $1.004\,b\,p$ octaves on the cutoff while switched on |
| LFO MOD RISE TIME | Controller | the touch pad's rise, $\tau = (3.3\ \text{k}\Omega + 500\ \text{k}\Omega \cdot a(p)) \cdot 2.2\ \mu\text{F}$, shown as $\tau$: 7.3 ms at 0, 172 ms at 5.0, 1.107 s at 10 |
| LFO MOD VCO, LFO MOD VCO ON | Controller | the touch pad's LFO on both VCOs, $0.838\,p$ octaves for the LFO's 5 V |
| LFO MOD VCF, LFO MOD VCF ON | Controller | the touch pad's LFO on the cutoff, $3.305\,p$ octaves for the LFO's 5 V |
| TOUCH PAD | Controller | pressed while held; MIDI CC 1 at 64 or more presses it |
| PORTAMENTO | Controller | an octave in $1\ \text{s} \cdot 2^{-11.23\,(1 - p)}$, shown as that time: 0.42 ms at 0, 20.4 ms at 5.0, 1 s at 10 |
| PORTAMENTO ON | Controller | the portamento on; the portamento pedal defeats it |
| ASSIGN MODE | Controller | SOLO, UNISON, POLY 1, POLY 2 ([below](#the-assign-modes-and-the-spread)) |
| RATE | LFO | $0.05\ \text{Hz} \cdot 800^p$: 0.05 Hz at 0, 1.41 Hz at 5.0, 40 Hz at 10, the sawtooth at twice |
| DELAY TIME | LFO | the LFO silent for 6 % of $T = 4\ \text{ms} \cdot 1000^p$ after the first key, full at $T$, shown as $T$ |
| WAVE FORM | LFO | sine, sawtooth (falling), square, random, ±5 V |
| LFO MOD | VCO modulator | $\tanh(k \lambda / 2 V_T) / \tanh(5 k / 2 V_T) \cdot g(p)$ octaves for the delayed LFO $\lambda$, $k = 1/271$, $R = 5\ \text{k}\Omega$: 0.123, 0.412, 1.000 octave at 2.5, 5.0, 10 |
| ENV MOD | VCO modulator | $3 \tanh(k E / 2 V_T) / \tanh(10 k / 2 V_T) \cdot g(p)$ octaves for ENV-1's $E$ volts with its polarity, $k = 330/180\,330$, $R = 27\ \text{k}\Omega$: 0.394, 1.254, 3.000 octaves at 2.5, 5.0, 10 for 10 V |
| VCO MOD | VCO modulator | VCO-1, BOTH, VCO-2: which VCOs LFO MOD and ENV MOD move |
| PWM | VCO modulator | both pulses high for $w = 0.5 + 0.4922\,g(p)\,s$ of the period, $R = 27\ \text{k}\Omega$, clamped to 0–1 |
| PWM MODE | VCO modulator | $s$: LFO $\lambda / 5\ \text{V}$, MAN 1, ENV-1 $E / 10\ \text{V}$ with its polarity |
| CROSS MOD | VCO-1 | $3 \tanh(k x / 2 V_T) / \tanh(10 k / 2 V_T) \cdot g(p) / g(0.5)$ octaves on VCO-1 for VCO-2's wave $x$ volts, $k = 330/100\,330$, $R = 29\ \text{k}\Omega$: 0.944, 3.000, 7.174 octaves at 2.5, 5.0, 10 for 10 V |
| RANGE | VCO-1 | 16', 8', 4', 2': $o = 0$ to 3 octaves |
| WAVE FORM | VCO-1 | triangle, saw, pulse, square, 0–10 V |
| SYNC | VCO-2 | VCO-2 restarted at VCO-1's reset |
| RANGE | VCO-2 | $s = 0$ to 36 half steps, shown in semitones: in tune with VCO-1 at 0, 12, 24, 36 st (16', 8', 4', 2') |
| FINE TUNE | VCO-2 | $\varphi = 2p - 1$, $50\,\varphi$ cents, shown in cents |
| LOW FREQ | VCO-2 | −3.055 octaves, the key left out: 3.935 Hz at 0 st to 31.48 Hz at 36 st; the noise turns pink |
| WAVE FORM | VCO-2 | sine ±5 V, saw, pulse, noise |
| SOURCE MIX | Source mixer | VCO-1 0, −3.1, −7.8 and −19.0 dB at 0, 2.5, 5.0 and 7.5, off from 8.57; VCO-2 off at 0, −15.4, −7.0, −2.8 and 0 dB at 2.5, 5.0, 7.5 and 10 |
| HPF CUTOFF | HPF | off below 2.05, then linear: 54, 366, 682 and 1000 Hz at 2.5, 5.0, 7.5 and 10, −6 dB an octave |
| CUTOFF | VCF | the corner $499.26\ \text{Hz} \cdot 2^{\,8.966\,(p - 0.4) + K + E + M}$: 8.966 octaves, self-oscillating from 36.8 Hz to 18.5 kHz on C4 ([below](#the-high-pass-and-the-filter)) |
| RES | VCF | the resonance current $233\ \mu\text{A} \cdot g(p)$, $R = 20\ \text{k}\Omega$; the filter rings by itself from 9.0 |
| SLOPE | VCF | −24 dB the four poles, −12 dB the tap after the second |
| ENV MOD | VCF | $E = 6 \tanh(k e / 2 V_T) / \tanh(10 k / 2 V_T) \cdot g(p)$ octaves for the envelope's $e$ volts, $k = 0.003124$, $R = 23\ \text{k}\Omega$: six octaves at 10 for 10 V |
| ENV | VCF | $e$: ENV-1 with its polarity, or ENV-2 |
| LFO MOD | VCF | $M = 3.825 \tanh(k \lambda / 2 V_T) / \tanh(5 k / 2 V_T) \cdot g(p)$ octaves, $k = 1/331$, $R = 11\ \text{k}\Omega$: 1.587 and 3.825 octaves at 5.0 and 10 for the LFO's 5 V |
| KEY FOLLOW | VCF | $K = 2 \tanh(k t / 2 V_T) / \tanh(2 k / 2 V_T) \cdot g(p) / g(0.75)$ octaves for $t = (n - 60) / 12$ volts of the glided key $n$, $k = 0.00686$, $R = 27\ \text{k}\Omega$: an octave an octave at 7.5 around C4 |
| LFO MOD | VCA | 0, 1, 2, 3: the LEVEL line $\max(0, 5\,l - r\,(2.195 - 0.545\,\lambda))$ V, $r = 0$, 0.194, 0.442, 0.830 |
| LEVEL | VCA | $\tanh(k v_L / 2 V_T) / \tanh(5 k / 2 V_T)$ of the LEVEL line's $v_L$ volts, $k = 470/100\,470$: −5.6 dB at 5.0, −11.5 dB at 2.5 |
| ATTACK | ENV-1, ENV-2 | $1.2\ \text{ms} \cdot 5000^p$ to the peak, shown as that time: 1.2 ms to 6 s |
| DECAY, RELEASE | ENV-1, ENV-2 | $1.2\ \text{ms} \cdot 10000^p$ to −60 dB, shown as that time: 1.2 ms to 12 s |
| SUSTAIN | ENV-1, ENV-2 | $10\,p$ V of the 10 V peak |
| KEY FOLLOW | ENV-1, ENV-2 | every time stretched, ×1.818 at C2, ×1.370 at C4, ×1 at C7 and above |
| POLARITY | ENV-1 | +: 0 to +10 V; −: 0 to −10 V, wherever ENV-1 goes |

$a(p) = (k^p - 1)/(k - 1)$ with $k = (1/0.15 - 1)^2$ is an audio-taper pot's share, 15 % at the middle.

A preset stores every control but MASTER TUNE, the bender and the touch pad included. The HOLD pedal (MIDI CC 64) and the portamento pedal (MIDI CC 65) are not controls: they come from MIDI only (below). Channel aftertouch sets nothing.

The track's fader is the volume.

## The oscillators, cross-mod, sync, the mixer, the envelopes and the amplifier

**Pitch.** Each key gives each oscillator a voltage from a 14-bit converter over 0 to 10 V, and both run at 1 V per octave:

$$f = 32.703\ \text{Hz} \cdot 2^{\,V - 1}, \quad V_1 = \min\!\left(\max\!\left(1 + \tfrac{n - 36}{12} + o, 0\right), 10\right) + m, \quad V_2 = \min\!\left(\max\!\left(1 + \tfrac{n - 36}{12} + \tfrac{s}{12}, 0\right), 10\right) + \tfrac{50\,\varphi}{1200} + m$$

for MIDI key $n$ (glided), VCO-1's RANGE $o$ octaves above 16', VCO-2's RANGE $s$ half steps, FINE TUNE's $\varphi$ and $m$ the sum of MASTER TUNE, the tuning's residual (below), the bender and the modulations in octaves. So A4, MIDI 69, is 440 Hz at 8'. The keyboard's five octaves are MIDI 36 to 96, C2 to C7; other keys play too, held by the converter's 0 to 10 V, so the top is 16.7 kHz. The converters are exact: no tracking error and no drift. With LOW FREQ on, VCO-2 leaves out the key and drops 3.055 octaves: 3.935 Hz at 16' to 31.48 Hz at 2', FINE TUNE and the modulations still acting. The oscillators run free: a key changes their pitch, never their phase; each voice's oscillators start at fixed phases, the same in every Rinaldo.

**The waves.** Each oscillator is a saw core, rising from 0 to 10 V and reset at the top. VCO-1's triangle is the saw folded at 5 V, 0 to 10 V; its square and pulse are 10 V while the saw is below the threshold, then 0. VCO-2's sine is $-5 \cos 2\pi\varphi$ over the period's phase $\varphi$, ±5 V, a pure tone; its pulse is VCO-1's alike. So every wave starts its period low or rising: the saw at 0, the triangle at 0 rising, the pulse and the square high, the sine at −5 V. VCO-2's fourth position is the noise, not an oscillator.

**The pulse width.** One PWM serves both pulses: high for $w = 0.5 + 0.4922\,g(p)\,s$ of the period, at PWM $p$ with the source $s$: MAN gives 1, so 50.00 %, 70.57 % and 99.22 % at 0, 5.0 and 10, the last leaving 30 µs at C4; LFO gives the delayed LFO over 5 V, so the width swings around a square; ENV-1 gives its volts over 10 V, with its polarity. VCO-1's square stays at 50 %.

**Sync.** With SYNC on, each reset of VCO-1 restarts VCO-2 at the start of its period, whatever its wave: VCO-2 then repeats at VCO-1's pitch with its own wave inside each period, and sweeping VCO-2's pitch sweeps the harmonics.

**CROSS MOD** sends VCO-2's selected wave into VCO-1's pitch through a transconductance amplifier, its $\tanh$ bending the large swings: 10 V moves VCO-1 0.944 octave at 2.5, three octaves at 5.0 and 7.17 octaves at 10. At audio rates it is frequency modulation, bright and clangorous; from LOW FREQ a slow vibrato or a siren. The waves from 0 to 10 V push VCO-1's mean pitch up, and even the centred sine does through the exponential converter: VCO-2's sine at CROSS MOD 3.0 raises VCO-1's mean by about 114 cents. VCO-1 hears VCO-2's wave one sample late.

**VCO MOD.** ENV MOD sends ENV-1, with its polarity, into the pitch of VCO-1, VCO-2 or both by the VCO MOD switch: three octaves at 10 for ENV-1's 10 V, down with the polarity at −. LFO MOD sends the delayed LFO the same way ([the LFO](#the-lfo-the-performance-controls-and-portamento)).

**The source mixer.** SOURCE MIX sets two currents, one into each oscillator's level amplifier: VCO-1 alone at 0, VCO-1 fading and VCO-2 rising toward VCO-2 alone at 10, an equal mix near the middle (the table above). Each amplifier takes its wave through a divider, 0 to 10 V becoming 0 to 46.8 mV, and its $\tanh$ squeezes a 0–10 V wave's top by 21 %: the saw's and the triangle's distortion at −20.6 dB, the square's levels kept, the sine and the noise, centred, less bent (−35.8 dB). A square alone at full swings 10 V peak to peak at the mixer's output.

**The noise** is one source for the instrument: all eight voices hear the same noise. It is white, with dense peaks near 5 V peak to peak (σ 1.67 V at the wave selector); with LOW FREQ on it turns pink, one pole at 72.3 Hz falling 6 dB an octave, 2.61 V rms. Either is AC coupled at 1.6 Hz and clamped at +10.6 and −5.6 V. VCO-2's WAVE FORM at noise sends it into the mixer and, through CROSS MOD, into VCO-1's pitch.

**The envelopes.** Two a voice, ENV-1 and ENV-2. The attack charges toward 1.5 times the peak and ends at the 10 V peak in ATTACK's time; the decay falls toward SUSTAIN's $10\,p$ V and the release toward 0, each exponentially, reaching −60 dB of its fall in DECAY's or RELEASE's time. A new note attacks from where the envelope stands; a gate's fall goes to the release from any stage. ENV-1's POLARITY at − turns it into 0 to −10 V for everything it drives: the pitch, the pulse width and the cutoff. ENV-2 drives the amplifier, and the cutoff when chosen.

**KEY FOLLOW** (each envelope its own) stretches every time of the envelope by the key: ×1.818 at C2, ×1.370 at C4 and ×1 at C7 and above, the times shortening as the key rises. The key is the glided key.

**The amplifier.** Its gain is ENV-2's current over its current at 10 V, through the same kind of transistor as the sliders' ($R = 79.5\ \text{k}\Omega$, on the envelope's volts): −6.7 dB at SUSTAIN 5.0, −17.0 dB at 2.0, −28.5 dB at 1.0, −79.7 dB at 0.5, silent below about 0.6. So a low sustain is silent, and a release fades out before its envelope reaches 0. LEVEL, through the LEVEL line, scales it ([the table](#the-panel)), and the amplifier's input $\tanh$ bends loud signals. Full scale is 5 V at the amplifier's output: one voice's square through the open filter swings about 3 V peak to peak there, 1.43 V rms. Once a voice is released and ENV-2 below 1 mV, its output is exactly 0.

## The high pass and the filter

**The high pass.** The mix's DC is removed, then a one-pole high pass, −6 dB an octave: off at HPF CUTOFF 0 to 2.05, the mix passing unchanged, then its corner rises linearly to 54, 366, 682 and 1000 Hz at 2.5, 5.0, 7.5 and 10 (at 100 Hz −1.1, −11.6, −16.8 and −20.0 dB). It is a transconductance amplifier integrating into a capacitor, so a loud edge bends a little.

**The cutoff.** The filter's four stages sit at

$$f_c = 499.26\ \text{Hz} \cdot 2^{\,8.966\,(p - 0.4) + K + E + M + B + P}$$

for CUTOFF $p$, KEY FOLLOW's $K$, ENV MOD's $E$, LFO MOD's $M$, the bender's $B = 1.004\,b\,p_B$ and the touch pad's $P$, all in octaves (the table). CUTOFF spans 8.966 octaves: with RES full the filter rings at 36.8 Hz at 0, 442 Hz at 4.0 and 18.5 kHz at 10 on C4, 0.886 times the corner. KEY FOLLOW turns around C4: at 7.5 the cutoff follows the key an octave an octave, two octaves from C4 to C6, 141 % at 10; the amplifier's $\tanh$ bends the top keys, +2.917 octaves at C7 for 7.5. ENV MOD sweeps six octaves at 10 for the envelope's 10 V, 2.50 octaves at 5.0, down with ENV-1 at −; at full the envelope's 5 V gives 3.26 octaves. The corner stops at 0.3 times the filter's rate of four times the sample rate, 52.9 kHz at 44.1 kHz, which CUTOFF 10 with ENV MOD reaches: an envelope cannot open it further.

**Resonance.** The filter's output comes back to its first stage through a second amplifier, whose current RES sets, with a little of the input added. The resonance raises a peak at the cutoff and thins the pass band: from −6.9 dB at RES 0 to −14.2 dB at 5.0 and −17.3 dB at 9.0. From RES 9.0 the filter oscillates by itself, a sine at 0.886 times the corner; below, silence in gives silence out.

**SLOPE.** At −24 dB the output is the fourth stage; at −12 dB it is the second, a two-pole tap of the same four-pole loop: brighter, with the same resonance onset and pitch, and its peak louder, the self-oscillation 9.4 V peak to peak against 4.95 V, 5.6 dB louder. A 1 kHz corner at RES 0, at 0.1, 0.5, 1, 2 and 4 times it:

| | 0.1 × | 0.5 × | 1 × | 2 × | 4 × |
|---|---|---|---|---|---|
| −24 dB, RES 0 | −7.0 dB | −10.7 dB | −18.9 dB | −34.8 dB | −56.1 dB |
| −24 dB, RES 5.0 | −14.1 dB | −11.4 dB | −11.5 dB | −32.8 dB | −54.3 dB |
| −12 dB, RES 0 | −7.0 dB | −8.8 dB | −12.9 dB | −20.8 dB | −31.5 dB |
| −12 dB, RES 5.0 | −14.0 dB | −9.5 dB | −5.5 dB | −18.8 dB | −29.7 dB |

## The LFO, the performance controls and portamento

**The LFO.** One for the instrument, free running: a triangle at $0.05\ \text{Hz} \cdot 800^p$, 0.05 Hz at RATE 0, 1.41 Hz at 5.0, 40 Hz at 10; no key restarts it. WAVE FORM picks a wave, each ±5 V: the sine, the triangle rounded by two diodes (its third harmonic −33.8 dB, no even ones); the sawtooth, falling, at twice RATE; the square, low while the triangle rises; random, a new Gaussian value of σ 1.67 V clipped at ±5 V each period. The waves' steps are not smoothed, so the square clicks on the amplifier, as the machine's.

**DELAY TIME.** A key pressed with no key held restarts the delay: the LFO stays silent for 6 % of $T = 4\ \text{ms} \cdot 1000^p$, then rises almost linearly to full at $T$: at DELAY TIME 10 1 % at 0.28 s, half at 2.14 s and full at 4.0 s; at 5.0 full at 127 ms. A release does not close it, and the LFO is silent before the first key. The delayed LFO $\lambda$ drives VCO MOD's LFO MOD, the VCF's LFO MOD, the VCA's LFO MOD and the pulse width's LFO.

**VCO and VCF LFO MOD.** The delayed LFO into the pitch, ±1 octave at 10 on the VCOs VCO MOD picks; into the cutoff, ±3.83 octaves at 10.

**VCA LFO MOD** lowers the LEVEL line by an offset and lets the LFO move it, three depths:

| LEVEL 10, the LFO at | −5 V | 0 | +5 V |
|---|---|---|---|
| 1 | −1.7 dB | −0.7 dB | +0.2 dB |
| 2 | −4.6 dB | −1.7 dB | +0.3 dB |
| 3 | −14.2 dB | −3.6 dB | +0.6 dB |

So the level drops as soon as the switch leaves 0, and the LFO's top lifts it a little above LEVEL's.

**The touch pad.** A second path takes the LFO before its delay to both VCOs (LFO MOD VCO, $0.838\,p$ octaves for the LFO's 5 V) and to the cutoff (LFO MOD VCF, $3.305\,p$ octaves), each with its switch. It comes in only while the touch pad is pressed (TOUCH PAD, or MIDI CC 1 at 64 or more), rising as $1 - e^{-t/\tau}$ over RISE TIME's $\tau$: 7.3 ms at 0, at once; 172 ms at 5.0, 95 % in 0.52 s; 1.107 s at 10, 95 % in 3.3 s. Released, it stops within about 1 ms.

**The bender** (Bend, or MIDI pitch bend) moves the VCOs switched on by $b\,p$ octaves at BENDER VCO $p$, an octave either way at 10, and the cutoff by $1.004\,b\,p$ octaves at BENDER VCF with its switch on. Bending VCO-2 alone with SYNC on sweeps its harmonics.

**Portamento.** With PORTAMENTO ON, each voice slides from its own last key to its new one at a constant rate, linear in pitch: an octave in $1\ \text{s} \cdot 2^{-11.23\,(1 - p)}$, 0.42 ms at 0, nearly instantaneous, 20.4 ms at 5.0, 311 ms at 8.5, 1 s at 10, so five octaves take 5 s. A wider leap takes proportionally longer. A voice's first note does not slide. Holding the portamento pedal (MIDI CC 65 at 64 or more) defeats it. Both KEY FOLLOWs, the envelopes' and the filter's, follow the glided key. A voice that falls silent mid-slide stays at its glided pitch until its next note.

## The assign modes and the spread

**POLY 1.** First note priority: a key takes a free voice, one whose key is up, in its release or silent. A free voice whose last key is the key pressed takes it again; otherwise the free voice played earliest, voices A to H at first, in the order originally played. With eight keys held a new key does not sound, and does not sound later when a voice frees: nothing is stolen. A key held and struck again takes no second voice.

**POLY 2.** POLY 1's order, and every key that takes a voice cuts the release of every other free voice that has sounded: both its envelopes fall at RELEASE 0's 1.2 ms until its next note, so only the last note or chord played rings out, as a piano's dampers. A voice whose key is held keeps sounding, so a chord's notes do not cut each other; nor are voices the HOLD pedal sustains cut.

**UNISON.** The held keys share the eight voices: all eight on one key, four each for two, and so on, with $k$ keys each has $8 \operatorname{div} k$ and the earliest $8 \bmod k$ one more (3, 3, 2 for three keys), up to one voice each for eight keys; a ninth key does not sound. A new key takes free voices first, its own former voices first, then in the order played, up to its share, then voices from the keys above their share, the latest key's latest voices first; each moved voice restarts its envelopes from where they stand, and with portamento slides from its own last key. A released key's voices go to their release and stay its until a new key takes them. The level stays near one key's: against one key, two keys give −1.5 dB and four 0.0 dB; in POLY 1 two keys are −7.1 dB and four −4.5 dB against it.

**SOLO.** Voice A alone, the lowest held key sounding. The envelopes start when a key goes down with none held and release when all are up: a key struck while another is held moves the pitch without restarting them, and releasing the lowest key falls back to the lowest still held. A trill, one key held and another alternated, sounds when the alternated key is the lower.

**ASSIGN MODE** changed releases every voice. Play and Stop release every key, the HOLD pedal's too.

**The HOLD pedal** (MIDI CC 64 at 64 or more), in every mode: the notes played keep their gates up, at their sustain level, until the pedal is up; in SOLO voice A's gate stays up on its last key. While it is down, a key takes its own last voice first, sustained or free, then a free voice, then the sustained voice played earliest, its envelopes restarting.

**The voices' spread.** The machine tuned each of its sixteen oscillators through its 14-bit converter, 0.6 mV a step, so each key of each oscillator is off by that step's rounding: within ±0.370 cent, 0.204 cent rms, different for each key and oscillator. Rinaldo keeps that: each oscillator has a fixed error, corrected to the converter's step as the machine's tuning leaves it. At C4 8', VCO-1 / VCO-2 in cents: A +0.043 / −0.248, B −0.088 / +0.335, C −0.205 / −0.025, D +0.181 / −0.123, E +0.001 / −0.253, F −0.017 / −0.011, G −0.153 / +0.344, H +0.268 / −0.012. A slide moves from one key's tuned value to the next. These and the start phases are the same in every Rinaldo and every render, so chords and UNISON beat slowly: the widest pair, 0.598 cent apart, beats every 22.1 s at 131 Hz and every 5.5 s at 523 Hz. UNISON on one key gives 2.669 V rms against 2.593 V all in tune and 0.849 V for one voice.

## How it works

The voice is solved from its circuit, part by part, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

The oscillators are saw cores; the triangle is the saw folded, the pulse and the square compare it with a threshold, the sine is exact. The saw's and the pulses' jumps, the triangle's corners and sync's restarts, the sine's jump, slope and curvature included, are corrected by band-limited steps and ramps (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"), each placed at its exact time within its sample. Their aliases stay below −80 dB from 32.7 Hz to 8.37 kHz. See [band-limited steps](page:theory/band-limited-steps).

The transistors that turn a slider's voltage into a current are solved from the diode law against their base resistors, and every transconductance amplifier is a $\tanh$ of its input. Each envelope charges and discharges one capacitor toward a target, a one-pole each segment.

The high pass is a transconductance amplifier integrating into a capacitor, one unknown solved each sample by Newton's method. The filter is four transconductance stages, each $C\,\dot v_k = -I_c \tanh(u_k / 2V_T)$ with $u_k$ the node before it, and the resonance amplifier's current $I_r \tanh\big((0.000845\,v_{in} - 0.01478\,v_4) / 2V_T\big)$ into the first node. Every capacitor is integrated by the trapezoidal rule prewarped at the corner (Zavalishin 2012, "The Art of VA Filter Design"), and the filter's four unknowns are solved each sample by Newton's method from the sample before, the Jacobian bidiagonal plus the resonance loop's corner, by back-substitution. Each voice's waves are band-limited to 20 kHz, then the mixer's amplifiers, the high pass, the filter and the amplifier run at four times the sample rate and are filtered back down. See [oversampling](page:theory/oversampling).

The LFO, its delay, the touch pad and the bender run once a sample for the instrument, the sine's diodes solved by Newton's method from the sample before; each voice adds their octaves to its pitch and cutoff and slides its key.

The circuit's values come from its service notes (second edition) and its owner's manual.
