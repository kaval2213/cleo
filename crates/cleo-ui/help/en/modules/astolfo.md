# Astolfo

Astolfo is a 16-voice wavetable synthesizer. Each voice has two oscillators that read families of four single-cycle waves, crossfading between the waves by the wave pad; oscillator 2 can be frequency-modulated by oscillator 1, oscillator 1 can be synced to oscillator 2, and noise can join them. The two are mixed by Balance and go through a resonant filter, low pass, band pass, high pass or notch, which an envelope moves; a second envelope shapes the voice's level. Two LFOs, shared by all voices, move the pitches, the balance, the pad, the cutoff, the volume, the FM and each other. It plays the notes of its pattern, of 1 to 8 bars, or MIDI notes. The 16 voices are summed to a mono output on both channels, which is not clipped.

## The panel

The panel has two rows. The button at the left of the bottom row folds that row away, so the module takes one row in the rack; Unfold brings it back. Each knob and slider has 128 positions; below, $t$ is the position divided by 127.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Astolfo has no factory patterns; both can be undone.

**Link.** The Link toggle in the header, beside the preset chooser, ties the selected preset to the current pattern: each time that pattern starts (Play, a jump, a new selection or a pattern change in the song), it recalls the preset, before its first note. Off, a pattern change leaves the sound as it is. The toggle shows on while the current pattern recalls the selected preset; it is disabled while no preset is selected.

**Notes.** The note roll: the pattern's bars of 16 steps against keys C0 to C8 (12 to 108).

- A click on an empty cell places a note one step long; a drag right lengthens it, and a drag to another row starts a new note there. A vertical drag on a note changes its key. A right click or a right drag deletes notes; Shift+click shows the pattern in the piano roll, where notes also move in time.
- The length button above the roll sets the pattern's length: 1, 2, 4 or 8 bars, a click stepping to the next. A shorter pattern hides the notes past its end and cuts the notes reaching past it, without changing them, so lengthening it again brings them back whole.
- Values opens the value lane under the notes: each note's Vol (its velocity), Cut (its cutoff offset) or Bal (its balance offset), 0 to 127, a click on the lane's name stepping to the next. Drag a bar's top to set it. A new note's values are 64.
- Alt and the wheel zoom the steps, Alt, Shift and the wheel the rows; the scroll bars move the view.
- While the song plays, the playing step is marked above the roll and the sounding notes are lit.

The notes and the length are part of the pattern: each pattern keeps its own.

**Wave.** The pad: x is oscillator 1's place in its family, y oscillator 2's, both 0 to 1. A dot shows where the sound is: the pad's position moves at most 0.005 of the range each millisecond, so a jump crosses the pad in about 0.2 s and is heard as a sweep.

**Osc 1.** Family, the family oscillator 1 reads (the families are listed under "The waves"). Coarse moves its key by $\lfloor -24 + 48\,t \rfloor$ semitones, −24 to +24, 0 at position 64. Fine multiplies its frequency by $0.98 + 0.04\,t$, from −35.0 to +34.3 cents. Sync restarts oscillator 1 with each cycle of oscillator 2.

**Osc 2.** Family, as oscillator 1's. FM, the depth of oscillator 2's frequency modulation by oscillator 1:

$$D = 16\,\frac{e^{2.95917\,t} - 1}{e^{2.95917} - 1} \cdot 1.05$$

from 0 to 16.8.

**Mix.** Balance, from oscillator 1 and the noise alone at 0 to oscillator 2 alone at 127.

**Filter.** Cutoff $c = \dfrac{e^{4.26893\,t} - 1}{e^{4.26893} - 1}$, from 99.9 Hz to 19.8 kHz as heard (below). Resonance $Q = 0.1 + 99.9\,\dfrac{e^{3.90056\,t} - 1}{e^{3.90056} - 1}$, from 0.1 to 100. Envelope, the filter envelope's amount $m = \dfrac{e^{2.91005\,t} - 1}{e^{2.91005} - 1}$, from 0 to 1. Keyboard on makes the cutoff follow the note. Mode: Low pass, Band pass, High pass or Notch.

**Amplifier envelope** (the upper row) **and Filter envelope** (the lower row), four vertical sliders each. Attack, the time from silence to 0.9:

$$T_a = \frac{44}{44100} \cdot \frac{\ln 0.1}{\ln(1 - a)}, \quad a = 2^{-p/8}$$

with $p$ the position (1 at positions 0 and 1): 1 ms at positions 0 and 1, doubling every 8 positions, 35.6 ms at 32, 587 ms at 64, 9.41 s at 96, 138 s at 127. Decay, the time constant of the fall to the sustain:

$$\tau_d = -\frac{44 / 44100}{\ln d}, \quad d = 0.9 + (0.9999 - 0.9)\,\frac{\ln(1 + 1.6778 \cdot 10^{7}\,t)}{\ln(1 + 1.6778 \cdot 10^{7})}$$

