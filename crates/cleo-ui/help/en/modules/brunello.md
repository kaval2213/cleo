# Brunello

Brunello is a monophonic synthesizer whose voice is a model of an analog circuit of 1982, part by part. One oscillator gives a saw and a pulse of variable width; a square one or two octaves down and a dark noise join them in a mixer, which feeds a four-stage ladder low-pass filter with a resonance loop of transistors and diodes, then an amplifier, under one envelope and one LFO. It plays the notes of its pattern's 16 steps, or MIDI notes. The output is mono on both channels and is not clipped.

## The panel

Every slider and knob is a position $p$ from 0 to 1, shown 0.0 to 10.0 where its value has no unit of its own. Several parts are audio-taper pots, whose share of the resistance from the low end is

$$a(p) = \frac{k^p - 1}{k - 1}, \quad k = \left(\frac{1}{0.15} - 1\right)^2,$$

15 % at the middle; others feed a resistor straight from their wiper, which loads them, so their wiper gives

$$L(p, R) = \frac{p}{1 + 100\ \text{k}\Omega \cdot p\,(1 - p) / R}$$

for a 100 kΩ pot into the resistor $R$. The sliders move continuously.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Brunello has no factory patterns; both can be undone.

**Notes.** The step roll: 16 steps against the pattern's 37 notes, three octaves.

- Edit: a click on an empty cell places a note, a vertical drag on a note changes its pitch, a right click or a right drag deletes notes, Shift+click shows the pattern in the piano roll.
- Link: drag from a note to the next note after it to link them; drag again to remove the link. A linked note sounds with the gate held, legato; a link to the same note is a tie. A link shows as an elbow line.
- A note's velocity is kept with it and changes nothing: every note sounds alike.

The octave switch beside it sets where the pattern's three octaves lie, from C0–C3 to C3–C6. The switch is part of the pattern: each pattern keeps its own, and it has no MIDI learn and no undo.

**Header.** TUNE, $\pm 50$ cents on the oscillator, 0 at the middle. It belongs to the module, not to the sound: a preset neither stores nor changes it.

The machine's sections follow, left to right.

