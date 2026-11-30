# Angelica

Angelica is a three-voice chord synthesizer. Each voice is two slightly detuned band-limited oscillators, saws or pulses, under its own envelope; the six oscillators are summed and go through a resonant low-pass filter whose cutoff a second envelope moves. It plays the chords of its pattern's 16 steps, three notes each, or up to three MIDI notes. The output is mono on both channels and is not clipped.

## The panel

Each knob has 128 positions; below, $t$ is the position divided by 127.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Angelica has no factory patterns; both can be undone.

**Chords.** Transpose, the vertical slider, sets the lowest key the pattern's chords fold into, from C1 to C7 (keys 24 to 96), one key a step; the chords sound between it and the octave above. Beside it the chord steps: the pattern's 16 steps against the scale's eight degrees, 1 at the bottom to 8, the octave, at the top. Each chord is a block over its steps with its three degrees filled.

- A click on an empty step places a chord of degrees 1, 3 and 5, the triad; drag right to lengthen it, up to the next chord.
- Drag one of a chord's degrees up or down to move it. Two degrees may share a row.
- Drag a chord's left edge, the first 5 points of its first step, to move its start, or its right edge, the last 5 points of its last step, to move its end; neither passes the neighbouring chords.
- A right click or a double click removes a chord; Shift+click shows the pattern in the piano roll, which shows the chords' keys over C without editing them.
- While the song plays, the sounding chord is lit.

The transpose and the chords are part of the pattern: each pattern keeps its own, they have no MIDI learn, and their edits are not undo steps.

**Oscillators.** Wave chooses the saw or the pulse; the picture under it shows the wave at the current Width. Width $w = t / 2$, from 0 to one half; the pulse is never narrower than 0.05 of its period.

**Amplifier.** Decay, the time constant of a voice's fall while its chord or key is held:

$$\tau_d = -\frac{44 / 44100}{\ln d}, \quad d = 0.9 + (0.999 - 0.9)\,\frac{\ln(1 + 2274.91\,t)}{\ln 2275.91}$$

from 9.47 ms to 997 ms. Release, the time constant after the chord's end or the key's release, as Decay but with $d = 0.9 + (0.999 - 0.9)\,\dfrac{\ln(1 + 1597.21\,t)}{\ln 1598.21}$, from 9.47 ms to 997 ms.

**Filter.** Cutoff $c = \dfrac{e^{7.12585\,t} - 1}{e^{7.12585} - 1}$, from 99.9 Hz to 19.8 kHz as heard (below). Resonance $Q = 1 + 7\,\dfrac{e^{4.95656\,t} - 1}{e^{4.95656} - 1}$, from 1 to 8.

**Filter envelope.** Amount $m = \dfrac{e^{2.59080\,t} - 1}{e^{2.59080} - 1}$, from 0 to 1. Attack, the time from silence to 0.9:

$$T_a = \frac{44}{44100} \cdot \frac{\ln 0.1}{\ln(1 - a)}, \quad a = 0.2 + (0.001 - 0.2)\,\frac{\ln(1 + 23930.1\,t)}{\ln 23931.1}$$

from 10.3 ms to 2.30 s. Decay, its time constant as the amplifier's but with $d = 0.9 + (0.999 - 0.9)\,\dfrac{\ln(1 + 8210.32\,t)}{\ln 8211.32}$, from 9.47 ms to 997 ms.

## The sound

**The chords.** A step's chord is three degrees $r$ of the major scale, whose semitones above the root are 0, 2, 4, 5, 7, 9, 11 and 12. Each degree plays key $48 + s(r)$ moved by whole octaves into the range from Transpose $T$ to $T + 12$. While the track follows Beatrice, her chord's root moves every key up by its semitones, and under a minor chord of hers the scale is the minor one: 0, 2, 3, 5, 7, 8, 10, 12. All three voices start together at the chord's step and are released after its length in steps. A chord sounds at full level.

**The voices.** A chord takes the three voices, one a degree. A MIDI note takes the first voice that holds no key, else the one whose note started first, and sounds at its velocity $v$ scaled by $v / 127$; so a fourth key held takes the oldest voice, and a key played over a chord takes voice 1. Every new note starts its voice, so nothing glides.

**The waves.** Both waves are shaped by Width. The pulse is high for $w$ of the period and low for the rest. The saw falls across the period and steps back up twice, at $w$ of the period and at its end, so at Width 0 it is a plain saw and at the top two saws a period, an octave up. A voice's two oscillators run at its pitch times two detunes: 0.999 and 1.001 for voice 1, 0.998 and 1.001 for voice 2, 1 and 0.999 for voice 3, from −3.47 to +1.73 cents, so the three voices beat slowly against each other. Each oscillator starts at its own phase, set once when the module is made, and then runs on between notes.

**The leak.** Each oscillator goes through a one-pole high-pass whose pole is $10^{-f / f_s}$ for its frequency $f$: its corner is at $f \ln 10 / 2\pi = 0.3665\,f$, a third of its pitch, so it takes out the wave's mean and lowers the fundamental by only 0.55 dB, at every key and every Width.

**The roll-off.** The six oscillators' sum goes through a one-pole low-pass at 10.2 kHz, $1 / \sqrt{1 + (f / 10200)^2}$, which softens the top of the harmonics as the original's did.

**The envelopes.** A voice rises towards 1 in 10.3 ms to 0.9, then falls with Decay's time constant while held, down to silence: there is no sustain. After its release it falls with Release's. A new note starts the attack from the level where the voice is, not from silence, so a chord over a sounding one does not click. The filter envelope rises with its Attack and falls with its Decay without holding; it restarts with each chord and with a MIDI note played while no other key is held, and a note played legato leaves it running.

**The cutoff.** The filter's cutoff, as an angular frequency, is

$$\omega = 628 + 554176.94\,\operatorname{clamp}(c + m\,e,\ 0,\ 1)\ \text{rad/s}$$

with $e$ the filter envelope, and it is heard at

$$f = \frac{44100}{\pi} \arctan \frac{\omega}{88200}\ \text{Hz},$$

from 99.9 Hz to 19.8 kHz. $\omega$ follows its target at most $5.5544 \cdot 10^{6}$ rad/s each second, so the filter envelope sweeps the whole range in about 100 ms however short its attack and decay.

## How it works

Each oscillator is a naive saw and pulse corrected at each step by a band-limited step (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"; Brandt 2001, "Hard Sync Without Aliasing"), which removes the aliases a sharp step would fold back below the hearing range. See [band-limited steps](page:theory/band-limited-steps). The oscillators' first phases come from the logistic map $x \leftarrow 3.996\,x\,(1 - x)$ from $x = 0.5$ (May 1976, "Simple Mathematical Models with Very Complicated Dynamics"), one step an oscillator, so they never start in step.

The roll-off is matched to the analog one-pole at every sample rate: its pole $p = e^{-2\pi \cdot 10200 / f_s}$, and a zero set so that its gain is 1 at 0 Hz and the analog's at the Nyquist frequency, within 0.85 dB of the analog to 20 kHz.

The filter is a trapezoidal state-variable low-pass (Simper 2013, "Linear Trapezoidal Integrated State Variable Filter"), with $g = \tan(\pi f / f_s)$, so the cutoff keeps its frequency at every sample rate. See [the state-variable filter](page:theory/state-variable-filter).

The envelopes' rates are stated per 44 samples at 44100 Hz; Cleo turns them into times and computes them for every sample at the device's rate, so they take the same time at every sample rate. A voice that falls below $2^{-17}$ (−102 dB) ends at exactly 0.
