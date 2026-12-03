# Baiardo

Baiardo is a synthesised drum machine of eight lines. Noise 1 to 4 are white noise through a resonant band-pass filter, for hats, snares, claps and shakers; Osc 1 to 4 are sine waves whose pitch an envelope raises and lowers, for kicks, toms and zaps. Every line has an attack-decay envelope, a level and a pan, and each of its knobs can change from step to step of the pattern. The lines play the hits of the pattern's 16 steps, or MIDI notes, and their sum is stereo and not clipped.

## The panel

Each knob has 128 positions, 64 by default; below, $t$ is the position divided by 127.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Baiardo has no factory patterns; both can be undone.

**Lines.** The drum grid: a row a line against the pattern's 16 steps, all eight rows shown.

- A cell shows its hit's level, 0 (no hit) to 4. A click raises the level by one, a right click or Mod+click lowers it, both round from 4 to 0 and back; a drag carries the new level along the row or the column it moves in. Each gesture is one undo step.
- A click on a line's name mutes it, a right click or Mod+click makes it solo. While any line is solo only the solo lines play, else every line that is not muted; this holds for MIDI hits too. A press on a row also shows that line's knobs in the Noise or Osc group.
- Under the grid, the lane of the selected line's per-step values, any of its knobs as the lane's chooser says, a bar a step; a drag moves a value one position a point. A step's value sets its knob at that step, whether the step has a hit or not, and the knob keeps it until the next step with a value of its own or until the knob is moved or automated.

**Noise.** A switch of the four noise lines, then the shown line's Level, Pan, Attack, Decay, Cutoff and Resonance. A click on the switch also selects that line for the grid's value lane.

**Osc.** Likewise for the four osc lines: Level, Pan, Mod attack, Mod decay, Mod amount, Decay and Pitch.

Every knob can be learnt and automated, and the piano roll's control lanes list them by line, as "Noise 2 · Cutoff". A knob moved while the song records goes into the song's lane of that knob, as every module's does, not into the pattern's step values.

**Level** is the line's gain, shown in dB. A noise line's goes from 0 to 5, an osc line's from 0 to 4:

$$L_\text{noise} = 5\,\frac{e^{2.14057\,t} - 1}{e^{2.14057} - 1}, \qquad L_\text{osc} = 4\,\frac{e^{5.06689\,t} - 1}{e^{5.06689} - 1}$$

so a noise line reads +2.2 dB at 64 and +14.0 dB at 127, an osc line −10.4 dB and +12.0 dB.

**Pan** is a sine law: with $p = t$ the left gain is $\cos(\pi p / 2)$ and the right $\sin(\pi p / 2)$, so the power stays the same across the field. It is shown from "L 100 %" to "R 100 %" as $200\,t - 100$; the 128 positions have no exact centre, and 64 reads "R 1 %".

**Attack** (noise lines) is the time the envelope takes from silence to 0.9:

$$T_a = \frac{44}{44100} \cdot \frac{\ln 0.1}{\ln(1 - a)}, \quad a = 0.4 - 0.399\,\frac{\ln(1 + 11.40728\,t)}{\ln 12.40728}$$

from 4.50 ms at 0 through 22.4 ms at 64 to 2.30 s at 127. An osc line has no Attack knob: its attack is fixed at 44.8 ms ($a = 0.05$).

**Decay** is the time constant of the fall:

$$\tau_d = -\frac{44 / 44100}{\ln d}, \quad d = 0.9 + 0.099\,\frac{\ln(1 + c\,t)}{\ln(1 + c)}$$

with $c = 28.90089$ for a noise line and $c = 66052.6$ for an osc line: both run from 9.47 ms at 0 to 997 ms at 127, but the osc's curve rises sooner, 140 ms at 64 against the noise's 49.3 ms.

**Cutoff** (noise lines) is the band-pass's centre, shown as it is heard:

$$f = \frac{44100}{\pi} \arctan\frac{\omega}{88200}, \quad \omega = 628 + 55417.694\,\frac{e^{4.5\,t} - 1}{e^{4.5} - 1} \text{ rad/s}$$

| position | 0 | 32 | 64 | 96 | 127 |
|---|---|---|---|---|---|
| cutoff | 99.9 Hz | 309 Hz | 956 Hz | 2.93 kHz | 7.95 kHz |

**Resonance** (noise lines) is the band-pass's Q, from 1 (a wide band) to 20 (a narrow, ringing one):

