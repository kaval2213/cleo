# Armida

Armida is an 8-voice chord synthesizer. Its patterns hold chords, not notes: each chord is a set of rows above the key, with an octave, an inversion and a bass, and Armida voices it as it plays. Each voice mixes two band-limited oscillators, each blending a saw into a pulse, with a noise shared by all voices, under an amplitude envelope, into one multimode filter: low pass, high pass, band pass, bell, notch or a four-pole ladder. A modulation envelope, two LFOs shared by the voices and the velocity reach the oscillators' pitch, width, level and shape, the cutoff and the resonance through a modulation matrix. The sound is a preset: you play it through six pad pages and the Cutoff and Resonance knobs. The 8 voices are summed to a mono output on both channels, which is not clipped.

## The panel

Below, $u$ is a control's position from 0 to 1, and $x$, $y$ a pad page's axes from 0 to 1.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Armida has no factory patterns; both can be undone.

**Link.** The Link toggle in the header, beside the preset chooser, ties the selected preset to the current pattern: each time that pattern starts (Play, a jump, a new selection or a pattern change in the song), it recalls the preset, before its first chord. Off, a pattern change leaves the sound as it is. The toggle shows on while the current pattern recalls the selected preset; it is disabled while no preset is selected.

**Chords.** Bars sets the pattern's length: 1, 2, 4 or 8 bars of 16 steps. A shorter pattern hides the chords past its end without changing them, so lengthening it again brings them back. Edits to the chords are not undoable.

