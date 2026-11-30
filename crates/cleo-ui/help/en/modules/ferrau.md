# Ferrau

Ferrau is a monophonic plucked-string bass: a string tuned exactly to every key, plucked by a burst of filtered noise. It plays the notes of its pattern's 16 steps, each with its own length, velocity and vibrato depth, or MIDI notes. A note linked to the one before it glides there without a new pluck, and so does a MIDI note played while another key is held. The output is mono on both channels and is not clipped.

## The panel

Each knob has 128 positions; below, $t$ is the position divided by 127.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Ferrau has no factory patterns; both can be undone.

**Notes.** The step roll: 16 steps against the pattern's 37 notes, keys 24 to 60 (C1 to C4). Drag the ends of the scroll bar's thumb to show from 12 to 24 rows at a time.

- Edit: a click on an empty cell places a note one step long at velocity 96, a drag right lengthens it, a vertical drag on a note changes its pitch, a right click or a right drag deletes notes, Shift+click shows the pattern in the piano roll. A new note shortens a note before it that reaches into it, and removes the notes that start inside it.
- Link: drag from a note to the next note after it to make that note glide from it; drag again to remove the glide. A glide shows as an elbow line.
- Velocity: each note's velocity, 1 to 127, dragged by the top of its bar.
- Vibrato: each note's vibrato depth, 0 to 127. A MIDI note has none.

**String.** Attack filter, the pluck's brightness: the pole

$$c_a = 0.999 + (0.5 - 0.999)\,\frac{e^{8.56659\,t} - 1}{e^{8.56659} - 1}$$

of the pluck's filter, shown as the corner of each of its two one-poles, $-\frac{44100}{2\pi} \ln c_a$, from 7.02 Hz to 4.87 kHz. Release filter, the string's brightness while the note is held: the loop filter's pole

$$b = 0.99 - 0.99\,\frac{e^{2.13238\,t} - 1}{e^{2.13238} - 1},$$

from 0.99 (dark, the note dies fast) to 0 (bright, the note rings for good).

**Vibrato.** Rate, from 2 to 10 Hz: $2 + 8\,\dfrac{e^{1.56755\,t} - 1}{e^{1.56755} - 1}$. Its depth is each step's, in the Vibrato lane.

## The sound

**The string.** A string is a loop: a delay line of one period, its output filtered and fed back into its input. The loop filter is two equal one-pole low-passes,

$$H(z) = \frac{(1 - b)^2}{(1 - b\,z^{-1})^2},$$

which pass the fundamental with little loss and the partials above it with more, so a note's high partials die first, as a plucked string's do. At the fundamental $\omega_0 = 2\pi f / f_s$ the loop loses, each period, the share

$$g = |H(e^{j\omega_0})| = \frac{(1 - b)^2}{1 - 2b\cos\omega_0 + b^2},$$

so the fundamental falls by 60 dB in about

$$T_{60} = \frac{3}{f\,(-\log_{10} g)}\ \text{s}.$$

Key 40 lasts 7.5 s at Release filter 32 and a minute at 64; key 52 about an eighth of that. At position 127 ($b = 0$) the loop loses nothing and a held note rings until it is released.

**In tune.** The filter delays the fundamental too, by its phase delay

$$\tau_H(\omega_0) = \frac{2}{\omega_0} \arctan \frac{b \sin\omega_0}{1 - b\cos\omega_0}\ \text{samples},$$

so the delay line is shorter by that much: the loop's whole delay at the fundamental is one period,

$$N + d + \tau_H(\omega_0) = \frac{f_s}{f},$$

with $N$ whole samples and the fraction $d$ between 0.5 and 1.5 read through an all-pass (below). Every key is in tune at every Release filter position.

**The pluck.** The noise is the logistic map $x \leftarrow 3.996\,x\,(1 - x)$ from $x = 0.5$, chaotic at that factor, read as $2x - 1$. It goes through the same two one-poles as the string, at the attack filter's pole raised to the power $1 + 7v/127$ for the velocity $v$, so a harder note is brighter: its corners rise up to 8 times, past the top of the hearing range. A peak follower, which jumps to each new peak and halves in 20 ms, never below 1/32, keeps the noise's level even whatever the filter takes out; then the velocity scales it by $4v/127$. Half a period of it goes into the string, followed by the same half negated and reversed, so the period has no mean and the string carries no offset. Both halves fade in and out over 1 ms. A note from silence sounds at its step; a note plucked over a sounding one first fades that one out over 1 ms.

**The note's end.** A step's note lasts its length in steps, then is released. After the release the string's pole moves to 0.98 with a time constant of 9.47 ms, so the note darkens and dies within a fraction of a second; the next pluck sets the pole back to the knob's. Once the released note is below $2^{-17}$ (−102 dB) the string is silent, exactly 0.

**The glide.** A linked note glides from the one before in a quarter of a sixteenth at the song's tempo, $3.75 / \text{tempo}$ seconds (31.3 ms at 120 BPM), linearly in semitones.

**The vibrato.** A sine at the Rate bends the pitch to $f\,(1 + 0.05\,(d / 127)\sin\varphi)$ for the step's depth $d$: ±5 % at depth 127. It runs freely, so each note takes it where it is.

## How it works

The string is the Karplus–Strong algorithm (Karplus and Strong 1983, "Digital Synthesis of Plucked-String and Drum Timbres") with the tuning of Jaffe and Smith 1983 ("Extensions of the Karplus-Strong Plucked-String Algorithm"): the delay line's fraction of a sample is read through a first-order Thiran all-pass

$$A(z) = \frac{a + z^{-1}}{1 + a\,z^{-1}}, \quad a = \frac{\sin\big((1 - d)\,\omega_0 / 2\big)}{\sin\big((1 + d)\,\omega_0 / 2\big)},$$

whose phase delay at $\omega_0$ is exactly $d$ and whose gain is 1 at every frequency, so it tunes the string without damping it. The pitch is kept below $0.4 f_s$, where the all-pass stays stable. The loop filter's pole is recomputed at each note and while the pitch or the brightness moves, chosen so that the fundamental loses per period what it would at 44100 Hz: each note lasts the same at every sample rate. The logistic map is May 1976 ("Simple Mathematical Models with Very Complicated Dynamics").

A moving delay, under a glide or the vibrato, leaves a little offset in the loop, which passes it without loss; a 2 Hz high-pass on the output takes it out.