from 9.47 ms to 9.98 s. Sustain, the level held while the key is, $s = \dfrac{e^{1.64941\,t} - 1}{e^{1.64941} - 1}$, from 0 to 100 %. Release, the time constant after the key's release, as Decay but with $d = 0.9 + (0.9999 - 0.9)\,\dfrac{\ln(1 + 1.0330 \cdot 10^{7}\,t)}{\ln(1 + 1.0330 \cdot 10^{7})}$, from 9.47 ms to 9.98 s.

**LFO 1 and LFO 2.** Rate, Amount, Wave (Sine, Square, Falling, Rising, Random) and Destination each. LFO 2's rate is

$$f_2 = 0.05 + 19.95\,\frac{e^{7.02762\,t} - 1}{e^{7.02762} - 1}\ \text{Hz},$$

from 0.05 to 20 Hz, its amount $\dfrac{e^{3.25387\,t} - 1}{e^{3.25387} - 1}$. LFO 1's rate is

$$f_1 = 4.0625 \left(0.0125 + 4.9875\,\frac{e^{6.30725\,t} - 1}{e^{6.30725} - 1}\right) \text{Hz},$$

from 0.0508 to 20.3 Hz while LFO 2 does not move it, its amount $\dfrac{e^{2.76271\,t} - 1}{e^{2.76271} - 1}$. Both amounts run from 0 to 1. LFO 1's destinations: Cutoff, Volume, Osc 2 pitch, Wave X, FM; LFO 2's: Both pitches, Balance, Osc 1 pitch, Wave Y, LFO 1 rate (what each does is under "The LFOs").

A new Astolfo starts as a thin, bright sound: both oscillators on Saws, oscillator 1 an octave down and 7 cents sharp, a little FM, the two mixed about evenly, a high pass near 1.5 kHz with some resonance that LFO 1 slowly moves, and LFO 2 sweeping oscillator 2 across its waves about 1.7 times a second.

## The sound

**The notes.** At each step of the playing pattern the notes starting there play, each for its length in steps; a note reaching past the pattern's end stops there. While the track follows Beatrice, her chord's root moves every note up by its semitones; a note moved past key 127 is not played. A pattern change, Play and Stop end every note. MIDI notes play as they come, at their velocity, with Cut and Bal at 64. A second note of a key that sounds sets its length; a note off ends every voice of its key.

**The voices.** A note takes a free voice, else the voice released longest ago, else the one held longest; a taken voice fades out over 1 ms and the new note starts right after. The notes that start together take their voices together. A voice sounds at its velocity $v$ scaled by $v / 127$.

**The waves.** Each oscillator reads its family's four waves: the pad's place $u$ picks waves 1 and 2 in the first third of the range, 2 and 3 in the second, 3 and 4 in the last, and crossfades linearly between them, so a sweep from 0 to 1 passes through all four. The families:

| family | its waves |
|---|---|
| Noise | silence; with oscillator 2 on it, noise rises above pad y 0.75 |
| Sines | sines on harmonics 1, 2, 3 and 4 |
| Saws | a saw, a saw with its octave, saws one and two octaves up |
| Saw octaves | a saw, saws one and two octaves up, a saw with its octave |
| Pulses | a square, then pulses of 1/4, 1/8 and 1/16 of the period |
| Organ | four organ registrations |
| Bells | four inharmonic bell spectra |
| Registrations | organ registrations, the richer ones first |
| Strings 1–3 | plucked and struck strings, by where they are excited and heard |
| Voices 1–2 | sung vowels, some breathy |
| FM 1–4 | spectra of two-operator FM, with feedback in FM 4 |
| Bass 1–2 | pulses through a four-pole low-pass, as synthesizer basses |

**Pitch.** Oscillator 1 plays at $440 \cdot 2^{(n + k - 69) / 12}$ Hz times the Fine factor, $n$ the note's key and $k$ Coarse's semitones; oscillator 2 at the note's own frequency.

**FM.** Oscillator 2's frequency is $f_2 (1 + D\,a)$, $a$ oscillator 1's output sample: linear FM, which runs oscillator 2 backwards where $D\,a < -1$ (through-zero FM). Its sidebands fold back from the top of the range as in any digital FM.

**Sync.** With Sync on, each time a phase running at oscillator 2's frequency (without its FM) completes a cycle, oscillator 1 restarts there, at the exact time between samples. The restart is band-limited, so smooth waves (sines, the organs, the strings) sync without aliasing; waves with their own step at the cycle's start (the saws, the pulses) keep a little aliasing in their sync.

**Noise.** With oscillator 2 on the Noise family, white noise at level $4 (y - 0.75)$ joins oscillator 1 for pad y above 0.75, so 0 to 1 over the pad's top quarter.

**Balance.** Oscillator 1 and the noise are weighted by $\cos(\pi b / 2)$ and oscillator 2 by $\sin(\pi b / 2)$, with $b = \operatorname{clamp}(t + l_2 + (B - 64) / 64,\ 0,\ 1)$, $l_2$ LFO 2's balance output and $B$ the note's Bal value.