$$Q = 1 + 19\,\frac{\ln(1 + 10\,t)}{\ln 11}$$

11.0 at 32, 15.2 at 64, 18.0 at 96. The filter's gain is 1 at its centre at every Q, so a narrower band sounds quieter, not louder.

**Pitch** (osc lines) is the sine's frequency at rest, from 20 Hz to 2 kHz, 269 Hz at 64:

$$f_0 = 20 + 1980\,\frac{e^{3.91693\,t} - 1}{e^{3.91693} - 1} \text{ Hz}$$

**Mod amount** (osc lines) is how far the pitch envelope raises the frequency, from 0 to 2 kHz, 401 Hz at 64:

$$A = 2000\,\frac{e^{2.80364\,t} - 1}{e^{2.80364} - 1} \text{ Hz}$$

**Mod attack** and **Mod decay** (osc lines) are the times of the pitch envelope's rise and fall, from 1 ms at 0 through 30.8 ms at 64 to 2.00 s at 127:

$$T = \frac{44 / 44100}{a}, \quad a = 1 - 0.9995\,\frac{\ln(1 + c\,t)}{\ln(1 + c)}, \quad c = 2147483497.5$$

## The lines

<lines module="baiardo"/>

Noise 1 to 4 play on MIDI keys 48, 47, 45 and 43, Osc 1 to 4 on 41, 40, 38 and 36. A note off does nothing: every hit plays to its end.

**Levels.** A step's level sets its hit's peak: 1/8, 1/4, 1/2 and 1 for levels 1 to 4, 6 dB apart, on every line. A MIDI note of velocity $v$ peaks at $v / 120$, so velocity 127 is 1.058, half a dB over level 4. The envelope rises to 0.9 of the peak, then falls; the line's gain is the envelope times its Level.

**The pitch envelope.** At each hit an osc line's frequency is

$$f = f_0 + A\,m,$$

where $m$ rises in a straight line from 0 to 1 over the Mod attack time, then falls in a straight line back to 0 over the Mod decay time, and stays there. A short rise and fall with a large amount give a kick's click; a long fall gives a sweep down. The sine starts at phase 0 at every hit, so each hit of a line starts alike.

**Knobs act on a sounding hit.** A knob moved, automated or set by a step's value changes the line's sound at once, also in the middle of a hit. Level, Pan, Cutoff, Resonance, Pitch and Mod amount glide to the new value over 20 ms, so a change makes no click; Attack, Decay, Mod attack and Mod decay take it from the next sample. A line that is silent takes every new value at once.

**Retrigger.** A hit on a line that still sounds goes on from the line's current gain: the attack rises from there towards the new hit's peak, or the decay goes on from there where that already lies past 0.9 of the new peak. A retrigger, also at another level, neither clicks nor drops out. The pitch envelope restarts at the hit.

**The output.** The eight lines are summed per channel and not clipped; Level and Pan are each line's, and the mixer strip takes the whole. At full Level a step of level 4 peaks at 4.5 on a noise line and 3.6 on an osc line (+13.1 and +11.1 dBFS), so a busy pattern of loud lines may need the strip's level lowered.

## How it works

The four noise lines share one white noise generator, Marsaglia's xorshift (Marsaglia 2003, "Xorshift RNGs"), which never repeats within a song. Each line filters it with a trapezoidal state-variable band-pass (Simper 2013, "Linear Trapezoidal Integrated State Variable Filter") whose response is

$$H(s) = \frac{s\,\omega_c / Q}{s^2 + s\,\omega_c / Q + \omega_c^2}, \quad \omega_c = 2\pi f,$$

with $g = \tan(\pi f / f_s)$, so the heard centre and Q stay the same at every sample rate. See [the state-variable filter](page:theory/state-variable-filter).

An osc line computes its sine, $\sin 2\pi\varphi$, from a phase $\varphi$ that advances by $f / f_s$ each sample, so the pitch envelope moves the frequency smoothly, sample by sample. Its frequency stays under 4 kHz, far below the band edge, so the sine needs no band-limiting.

The envelope is exponential. Its attack moves each sample a fixed share of the way to 1, set so that it reaches 0.9 in $T_a$, and turns into the decay there; the decay multiplies the level each sample by $e^{-1 / (\tau_d f_s)}$. Both take the same time at every sample rate. A hit ends where the envelope falls below $2^{-17}$ of its peak (−102 dB), at exactly 0, and the line then computes nothing until its next hit.
