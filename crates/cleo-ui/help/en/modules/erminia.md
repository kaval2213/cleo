# Erminia

Erminia is a 6-voice polyphonic synthesizer whose voice and chorus are a model of an analog circuit of 1983, part by part. One master clock is divided for each voice into a saw, a pulse of variable width and a square an octave down; they are mixed by resistors with one noise source and pass through a four-stage ladder low-pass filter with its resonance, then an amplifier, under an envelope a voice and one delayed LFO. The voices' sum passes a high pass, a level control and a stereo chorus of two bucket brigades. It plays the notes of its pattern, of 1 to 8 bars, or MIDI notes. The output is stereo and is not clipped.

## The panel

Every slider and knob is a position $p$ from 0 to 1, shown 0.0 to 10.0 where its value has no unit of its own. The sliders move continuously.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Erminia has no factory patterns; both can be undone.

**Notes.** The note roll: the pattern's bars of 16 steps against keys C0 to C8, as Astolfo's. A click places a note, a drag right lengthens it, a vertical drag changes its key, a right click deletes; the length button sets 1, 2, 4 or 8 bars. A note's velocity, cutoff and balance are kept with it and change nothing: every note sounds alike.

**Header.** TUNE, $\pm 50$ cents on the master clock, 0 at the middle. It belongs to the module, not to the sound: a preset neither stores nor changes it.

The machine's sections follow, left to right.