**The cutoff.** The filter's cutoff, as an angular frequency, is

$$\omega = 628 + 554176.94\,\operatorname{clamp}\!\left(c + l_1 + m\,e + \left(\frac{C - 64}{64}\right)^{3} + K\,\frac{f_2}{44100},\ 0,\ 1\right) \text{rad/s}$$

with $l_1$ LFO 1's cutoff output, $e$ the filter envelope, $C$ the note's Cut value, $K$ 1 with Keyboard on and $f_2$ oscillator 2's frequency: Keyboard adds $4 \pi f_2$ rad/s, twice the note's frequency in Hz. It is heard at

$$f = \frac{44100}{\pi} \arctan \frac{\omega}{88200}\ \text{Hz},$$

from 99.9 Hz to 19.8 kHz. $\omega$ follows its target at most $5.5544 \cdot 10^{6}$ rad/s each second, so the filter envelope sweeps the whole range in about 100 ms however short its stages; a new voice starts at its target.

**The filter.** Low pass, band pass at a peak gain of 1, high pass or notch, with the resonance's $Q$. At $Q = 100$ the filter lifts what sits at the cutoff by 40 dB, so a note can reach well above 0 dBFS; the track's fader takes the level.

**The envelopes.** Both rise from 0 to 0.9 in Attack's time, fall by Decay's time constant to the sustain, hold the sustain while the key is held, following its slider, and fall by Release's time constant after it. A sustain above 0.9 is reached by the attack going on to it. The amplifier envelope times the velocity's gain and LFO 1's volume factor is the voice's level; when it ends, below $2^{-17}$ (−102 dB), the voice is free.

**The LFOs.** Each LFO's output $l$ is its wave, from −1 to 1, times its amount. Random holds a random level for 1 to 63 256ths of a period, then jumps to another. LFO 1:

- Cutoff: adds $l$ to the cutoff's $c$.
- Volume: the level times $1 + l$.
- Osc 2 pitch: oscillator 2's frequency times $1 + l / 2$.
- Wave X: adds $l$ to the pad's x.
- FM: the depth $D$ times $0.1 + 0.95 (1 + l)$ (1.05 at rest).

LFO 2:

- Both pitches: both oscillators' frequencies times $1 + l / 2$.
- Balance: adds $l$ to the balance.
- Osc 1 pitch: oscillator 1's frequency times $2^{l}$, up to an octave each way, without steps.
- Wave Y: adds $l$ to the pad's y.
- LFO 1 rate: LFO 1's rate times $0.125 + 3.9375 (1 + l)$, so from an eighth of its rate to twice it.

A pitch factor of $1 + l / 2$ is linear in Hz, so a full swing goes 12 semitones down and 7 up. The pad's places with the LFOs are clamped to 0 to 1. Both LFOs start when the module is made and run freely; all voices share them.

## How it works

Each wave is a list of up to 255 harmonics with their amplitudes and phases: the sines, saws and pulses by their ideal laws, the organs and bells as lists of partials, and the strings, voices, FM spectra and basses from published models: an ideal string (Fletcher and Rossing, *The Physics of Musical Instruments*), Klatt's cascade formant synthesizer (Klatt 1980, "Software for a Cascade/Parallel Formant Synthesizer"), Chowning's FM (Chowning 1973, "The Synthesis of Complex Audio Spectra by Means of Frequency Modulation") and a four-pole ladder filter on a pulse (Stilson and Smith 1996, "Analyzing the Moog VCF with Considerations for Digital Implementation").

From each list Cleo builds 85 band-limited cycles a semitone apart (Bristow-Johnson 1996, "Wavetable Synthesis 101"): cycle $k$ keeps harmonics 1 to $\lfloor 255 \cdot 2^{-k/12} \rfloor$, so its top harmonic stays under the band edge $E = 0.85 \cdot f_s / 2$ (18.7 kHz at 44100 Hz). For every sample an oscillator reads the cycle with the most harmonics that keep under $E$ at its frequency at that moment, so a pitch moved by an LFO or by FM never folds a harmonic back; the cycle is read by a windowed-sinc interpolator. See [the interpolator](page:theory/interpolator). Above $E$ an oscillator is silent.

Sync's restart is a jump of the wave's value and slope between samples; a band-limited step and its integral (BLEP and BLAMP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"; Brandt 2001, "Hard Sync Without Aliasing") smooth it. See [band-limited steps](page:theory/band-limited-steps).

The filter is a trapezoidal state-variable filter (Simper 2013, "Linear Trapezoidal Integrated State Variable Filter") with $g = \tan(\pi f / f_s)$, which gives its four modes from one structure and keeps the cutoff at every sample rate. See [the state-variable filter](page:theory/state-variable-filter).

The envelopes' and the pad's rates are stated per 44 samples at 44100 Hz; Cleo turns them into times and computes them, the LFOs and every modulation for every sample at the device's rate, so they take the same time at every sample rate.