The chord view shows the pattern's steps against the 12 rows of one octave, C at the bottom: each row is a semitone above the key, C, or Beatrice's key while the track follows her. A line marks every beat, a darker one every bar; while the song plays, the playing step is lit. Each chord is a block over its steps with its rows filled, under three header lines: its name ("C7/E", or its mode's name where no chord type matches its keys), its octave and inversion ("oct 2 · inv 1") and its bass ("bass 1", "no bass"). A line too long for the chord is cut; the tooltip shows it all. Chord names are spelled with flats when Beatrice's key at the first bar the pattern plays on its track has flats.

- A press on an empty step adds a major chord there (rows C, E, G at octave 2, inversion 0, no bass) and a drag right sets its length, at least one step.
- A press near a chord's start or end and a drag moves that edge, the other fixed, never into a neighbour or past the pattern's end.
- A press on a chord's filled row and a vertical drag moves that row; a press on an empty row adds it and drags it.
- A right press on a filled row removes the row, on an empty row the whole chord.
- Shift+click shows the pattern in the piano roll, which shows its keys without editing them.
- Alt and the wheel set the steps' width, 4 to 12 points; the scroll bar moves the view, and a drag near the view's edge scrolls it. A pattern change scrolls back to the start.

A click on a chord's first header line opens the mode menu, on its second the octaves 0 to 4, each with its inversions 0 to the rows less one, on its third the bass: None, 1 octave down, 2 octaves down. A click applies; Escape or a click outside leaves the chord as it was. The modes:

- Major, Dominant 7th and Major 7th set the rows to that chord on C: C, E, G; C, E, G, B♭; C, E, G, B. Editing a row turns the chord to Auto.
- Auto snaps every row edit to the chord type on C that shares the most rows with the edited set, keeping the row just added or dragged to and leaving out the one removed; among equals the one with the fewest other rows, then the first in Cleo's table of chord types. The octave, inversion and bass stay. Choosing Auto keeps the rows as they are; it snaps the next edit.
- Custom keeps every edit as made.

**Filter.** Cutoff and Resonance, knobs of 128 positions. Cutoff is

$$c = 30 \cdot \left(\frac{2000}{3}\right)^{u}\ \text{Hz},$$

from 30 Hz to 20 kHz, 0.89 semitones a position. Resonance sets the filter's $Q$, or the ladder's feedback (under "The filter").

**Pad.** Six pages, chosen by the switch above the pad; the pad shows the selected page's two axes, each with its value:

| page | x | y |
|---|---|---|
| Mix | Balance: oscillator 1's share, $x$; oscillator 2's $1 - x$ | Noise: $100\,(y - 1)$ dB, −100 to 0 dB |
| Tune 2 | Oscillator 2's fine tuning, −225 to +200 cents | Oscillator 2's coarse tuning, $\lfloor 48\,y \rfloor - 24$ semitones |
| Envelope | The amplitude envelope's release | Its attack |
| LFO | LFO 1's depth on the cutoff, up to ±4 octaves | LFO 1's depth on both pitches, up to ±2 octaves |
| Wave 1 | Oscillator 1's shape, from saw at 0 to pulse at 1 | Oscillator 1's width, $y / 2$ of the period |
| Wave 2 | Oscillator 2's shape | Oscillator 2's width |

What each axis does is under "The sound". The preset's other parameters (oscillator 1's tuning, the envelopes' other times, levels and modes, the LFOs, the matrix, the filter's mode, key tracking and the bell's gain) have no control: a preset sets them.

A new Armida starts as a slow, moving pad: oscillator 1 a pulse a third of its period wide, oscillator 2 halfway between saw and pulse and 10 cents sharp, the two mixed evenly, no noise, a half-second attack and a release of about 1.2 s, a low pass near 2 kHz with a little resonance that LFO 2 sweeps up and down two octaves about every 5.5 s, and LFO 1 moving the widths and shapes at about 2.8 Hz.

## The sound

**The chords.** At each step of the playing pattern the chords starting there play, each for its length in steps; a chord reaching past the pattern's end stops there. A chord's filled rows $r_0 < r_1 < \dots$ sound at keys

$$12\,(o + 3) + r_i,$$

$o$ its octave (octave 2 puts C at key 60), an octave higher for the $i$ below its inversion; the inversion is at most the rows less one, and a chord losing rows plays its inversion so clamped. A bass $b$ adds C's pitch class at key $12\,(o + 3 - b)$; with a bass, a chord of more than three rows leaves C out of its own octave. A chord without C sounds C only as its bass; a chord of no rows sounds nothing. Every key plays at velocity 127. Editing a chord while the song plays changes only the notes that chord sounds, for the rest of its length.

While the track follows Beatrice, each key goes through her chord first: in a major chord, keys on E♭ (a minor third above C) move up to E; in a minor chord, keys on E move down to E♭; then her root moves every key up by its semitones. A key moved past 127 is not played. A pattern change, Play and Stop end every note. MIDI notes play as they come, their velocity $v$ giving the matrix's velocity source $v / 127$.

**The voices.** A note takes a free voice, else the voice released longest ago, else the one held longest; a taken voice fades out over 1 ms and the new note starts right after with its own velocity and attack. The notes of a chord take their voices together. A preset change frees every voice over 1 ms.

**The oscillators.** Oscillator 1 plays at

$$440 \cdot 2^{(n - 69) / 12} \cdot 2^{(\lfloor 48\,u_c \rfloor - 24) / 12} \cdot F(u_f) \cdot 4^{m_p}\ \text{Hz},$$

$n$ the key, $u_c$ its coarse tuning (−24 to +24 semitones in 49 steps), $F$ its fine tuning, a broken line through 0.878, 0.96, 0.98, 0.999, 1.001, 1.02, 1.04 and 1.122 at 0, 0.2, 0.3, 0.45, 0.55, 0.7, 0.8 and 1 (flat within ±0.1 % around the middle), and $m_p$ its pitch modulation, clamped to ±1 (two octaves each way). Oscillator 2 is the same with coarse from Tune 2's $y$ and fine from its $x$.

Each oscillator blends a saw and a pulse of width $w$ by its shape $s$:

$$(1 - s)\,\text{saw}_w + s\,\text{pulse}_w, \quad s = \operatorname{clamp}\!\left(x + \frac{m_s}{2},\ 0,\ 1\right), \quad w = \frac{y + m_w / 2}{2},$$

$x$ and $y$ its Wave page, $m_s$ and $m_w$ its shape and width modulations. The width is clamped to 0.05 to 0.5 of the period while any pulse sounds, and to 0 to 0.5 for the pure saw.

**Levels and noise.** Oscillator 1's level is $10^{m_l}\,x_1$ and oscillator 2's $10^{m_l}\,(1 - x_1)$, $x_1$ Mix's $x$ and $m_l$ each one's level modulation, clamped to ±1 (±20 dB). White noise at $10^{5 (y_1 - 1)}$, $y_1$ Mix's $y$, joins them; one noise is shared by all voices, so a chord's noise adds up coherently, each voice's under its own amplitude envelope.

**Sync.** With sync on, oscillator 2 restarts its period at each of oscillator 1's, at the exact time between samples, and LFO 1 no longer moves oscillator 1's pitch, so it moves only oscillator 2's, as a sync sweep.

**The amplitude envelope.** Attack and Release from the Envelope page, Decay and Sustain from the preset; every time is

$$T(u) = 2 + 10^{4 u}\ \text{ms},$$

from 3 ms to 10 s. The attack rises along $1.028\,(1 - e^{-3.6\,t / T})$ and lands on exactly 1 after its time $T$. The decay falls towards the sustain level $u$ with the time constant $T / 3.6$ and holds it while the key is held; the release falls towards 0 with the time constant $T / 3.6$. When it ends, below $2^{-17}$ (−102 dB), the voice's output fades out over 1 ms and the voice is free. Its modes: Hold holds the sustain while the key is held; Loop runs attack, decay and release over and over while the key is held, each attack rising from the level the release left, so it lands sooner; One shot releases when the decay ends.

**The modulation envelope.** Straight segments: from its start level $2u - 1$ to its peak $2u - 1$ in its attack time, to its sustain $2u - 1$ in its decay time, held while the key is, then to its end level $2u - 1$ in its release time, the times by $T(u)$. In Loop each attack starts from the level the release left. Its modes are the amplitude envelope's. It only modulates: its end frees nothing.

**The LFOs.** Two, shared by all voices, running from when the module is made. Each has a rate

$$f = \min\!\left(30,\ 10^{1.5\,u} - 1\right) \cdot 4^{a\,l}\ \text{Hz},$$

0 to 30 Hz, times $4^{a l}$ for the other LFO's output $l$ at its rate amount $a$, and a width $w = \operatorname{clamp}(u / 2 + a'\,l / 4,\ 0,\ 0.5)$ with its width amount $a'$. Their shapes, from −1 to 1:

