# Rodomonte

Rodomonte is a monophonic bass line synthesizer: one band-limited oscillator, a saw or a pulse, through an amplitude envelope and a resonant low-pass filter whose cutoff a second envelope moves. It plays the notes of its pattern's 16 steps, or MIDI notes. A note linked to the one before it glides there without a new attack, and so does a MIDI note played while another key is held. The output is mono on both channels and is not clipped.

## The panel

Each knob has 128 positions; below, $t$ is the position divided by 127.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Rodomonte has no factory patterns; both can be undone.

**Notes.** The step roll: 16 steps against the pattern's 37 notes, three octaves.

- Edit: a click on an empty cell places a note at level 3 of 4, a vertical drag on a note changes its pitch, a right click or a right drag deletes notes, Shift+click shows the pattern in the piano roll.
- Link: drag from a note to the next note after it to make that note glide from it; drag again to remove the glide. A glide shows as an elbow line.
- Velocity: each note's level, 1 to 4, dragged by the top of its bar.

The octave switch beside it sets where the pattern's three octaves lie, from C0–C3 to C3–C6; a step's note $n$ (0 to 36) plays key $n + 24 + 12\,(o - 1)$ at octave position $o$ (0 to 3). The switch is part of the pattern: each pattern keeps its own, and it has no MIDI learn and no undo.

**Oscillator.** Wave chooses the saw or the pulse; the picture under it shows the wave at the current Width. Width $w = t / 2$, from 0 to one half.

**Amplifier.** Attack, the time from silence to 0.9:

$$T_a = \frac{44}{44100} \cdot \frac{\ln 0.1}{\ln(1 - a)}, \quad a = 0.2 + (0.001 - 0.2)\,\frac{\ln(1 + 3000\,t)}{\ln 3001}$$

from 10.3 ms to 2.30 s. Decay, the time constant of the fall:

$$\tau_d = -\frac{44 / 44100}{\ln d}, \quad d = 0.9 + (0.9999 - 0.9)\,\frac{\ln(1 + 300.881\,t)}{\ln 301.881}$$

from 9.47 ms to 9.98 s.

**Filter.** Cutoff $c = \dfrac{e^{7.37143\,t} - 1}{e^{7.37143} - 1}$, from 99.9 Hz to 19.8 kHz as heard (below). Resonance $Q = 1 + 19\,\dfrac{e^{0.83081\,t} - 1}{e^{0.83081} - 1}$, from 1 to 20.

**Filter envelope.** Amount $m = \dfrac{e^{6.40548\,t} - 1}{e^{6.40548} - 1}$, from 0 to 1. Attack, the envelope's attack time as the amplifier's but with

$$a = 0.5 + (0.001 - 0.5)\,\frac{\ln(1 + 4.29 \cdot 10^{8}\,t)}{\ln(1 + 4.29 \cdot 10^{8})}$$

from 3.31 ms to 2.30 s. Decay, its time constant as the amplifier's but with $d = 0.9 + (0.999 - 0.9)\,\dfrac{\ln(1 + 3111.42\,t)}{\ln 3112.42}$, from 9.47 ms to 997 ms.

## The sound

**The waves.** Both waves start each period at +1. The pulse is +1 for $w$ of the period and −1 for the rest. The saw falls by $2 + 4w$ over the period and steps back up to +1 twice: at $w$ of the period and at its end, so at Width 0 it is a plain saw and at the top two saws a period, an octave up. Each wave has its mean subtracted, $2w - 1$ for the pulse and $1 - (1 + 2w)\left(w^2 + (1 - w)^2\right)$ for the saw, so a change of Width or a note's start gives no thump. The pulse is never shorter than 0.113 ms, so at Width 0 it stays faintly audible.

**The envelopes.** Each rises towards 1 and turns at 0.9 into its decay, which falls to 0.5 while the note is held and from there to silence once it is released, with the same time constant: the decay is also the release. A new note starts the attack from the level where the envelope is, not from silence. The note's velocity scales both the loudness and the filter envelope's amount: a MIDI velocity $v$ by $v / 127$, a step's levels 1 to 4 by 1/4, 1/2, 3/4 and 1.

**The cutoff.** The filter's cutoff, as an angular frequency, is

$$\omega = 628 + 554176.94\,\operatorname{clamp}(c + m\,e\,v,\ 0,\ 1)\ \text{rad/s}$$

with $e$ the filter envelope and $v$ the velocity, and it is heard at

$$f = \frac{44100}{\pi} \arctan \frac{\omega}{88200}\ \text{Hz},$$

from 99.9 Hz to 19.8 kHz. $\omega$ follows its target at most $5.5544 \cdot 10^{6}$ rad/s each second, so the filter envelope sweeps the whole range in about 100 ms however short its attack and decay: fast envelopes sound as a smooth sweep, not a click.

**The glide.** A linked note glides from the one before in half a sixteenth at the song's tempo, $7.5 / \text{tempo}$ seconds (62.5 ms at 120 BPM), linearly in semitones, so a glide up and a glide down take the same time and sound alike.

## How it works

The oscillator is a naive saw and pulse corrected at each step by a band-limited step (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"; Brandt 2001, "Hard Sync Without Aliasing"): a Kaiser-windowed sinc's running sum added at the step's exact time within the sample, scaled by the jump, which removes the aliases a sharp step would fold back below the hearing range. See [band-limited steps](page:theory/band-limited-steps).

The filter is a trapezoidal state-variable low-pass (Simper 2013, "Linear Trapezoidal Integrated State Variable Filter"), with $g = \tan(\pi f / f_s)$, so the cutoff keeps its frequency at every sample rate and may change every sample without zipper noise. See [the state-variable filter](page:theory/state-variable-filter).

Each envelope adds $(1 - \ell)\,a$ to its level $\ell$ each step while it rises and multiplies it by $d$ while it falls. The rates above are stated per 44 samples at 44100 Hz; Cleo turns them into times and computes them for every sample at the device's rate, so the envelopes take the same time at every sample rate. An envelope that falls below $2^{-17}$ (−102 dB) ends at exactly 0.