| Control | Group | Formula |
|---|---|---|
| Bend | Controller | the lever $b$, $-1$ to 1, back to 0 on release; MIDI pitch bend sets it as $(v - 8192) / 8192$ |
| MOD | Controller | while held, the LFO's triangle at LFO MOD's depth (below); MIDI CC 1 at 64 or more holds it |
| VCO | Controller | $1200\,b\,L(p, 250\ \text{k}\Omega)$ cents: 279, 546, 837 and 1200 cents at $p$ 0.25, 0.5, 0.75 and 1 with the lever at its end |
| VCF | Controller | $1.5\,b\,L(p, 100\ \text{k}\Omega)$ octaves on the cutoff: 0.316, 0.600 and 1.500 at $p$ 0.25, 0.5 and 1 |
| LFO MOD | Controller | with MOD held, $\frac{2}{3} v_6$ octaves on the pitch and $0.682\,v_6$ on the cutoff, $v_6 = L(a(p), 89.2\ \text{k}\Omega) \cdot v_2$: $\pm 379$ cents and $\pm 0.323$ octaves at 0.5, $\pm 2891$ cents and $\pm 2.46$ octaves at 1 |
| PORTAMENTO, Mode | Controller | the glide's time constant $2\ \text{M}\Omega \cdot a(p) \cdot 0.33\ \mu\text{F}$, 0 to 660 ms; ON, AUTO, OFF (below) |
| TRANSPOSE | Controller | L, M, H: the key $n - 12$, $n$ or $n + 12$, before the oscillator and KYBD |
| RATE | Modulator | $0.1\ \text{Hz} \cdot 300^{p}$: 0.1, 1.73 and 30 Hz at $p$ 0, 0.5 and 1 |
| WAVEFORM | Modulator | TRIANGLE, SQUARE, RANDOM, NOISE: the modulator $l$, $-1$ to 1 |
| MOD | VCO | $\frac{2}{3} \cdot 2.5\ \text{V} \cdot L(a(p), 150\ \text{k}\Omega)\,l$ octaves: $\pm 86$, 277, 692 and 2000 cents at $p$ 0.25, 0.5, 0.75 and 1 |
| RANGE | VCO | 16', 8', 4', 2': $o = -1, 0, 1, 2$ octaves |
| PULSE WIDTH, PWM mode | VCO | the pulse high for $0.5\,(1 - x)$ of the period, $x = p\,(1 + l)/2$ in LFO, $p$ in MAN, $p\,e$ in ENV |
| PULSE, SAW, SUB, NOISE | Source mixer | each source's level into the mixer, linear |
| SUB mode | Source mixer | 1 OCT, 2 OCT, 2 OCT PULSE (below) |
| FREQ, ENV, MOD, KYBD | VCF | the cutoff formula under [the filter](#the-filter) |
| RES | VCF | the resonance loop's gain; the filter rings by itself from 0.784 |
| Mode | VCA | ENV: the amplifier follows the envelope; GATE: it follows the gate, a step on and off |
| A, D, S, R | ENV | A, D and R: the time constant $\tau = (R_s + 1\ \text{M}\Omega \cdot a(p)) \cdot 10\ \mu\text{F}$; S: $p$ of the peak |
| Trigger | ENV | GATE+TRIG, GATE, LFO: when the attack restarts and which held key sounds (below) |

**The bender.** The lever's two ranges add: at VCO full its ends move the pitch by $\pm 1200$ cents, an octave either way; at VCF full they move the cutoff by $\pm 1.5$ octaves.

**MOD.** Holding MOD charges a capacitor that opens a transistor pair to the LFO's triangle, whatever WAVEFORM chooses: nothing for the first 21 ms, half the depth at 347 ms, 90 % at 1.10 s, so the vibrato fades in over about a second. The pair rounds the triangle's peaks, its third harmonic at −28.0 dB against a pure triangle's −19.1 dB. The triangle at full, $v_2$, reaches 3.61 V. Releasing MOD empties the capacitor in 0.14 ms: the modulation stops at once, where it stands. LFO MOD scales it, onto the pitch and the cutoff together, in phase.

**TRANSPOSE** moves KYBD with the pitch: at H the cutoff follows the key an octave up as well. It is read at every sample, so it moves a held note, gliding when the portamento is on.

The track's fader is the volume.

## The oscillator, the LFO, the envelope and the amplifier

**Pitch.** The oscillator runs at 1 V per octave:

$$f = 440\ \text{Hz} \cdot 2^{(n - 69)/12 + o + c/1200}$$

for MIDI key $n$, RANGE's $o$ and $c$ the sum of TUNE, the bender, VCO MOD and LFO MOD in cents. Its converter is exact: no tracking error and no drift. The keys span F1 to C9.

**The saw** rises from 0 to 10 V and falls back at the end of each period. **The pulse** is high from the saw's fall for $0.5\,(1 - x)$ of the period: 50 % at $x = 0$, 25 % at 0.5, none at 1, where it falls silent. In LFO mode its width follows the modulator around half of PULSE WIDTH's depth; in ENV mode it follows the envelope $e$. **The sub** comes from two flip-flops clocked by the saw's falls: 1 OCT a square an octave down, 2 OCT a square two octaves down, 2 OCT PULSE high for one period in four, two octaves down; each in phase with the saw. **The noise** is dark: −3 dB at 634 Hz, falling 12 dB per octave above 3 kHz; at full it is as loud as the full saw.

**The mixer.** The four sliders feed the filter's input node as currents through resistors. At A3 with each source alone at full, the node takes the saw at 24.7 µA, the pulse at 25.9 µA and each sub at 21.5 µA peak to peak, the noise at 6.14 µA rms; a capacitor after them cuts below 0.18 Hz.

**The LFO** is a triangle and a square at RATE's frequency. RANDOM takes a new uniform value at each rise of the square and holds it for a cycle; NOISE is the noise source, at the triangle's level. In the LFO trigger mode each new key restarts the LFO, its triangle at its rising zero.

**The envelope** is one capacitor of 10 µF charged and discharged through the A, D and R pots in series with 150, 220 and 270 Ω. The attack charges toward 3.03 times the peak and ends at the peak, so it takes 0.4 $\tau$: 0.59 ms at A 0, 601 ms at 0.5, 4.0 s at 1. The decay falls toward SUSTAIN and the release toward 0, exponentially with their $\tau$, 2.2 ms and 2.7 ms at 0 and 10 s at 1. A trigger restarts the attack from where the envelope stands.

**Trigger modes.**

- GATE+TRIG: every new note restarts the attack, legato or not; of the held keys the last sounds.
- GATE: the attack starts only when the gate rises, so a legato note does not restart it; of the held keys the lowest sounds.
- LFO: the attack starts with the gate and again at each rise of the LFO's square while the gate is held; of the held keys the lowest sounds.

Releasing the sounding key falls back to the held key the same rule picks.

**The amplifier** follows the envelope (ENV) or the gate (GATE); in GATE mode it steps, with the click the circuit has. Its input's $\tanh$ bends loud signals slightly, inside the filter's block.

**Portamento.** The key glides through one RC stage before the oscillator, so the glide is linear in pitch: $\tau = 2\ \text{M}\Omega \cdot a(p) \cdot 0.33\ \mu\text{F}$, 99 ms at 0.5 and 660 ms at full; an octave lands within one cent after $7.1\,\tau$, 4.68 s at full. ON glides into every note, AUTO only into a linked step or a MIDI note played while a key is held, OFF never: the pitch jumps.

Once a note is released and silent, the output is exactly 0.

## The filter

**The cutoff.** The four stages' corner is

$$f_c = 10\ \text{Hz} \cdot 2^{\,150\ \text{k}\Omega \left(\frac{15\ \text{V} \cdot L(p_F, 200\ \text{k}\Omega)}{200\ \text{k}\Omega} + \frac{7.5\ \text{V} \cdot L(p_E, 100\ \text{k}\Omega)\,e + 2.5\ \text{V} \cdot L(a(p_M), 100\ \text{k}\Omega)\,l}{100\ \text{k}\Omega}\right) + p_K (n - 36)/12}$$

with FREQ $p_F$, ENV $p_E$ with the envelope $e$, MOD $p_M$ with the modulator $l$, KYBD $p_K$ and MIDI key $n$ (glided, with TRANSPOSE), plus the bender's and LFO MOD's octaves of [the panel](#the-panel). So FREQ gives 10 Hz at 0, 320 Hz at 0.5 and 24.4 kHz at 1; ENV at full sweeps 11.25 octaves; MOD at full swings $\pm 3.75$ octaves; KYBD at full moves the cutoff one octave per octave around C2. The corner stops at 0.3 times the circuit's rate, 52.9 kHz at 44.1 kHz.

**Resonance.** The filter's output returns to its input through a transistor stage, whose gain RES sets, and two diodes that clip it. The loop thins the pass band as RES rises; the amplifier's input, which also hears the loop, makes up part of it:

| RES | 0.3 | 0.5 | 0.7 | 0.75 |
|---|---|---|---|---|
| pass band at the filter | −3.8 dB | −10.7 dB | −13.1 dB | −13.6 dB |
| at the amplifier | −3.0 dB | −7.4 dB | −8.7 dB | −8.9 dB |

From RES 0.784 the filter oscillates by itself, at 0.985 times the corner, its level held by the diodes. At low RES a large negative swing cuts the transistor off, so the feedback acts on half the wave, as in the circuit.

## How it works

The voice is solved from its circuit, part by part, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

The saw, the pulse and the sub are naive waveforms whose jumps are corrected by band-limited steps (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"), each edge placed within its sample. Their aliases stay below −80 dB up to C9. See [band-limited steps](page:theory/band-limited-steps).

The filter is four transconductance stages, each $C\,\dot v_k = -I_c \tanh(u_k / 2V_T)$ with $u_k$ the node before it. The resonance transistor follows Shockley's law against its emitter resistor and the two diodes theirs, each as a table; the coupling capacitor between them is a state. Every capacitor is integrated by the trapezoidal rule prewarped at the corner (Zavalishin 2012, "The Art of VA Filter Design"), and the four unknowns are solved each sample by Newton's method from the sample before, in one to three iterations, the loop entering the Jacobian at its corner. The mix is band-limited to 20 kHz, then the filter and the amplifier's $\tanh$ run at four times the sample rate and are filtered back down. See [oversampling](page:theory/oversampling).

The circuit's values come from its service notes (first edition, 1 November 1982) and its owner's manual.
