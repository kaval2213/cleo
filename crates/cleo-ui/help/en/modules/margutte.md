# Margutte

Margutte is a monophonic bass line synthesizer whose voice is a model of an analog circuit of 1982, part by part: a saw, or a square that a transistor shapes from it, through a diode ladder low-pass filter and an amplifier, driven by two envelope circuits, with an accent and a slide. It plays the notes of its pattern's 16 steps, or MIDI notes. A step may be accented, which makes it louder and opens the filter further, and may slide, which glides into its note with the gate held. The output is mono on both channels and is not clipped.

## The panel

Every knob is a position $p$ from 0 to 1, which the circuit reads through its part's taper. The audio taper of Cutoff, Env mod and Decay gives the share of the part's resistance from its low end as

$$A(p) = \frac{k^p - 1}{k - 1}, \quad k = \left(\frac{1}{0.15} - 1\right)^2,$$

15 % at the middle; Tuning, Resonance and Accent are linear.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Margutte has no factory patterns; both can be undone.

**Notes.** The step roll: 16 steps against the pattern's 37 notes, three octaves.

- Edit: a click on an empty cell places a note, a vertical drag on a note changes its pitch, a right click or a right drag deletes notes, Shift+click shows the pattern in the piano roll.
- Link: drag from a note to the next note after it to make that note slide from it; drag again to remove the slide. A slide shows as an elbow line; a slide to the same note is a tie.
- Accent: a row of cells under the steps; a click turns a step's accent on or off, a drag paints the pressed cell's new state. The accent belongs to the step, so it stays when its note is moved or deleted, and a step without a note plays unaccented.

The octave switch beside it sets where the pattern's three octaves lie, from C0–C3 to C3–C6; a step's note $n$ (0 to 36) plays key $n + 24 + 12\,(o - 1)$ at octave position $o$ (0 to 3). The switch is part of the pattern: each pattern keeps its own, and it has no MIDI learn and no undo.

**Oscillator.** Waveform chooses the saw or the square. Tuning, −700 to +700 cents, moves the pitch by its value.