| Control | Group | Formula |
|---|---|---|
| Bend | Controller | the lever $b$, $-1$ to 1, back to 0 on release; MIDI pitch bend sets it as $(v - 8192) / 8192$ |
| BEND SENS DCO | Controller | $700\,b\,w$ cents on the master clock, $w$ the knob's audio taper under its load: 0, 30.5, 99.5, 254.4 and 700 cents at $p$ 0, 0.25, 0.5, 0.75 and 1 with the lever at its end |
| BEND SENS VCF | Controller | $5.51\,b\,p$ octaves in the cutoff's exponent |
| OCTAVE TRANSPOSE | Controller | the key $n - 12$, $n$ or $n + 12$ before the divider and KYBD, read as a voice starts |
| LFO TRIG | Controller | in MAN, the LFO's trigger while held (below) |
| RATE | LFO | $0.3\ \text{Hz} \cdot (20 / 0.3)^{p}$, 0.3 to 20 Hz |
| DELAY TIME | LFO | the delay's ramp, $3\ \text{s} \cdot p$: silent for $13/19$ of it, then opening linearly |
| TRIG MODE | LFO | AUTO: the first key after none restarts the delay; MAN: LFO TRIG does |
| RANGE | DCO | 16', 8', 4': $r = \frac{1}{2}, 1, 2$ in the divider $N$ |
| LFO | DCO | $300\,p$ cents of the delayed LFO on the master clock |
| PWM, PWM mode | DCO | the pulse high for $0.5 + 0.45\,x$ of the period, $x = p\,(1 + l)/2$ in LFO, $p$ in MAN, $p\,e$ in ENV |
| Pulse, Saw, Sub | DCO | each source into the mixer on or off |
| SUB | DCO | the square's swing, $12\,p$ V |
| NOISE | DCO | the noise, $5\,p$ V peak to peak |
| FREQ | HPF | 0 flat; 1, 2, 3 a first-order high pass at 249, 548, 1166 Hz |
| FREQ, ENV, Polarity, LFO, KYBD | VCF | the cutoff formula under [the filter](#the-filter-and-the-high-pass) |
| RES | VCF | the resonance current $228.2\ \mu\text{A} \cdot p$; the filter rings by itself from 0.901 |
| Mode | VCA | ENV: the amplifier follows the envelope; GATE: it follows the key, on and off in 2.7 ms |
| LEVEL | VCA | the gain $10^{(-30 + 36 p)/20}$: −30 dB at 0, 0 dB at 0.833, +6 dB at 1 |
| A, D, S, R | ENV | A: $1\ \text{ms} \cdot 3000^{p}$ to the peak; D and R: $2\ \text{ms} \cdot 6000^{p}$ to −60 dB; S: $p$ of the peak |
| I, II | Chorus | both off: no chorus; I, II, or both for I+II (below under [the chorus](#the-chorus)) |

The bender's two ranges add: at BEND SENS DCO full the lever's ends move the pitch by $\pm 700$ cents, a fifth either way; at BEND SENS VCF full they move the cutoff by $\pm 5.51$ octaves.

**LFO TRIG.** In MAN, pressing LFO TRIG starts the LFO's delay ramp from the press: with DELAY TIME 0.5 the LFO stays silent for 1.03 s and is full 1.5 s after the press. Releasing it silences the LFO at once. In AUTO it does nothing.

The track's fader is the volume.

## The oscillators, the LFO, the envelope and the amplifier

**Pitch.** One master clock of $F = 1\,902\,810$ Hz serves all six voices; each voice divides it by an integer for its key:

$$f = \frac{F \cdot 2^{c/1200}}{N}, \quad N = \operatorname{round}\!\left(\frac{F}{440\ \text{Hz} \cdot 2^{(n - 69)/12} \cdot r}\right)$$

for MIDI key $n$, the range $r$ and $c$ the sum of TUNE, the bender and the LFO in cents. Rounding the divider is the machine's own tuning error: at most 0.78 cents from C2 to C7 at 8', 1.66 cents at C7 at 4'. Since the LFO and the bender move the one clock, they move every voice alike.

**The saw** falls from 0 V to −12 V at every pitch and is reset at each period of the divider. **The pulse** is a comparator between the saw and the PWM voltage: high for $0.5 + 0.45\,x$ of the period, 50 % at $x = 0$, 72.5 % at 0.5, 95 % at 1. In LFO mode the width follows the delayed LFO $l$ around half of PWM's depth; in ENV mode it follows the voice's own envelope $e$. **The sub** is a square of exactly 50 % an octave down, in phase with the saw's reset. **The noise** is white, one source for all voices.

**The mixer.** The sources meet at one node through resistors; the pulse and the sub pass through diodes, so the node's load changes with them, a slight cross-modulation that is kept. At A3 with each source alone at full, the node carries the saw at 0.721 V, the pulse at 0.653 V, the sub at 1.128 V and the noise at 0.550 V peak to peak, and a capacitor after it cuts below 1.5 Hz.

**The LFO** is a triangle at RATE's frequency, one for all voices. Its delay ramp runs for $3\ \text{s} \cdot p$ at DELAY TIME $p$: the LFO is silent for the first $13/19$ of the ramp and opens linearly to full at its end, so at DELAY TIME full it is silent for 2.05 s and full at 3.0 s. A release does not close it; the next first key restarts it.

**The envelope.** One a voice. The attack charges toward 1.5 times the peak and ends at the peak; the decay falls toward SUSTAIN and the release toward 0, both exponentially. A new note restarts the attack from where the envelope stands.

**The amplifier** is a transconductance amplifier whose control current follows the envelope (ENV) or the key's gate (GATE) through a 1.2 ms time constant. Its input's $\tanh$ bends loud signals gently, about 5 % at the open saw's peaks.

**Voices.** A new note takes the next of the six voices after the last one assigned that is not held, so release tails ring on. With all six held, the voice that started first is taken, faded out over 1 ms. Once a voice is released and silent, its output is exactly 0.

## The filter and the high pass

**The cutoff.** The four stages' corner is

$$f_c = 276.60\ \text{Hz} \cdot 2^{\,17.2\,(p_F - 0.3) + p_K (n - 60)/12 \pm 12.08\,p_E\,e + 3.32\,p_L\,l + 5.51\,p_B\,b}$$

with FREQ $p_F$, KYBD $p_K$ and MIDI key $n$, ENV $p_E$ with the voice's envelope $e$ and the Polarity's sign, the VCF's LFO $p_L$ with the delayed LFO $l$, and BEND SENS VCF $p_B$ with the lever $b$. So FREQ spans 17.2 octaves, from 7.7 Hz at 0; KYBD at full moves the cutoff one octave per octave around C4; ENV at full sweeps 12.08 octaves either way; the LFO at full swings $\pm 3.32$ octaves. The corner stops at 52.9 kHz, which FREQ reaches at 7.4. At FREQ 3 with RES full the filter rings at 248 Hz.

**Resonance.** The filter's output comes back to its input through a second amplifier, whose current RES sets. The resonance raises a peak at the cutoff and thins the pass band: the gain below the cutoff falls from +16.6 dB at RES 0 to +11.0 dB at 0.5 and +9.6 dB at 0.9, 7 dB in all. From RES 0.901 the filter oscillates by itself, at about 0.9 times the corner.

**The high pass** follows the voices' sum, before the level and the chorus: position 0 is flat, positions 1, 2 and 3 are first-order high passes at 249, 548 and 1166 Hz, 6 dB per octave.

## The chorus

Two bucket-brigade delay lines, each between its own input and output filters, are swept by one triangle LFO, the right one's inverted, so the two outputs sweep in antiphase. Each output is the direct signal $x$ and its delayed one $w$:

$$\text{left} = 2.128\,x + 2.564\,w_1, \quad \text{right} = 2.128\,x + 2.564\,w_2.$$

| Mode | LFO | delay | pitch swing |
|---|---|---|---|
| I | 0.513 Hz | 1.66 to 5.35 ms | $\pm 6.5$ cents |
| II | 0.863 Hz | 1.66 to 5.35 ms | $\pm 11.0$ cents |
| I+II | 9.75 Hz | 3.35 to 3.66 ms | $\pm 21.0$ cents |

I is a slow sweep, II a faster one of the same depth, I+II a fast shallow vibrato whose triangle is rounded to a near sine. The two delays always sum to 7.01 ms. With both buttons off, both outputs are the direct signal, $2.128\,x$; turning the chorus off fades the delayed paths out over 22 ms, to 1 % in 101 ms. The LFO keeps its phase through a change of mode. The delay lines are clean: they add no noise and do not clip, even at LEVEL +6 dB. At the longest delay their clock is 23.9 kHz, and its sampling leaves aliases on high notes, as the circuit's does.

## How it works

The voice is solved from its circuit, part by part, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

The saw, the pulse and the sub are naive waveforms whose jumps are corrected by band-limited steps (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"), each edge placed within its sample, also when the pulse's low part falls between two samples. Their aliases stay below −80 dB up to C7 at 4'. See [band-limited steps](page:theory/band-limited-steps).

The filter is four transconductance stages, each $C\,\dot v_k = -I_c \tanh(u_k / 2V_T)$ with $u_k$ the node before it, and the resonance amplifier's current $I_r = I_{res} \tanh\big((0.0309\,v_{in} - 0.0148\,v_4) / 2V_T\big)$ into the first node. Every capacitor is integrated by the trapezoidal rule prewarped at the corner (Zavalishin 2012, "The Art of VA Filter Design"), and the four unknowns are solved each sample by Newton's method from the sample before: the Jacobian is bidiagonal plus the resonance loop's corner, solved by back-substitution in one to three iterations. Each voice's mix is band-limited to 20 kHz, then the filter and the amplifier's $\tanh$ run at four times the sample rate and are filtered back down. See [oversampling](page:theory/oversampling).

The chorus follows Holters and Parker's model of this very board (2018, "A Combined Model for a Bucket Brigade Device and its Input and Output Filters", DAFx-18): each fifth-order filter is a sum of complex one-pole filters run at the sample rate, read at each clock edge of the delay line by its exact fractional time, so the machine's own filters do the resampling between the sample rate and the delay line's clock. The delays and the chorus LFO's rates are Andy Harman's measurements of the machine (2015).

The circuit's values come from its service notes (first edition, 10 April 1983).