- Sine.
- Falling saw: falls from 1 to $1 - 2w / (1 - w)$ over the first $w$ of the period, jumps back to 1 and falls to −1 over the rest; at width 0 a plain falling saw.
- Rising saw: the falling saw mirrored.
- Square: +1 for the first $w$ of the period, −1 for the rest.
- Logistic: the map $x \leftarrow 4 r x (1 - x)$ from 0.5 with $r = 0.75 + w / 2$, a new value every 0.4 period, from 0 to 1. At $4r = 3.5$ it cycles through four values; near 4 it never repeats. At width 0 ($4r = 3$) it settles on one value.

With tempo sync on, each LFO's period is rounded down to whole sixteenths of the song's tempo, at least one.

**The matrix.** Five sources: the amplitude envelope's straight-segment twin (from −1 to 1, to $2u - 1 - 0.01$ at the sustain, back to −1, at the amplitude envelope's times and mode), the modulation envelope, LFO 1, LFO 2 and the velocity $v / 127$. Each route's amount is $f(2u - 1)$, $f$ the odd broken line through 0.01 at 0.2, 0.125 at 0.4, 0.25 at 0.6 and 1 at 1, so the middle position is exactly 0 and the first part of each half moves little. A destination is the sum of its sources times their amounts. The routes:

| source | destinations |
|---|---|
| Amplitude envelope | each oscillator's pitch, width, level, shape; cutoff; resonance |
| Modulation envelope | the same |
| Velocity | both levels; cutoff |
| LFO 1 | each oscillator's width, level, shape; resonance; LFO 2's rate and width; both pitches and the cutoff by the LFO page |
| LFO 2 | each oscillator's pitch, width, level, shape; cutoff; resonance; LFO 1's rate and width |

The LFO page's $x$ and $y$ are the amounts $f(x)$ and $f(y)$ of LFO 1 on the cutoff and on both pitches. Velocity acts only through its routes: with them at the middle, every note plays at the same level.

**The filter.** One per voice, its mode from the preset. The cutoff is

$$f = \operatorname{clamp}\!\left(c \cdot K(n) \cdot 2^{4 m_c},\ 30,\ 20000\right) \text{Hz},$$

$c$ the Cutoff knob, $m_c$ the cutoff modulation clamped to ±1.5 (six octaves each way), and $K(n) = 2^{(n - 36) / 12}$ above key 36 (C2) and 1 at and below it with key tracking on, so the cutoff follows the key from C2 up; 1 with it off. From the Resonance knob $u_r$ and the resonance modulation $m_r$, $q = \max(0,\ 20\,u_r + 10\,m_r)$:

- Low pass, high pass and notch: $Q = \min(20,\ q + 0.707)$, from a flat response at 0. Low pass at $Q = 20$ lifts what sits at the cutoff by 26 dB.
- Band pass: $Q = \min(20,\ q + 0.01)$, at a gain of 1 at its centre.
- Bell: the same $Q$, a gain of $60\,u_0 - 30$ dB at the cutoff, −30 to +30 dB, $u_0$ from the preset; a cut mirrors a boost.
- Ladder: four poles, the passband at $2 / (1 + k)$ with the feedback $k = 3.98 \cdot \operatorname{clamp}(u_r + m_r / 2,\ 0,\ 1)$. It never self-oscillates, but at the top its peak reaches +43 dB.

With the resonance high a chord can reach well above 0 dBFS; the track's fader takes the level.

## How it works

The saw and the pulse are drawn by a phase with band-limited steps (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"), each with a slight leak; sync's restart between samples takes a band-limited step and its integral (BLAMP: Brandt 2001, "Hard Sync Without Aliasing"). See [band-limited steps](page:theory/band-limited-steps). An oscillator above the band edge, $0.85 \cdot f_s / 2$, is silent. A one-pole low pass at 10.2 kHz rounds each voice's two oscillators; the noise passes it by.

Modes low pass to notch are one trapezoidal state-variable filter (Simper 2013, "Linear Trapezoidal Integrated State Variable Filter") with $g = \tan(\pi f / f_s)$, the bell as Zölzer's second-order peak filter (Zölzer 2008, *Digital Audio Signal Processing*). See [the state-variable filter](page:theory/state-variable-filter). The ladder is the linear zero-delay-feedback four-pole ladder (Zavalishin 2012, *The Art of VA Filter Design*), its feedback solved within each sample, so its response is

$$H(s) = \frac{2}{(1 + s / \omega)^4 + k}$$

prewarped at the cutoff, at every sample rate.

Every envelope, LFO, matrix route and filter coefficient is computed for every sample at the device's rate, so the times and frequencies are the same at every sample rate; the pads and knobs glide over 20 ms.