**Filter.** Cutoff, Resonance and Env mod, below under [the filter](#the-filter).

**Envelope.** Decay, the filter envelope's fall, shown as the time its line takes to fall to 10 %, 168 ms to 2.40 s. Accent, how much an accented step adds, below under [accent and slide](#accent-and-slide).

| Control | Part | Formula |
|---|---|---|
| Tuning | 50k linear | $+1400\,(p - 0.5)$ cents on the oscillator's frequency |
| Cutoff | 50k audio | its wiper's loaded divider sets the filter's current: $I_{e} = (V_{wiper} - V_B) / 201.2\,\text{k}\Omega$, $I_f = I_e\, e^{R_{71} (I_{env} + i_{72} - I_b) / V_T}$ |
| Resonance | 50k linear, two gangs | the loop: $50\text{k}\,(1 - p)$ above its wiper and $50\text{k}\,p$ below; the accent's sweep: $50\text{k}\,p$ before its wiper and $50\text{k}\,(1 - p)$ after |
| Env mod | 50k audio | the filter envelope's loaded divider, whose wiper's current $I_{env}$ enters the cutoff's exponent |
| Decay | 1M audio | $R = 1\,\text{M}\Omega \cdot A(p)$, $\tau = 1\,\mu\text{F} \cdot (68\,\text{k}\Omega + R)$: 68, 112, 218, 469, 1068 ms at $p$ 0, 0.25, 0.5, 0.75, 1; the line to 10 % in 168, 273, 517, 1083, 2397 ms |
| Accent | 50k linear | $p$ of the filter envelope's line on its wiper, loaded by the accent's two paths |
| Waveform | switch | the saw or the square into the filter |

The track's fader is the volume; the song's tempo sets the steps.

## The oscillator, the amplifier and the envelopes

**Pitch.** A note's control voltage is 1 V at C1 and rises 1 V an octave, and the oscillator is trimmed to 110 Hz at A2:

$$f = 110\ \text{Hz} \cdot 2^{\,CV - 2.75 + c / 1200}, \quad CV = 1 + \frac{n - 24}{12}$$

for MIDI key $n$ and Tuning $c$ in cents. Keys outside C1–C5 keep the formula.

**The saw.** A current set by the pitch empties a capacitor in a straight line from 12 V to 5.5 V, where it is recharged at once: a falling saw.

**The square.** A transistor conducts in the saw's lower part and switches the output up; while it conducts, the capacitor on its emitter sags, so the top droops, and the saw's reset cuts it off. So the square is not symmetric: it is high for 55 %, 45 % and 35 % of the period at C1, A2 and C5, narrower as the pitch rises, and its rise is rounded at low notes.

**The gate.** A step's gate is high for the first half of the step, and held into the next step when that step slides. The envelopes start on the gate's rise, so a slide restarts neither. The amplifier opens 5.7 ms after the gate rises and closes after it falls, at −60 dB 14 ms later.

**The amplifier's envelope.** At the gate's rise a 1 ms pulse empties a capacitor that then refills through 1.5 MΩ (a time constant of 1.5 s), and the amplifier's control current follows it: 47.7 µA 10 ms after the gate, its peak 48.6 µA at 23 ms, −5.2 dB at 1 s, −11.9 dB at 2 s and −60 dB at 4.92 s with the gate held. So a held or sliding note fades over about 5 s whatever Decay says, and the gate's end stops it within 14 ms.

**The filter envelope.** The same pulse charges a 1 µF capacitor to 11.3 V within 1.3 ms; it falls through 68 kΩ and Decay into three diodes, with the time constant $\tau$ of the table while they conduct. The envelope's line is that voltage less 1.19 V, never below 0 V, so it ends smoothly where the diodes stop conducting rather than at a kink.

**The amplifier.** A transconductance amplifier, its output current $I_{abc} \tanh(v_d / 2 V_T)$ for the filter's output $v_d$ (17 to 46 mV peak to peak, so it bends gently) and the envelope's current $I_{abc}$, plus the accent's. Its input's coupling capacitors cut below about 72 Hz.

## The filter

**The ladder.** Four rungs of diode pairs with capacitors between them, fed by the current $I_f$. Each pair passes $I_f \tanh(v / 2 V_T)$ of the voltage across it, so the filter bends a loud input as the circuit does. For a small signal its cutoff is

$$f_c = \frac{I_f}{8\pi V_T \sqrt[4]{C_1 C^3}},$$

about 54.3 Hz per µA, with $C$ the three upper rungs' 33 nF and $C_1$ the bottom rung's 18 nF.

**Cutoff and Env mod.** Cutoff sets the current $I_e$ linearly from its wiper, so with its audio taper the cutoff rises near exponentially: 200, 265, 419, 784 and 1784 Hz at $p$ 0, 0.25, 0.5, 0.75 and 1 with Env mod at 0. Env mod adds to the exponent: one e-fold per 2.6 V at its wiper. At rest the envelope's line sits below the network's reference, so turning Env mod up lowers the cutoff between notes; with Env mod at 1 the envelope sweeps from 72 to 3066 Hz at Cutoff 0 and from 627 Hz to 29 kHz at Cutoff 1. At both knobs' middle it sweeps from 363 to 1038 Hz.

**Resonance.** The ladder's output, amplified, comes back to its input through Resonance. The loop never oscillates by itself: at Resonance 1 a step's ring dies away within about 100 ms at every Cutoff. Resonance raises a peak near the cutoff (65 Hz at +0.3 dB at 0, 180 Hz at +4.2 dB at 0.5, 502 Hz at +20.8 dB at 1, with Cutoff at its middle) and thins the bass, −13 dB at 50 Hz from 0 to 1. At Resonance 1 the coupling capacitors add a second, slow peak near 9 Hz, which rings out over a few cycles.

## Accent and slide

**The accent.** An accented step is accented from its start to the next step's; a MIDI note with a velocity from 100 to 127 is accented, from 1 to 99 not, and the velocity does nothing else. An accent does three things.

- Decay is short-circuited, so an accented note's filter envelope falls to 10 % in 168 ms whatever Decay says.
- Level: Accent puts $p$ of the envelope's line onto the amplifier's control current. At Accent 0.5 and 1 an accented note peaks 5.5 and 10.8 dB above an unaccented one, and is still 2.6 and 6.4 dB above it at the gate's end. At Accent 0 it adds nothing, and an accent only shortens the decay.
- Sweep: Accent's line also charges a 1 µF capacitor through a diode, and through Resonance's second gang it raises the cutoff's exponent, one e-fold per 1.2 V across its 100 kΩ resistor. The capacitor charges over about 0.1 s and empties over about 0.1 s, so accents in a row raise the cutoff step by step. Resonance chooses how: at 0 the accent reaches the cutoff directly, at 1 only the capacitor's slow charge does.

The filter's peak over four accented sixteenths at 130 BPM and then two unaccented ones, with Accent at 1 and Cutoff, Env mod and Decay at their middle (an unaccented note's 1039 Hz):

| Resonance | 1st | 2nd | 3rd | 4th | 5th (unaccented) | 6th |
|---|---|---|---|---|---|---|
| 0 | 8867 | 11250 | 12169 | 12502 | 1844 | 1366 |
| 0.5 | 3218 | 4494 | 4918 | 5041 | 1808 | 1304 |
| 1 | 1675 | 2238 | 2373 | 2399 | 1798 | 1243 |

**The slide.** A sliding step's control voltage moves to its note through 100 kΩ into 220 nF: one pole of $\tau = 22$ ms in volts, so in semitones and cents, whatever the tempo. A slide is half way in $\tau \ln 2 = 15.2$ ms and within 1 cent of its note in $\tau \ln(100\,s)$ for $s$ semitones: 156 ms for an octave, 144 ms for a fifth, 101 ms for a semitone. A sliding step glides from its start; a MIDI note played while another key is held slides.

## How it works

The voice is solved from its circuit, part by part, with Shockley's diodes and Ebers and Moll's transistors, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

The saw is a naive falling ramp corrected at each reset by a band-limited step (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"). The square's transistor is a switch of three linear states (off, conducting, saturated) whose capacitors are integrated sixteen times a sample; each change of state is found within its sample, and its jump, its change of slope and its change of curvature are each corrected by their own band-limited residual, so the square's rounded rise keeps its shape without aliases. See [band-limited steps](page:theory/band-limited-steps).

The filter follows Stinchcombe's analysis of the diode ladder (2008, "Analysis of the Moog Transistor Ladder and Derivative Filters"; and his 2009 notes on its coupling capacitors, "Diode Ladder Filters"): its ten unknowns, the rungs, the output amplifier's emitter and the resonance loop's nodes, are solved by Newton's method each sample, every capacitor by the trapezoidal rule (Zavalishin 2012, "The Art of VA Filter Design"), from the sample before, in two or three iterations. The output amplifier's transistor pair is a table of 5001 points of its Ebers–Moll solution. The filter and the amplifier run at four times the sample rate and are filtered back down. See [oversampling](page:theory/oversampling).

The gate, the envelopes and the accent's paths are slow: they are solved at the sample rate as small networks, one after another in the signal's order, each reading the earlier ones at this sample and the later ones' small loads from the sample before. The slide is one pole each sample, $e^{-1/(\tau f_s)}$, exact for every sample rate. Once the gate is down and the amplifier's current is below $2^{-24}$ of its peak, the output is exactly 0.

The circuit's values come from its service notes (first edition, 19 February 1982); where those blur, from a clean redraw of the same board with the same part numbers.
