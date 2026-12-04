# Scintilla

Scintilla is an analog drum machine of ten lines: bass drum, snare drum, tom, hand clap, rim shot, claves, cowbell, closed and open hi-hat, and ride. No line plays a recording: each is the circuit of an analog drum machine's voice, its transistors, diodes, capacitors and op amps, solved as the machine's electronics would run, so a hit sounds as that circuit sounds, front and tail. Each line has its own MIDI key; a step's level drives the circuit's accent input, so a soft hit sounds like the machine's unaccented one rather than a quieter copy of a loud one. The lines play the hits of the pattern's 16 steps, or MIDI notes, and their sum is mono on both channels and not clipped.

## The panel

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Scintilla has no factory patterns; both can be undone.

**Lines.** The drum grid: a row a line against the pattern's 16 steps, scrolled by its scroll bar; a drag on its bottom edge shows more or fewer rows.

- A cell shows its hit's level, 0 (no hit) to 4. A click raises the level by one, a right click or Mod+click lowers it, both round from 4 to 0 and back; a drag carries the new level along the row or the column it moves in. Each gesture is one undo step.
- A click on a line's name mutes it, a right click or Mod+click makes it solo. While any line is solo only the solo lines play, else every line that is not muted; this holds for MIDI hits too.
- Right of the steps, each line's own Pitch and Decay, as sliders: a drag of 128 points crosses the range. Their values play every hit of the line whose step has no value of its own. Both can be learnt and automated, and the piano roll's control lanes list them as "Bass · Pitch".
- Under the grid, the lane of the selected line's per-step values, Pitch or Decay as its chooser says, a bar a step. A step's value overrides the line's own for that step's hit; a drag moves it one position a point.

Pitch is a transposition $p$ in semitones, from −12 to +12, 0 by default; as a position $t$ from 0 to 1 (a step's value divided by 127) it is $p = 24\,t - 12$. It runs the whole circuit faster or slower, so every frequency of the hit is multiplied by $\rho = 2^{p / 12}$ and every time of it divided by $\rho$, noise included, as a recording played faster would be.

Decay is a position from 0 to 127, 64 by default, shown as the time constant of a fall laid over the circuit's sound:

$$\tau = -\frac{1}{44100 \ln d}, \quad d = 0.99 + 0.00999\,\frac{\ln(1 + c\,t)}{\ln(1 + c)}, \quad c = 2.148 \cdot 10^{9}$$

from 2.26 ms at 0 through 69.0 ms at 64 to 2.27 s at 127. The circuit keeps its own decay, so a line sounds as the shorter of the two: at 127 a hit rings nearly as long as the circuit lets it, lower values cut it shorter.

The voices' own knobs (tune, tone, snappy, decay and level on the machine) stay where they were set to match the reference drum sounds; Pitch and Decay are the controls.

## The lines

<lines module="scintilla"/>

Each line has one MIDI key, General MIDI's percussion key for its instrument: Bass 36, Rim shot 37, Snare 38, Clap 39, Closed hat 42, Open hat 46, Tom 47 (General MIDI's Low-Mid Tom), Ride 51, Cowbell 56, Claves 75. A note off does nothing: every hit plays to its end.

**Levels are accents.** A step's level sets the voltage at the voice's accent input: level 1 is the voice at its machine's least accent, level 4 its full accent, levels 2 and 3 equal steps of the voltage between. The accent changes the sound, not only its loudness: the bass drum's pitch sweep starts higher, the tom's pitch bends further at its front, the rim shot's upper partial takes over, the hats' and cymbals' envelopes charge higher. Level 4 against level 1 sounds this much louder:

| line | Bass | Snare | Tom | Clap | Rim shot | Claves | Cowbell | Closed hat | Open hat | Ride |
|---|---|---|---|---|---|---|---|---|---|---|
| level 4 over level 1 | 8.5 dB | 9.1 dB | 14.5 dB | 7.0 dB | 13.5 dB | 10.1 dB | 7.1 dB | 5.6 dB | 6.3 dB | 7.2 dB |

The clap's circuit hardly hears its accent, so a gain on top of it sets its levels: −3.2, −2.6, −1.4 and 0 dB, which with what the circuit hears of its accent make level 4 sound 7 dB over level 1. The claves' circuit clips its first cycles from level 3 on, so level 4 sounds harder rather than louder than level 3. A MIDI note of velocity $v$ sets the accent voltage between level 1's $E_1$ and level 4's $E_4$ without steps, $E_1 + (E_4 - E_1)(v - 1) / 126$, and the clap's gain likewise in dB.

**Pitch and Decay are taken at the hit.** A hit reads its step's values, or the line's own, when it starts; moving them later changes the next hit, not the sounding one.

**Retrigger.** Each hit is a fresh circuit, started at rest; only the noise differs from one hit to the next. A hit on a line that still sounds fades the old sound out over 1 ms while the new one starts at its own time. A line holds two sounds; a third hit inside the fade drops the older fading one.

**Choke group.** The closed hat cuts the open hat's ring, as a hi-hat does: Closed hat rank 0, Open hat rank 1. A closed hit fades a sounding open hat over 1 ms; an open hit leaves a closed one alone. The Ride is outside the group and rings on.

**The voices.**

- **Bass**: a bridged-T resonator rung by a pulse at the hit, ringing at 71 Hz. For its first milliseconds an envelope shorts part of the resonator, which raises its pitch, and a second pulse then pulls the pitch down in a short sigh: near 140 to 155 Hz at 3 ms, about 80 Hz at 10 ms, settling at 71 Hz. A feedback loop sets how long it rings.
- **Snare**: two such resonators at 171 and 328 Hz, and noise chopped by a transistor under its own envelope through a high pass at 2.7 kHz for the snares.
- **Tom**: one resonator whose diodes conduct while its ring is large, so its pitch starts high and falls to about 137 Hz; the harder the hit, the higher it starts (137 to 159 Hz at 12 ms). Filtered noise under a short envelope adds a little reverberation to its front.
- **Clap**: noise through a band pass near 1.2 kHz, struck four times about 10.5 ms apart while a window of 34 ms is open and once more as it closes, the last strike falling over 0.23 s; a second path swells and fades for the tail.
- **Rim shot**: a short pulse rings two resonators near 440 Hz and 1.73 kHz; a transistor chopped by the higher one shapes the sound through a high pass at 570 Hz.
- **Claves**: the rim shot's circuit switched to one resonator at 2.46 kHz of high Q, muted 34 ms after the hit by a field-effect transistor.
- **Cowbell**: two square waves at 570.5 and 846.6 Hz, each chopped by its envelope in a transistor and summed into a band pass at 874 Hz. The envelope falls fast for its first 10.6 ms, which stresses the attack, then slowly.
- **Closed hat, Open hat, Ride**: the metal voice, six square-wave oscillators at unrelated pitches, two of them the cowbell's, summed into two band passes. Transistors driven by the bands' peaks chop the envelopes' charge, which gives the metallic noise. The ride mixes three bands with their own envelopes; each hat has its own, and the open hat holds, then falls fast.

**The output.** The lines are summed and not clipped, the same on both channels; the mixer strip pans and sets the level. At level 4 the tom peaks up to +24 dBFS and all ten lines hit at once up to +27 dBFS, so a busy pattern may need the strip's level lowered.

## How it works

Each voice is solved from its circuit, part by part, rather than imitated: diodes by Shockley's law, transistors by Ebers and Moll's model and the capacitors by implicit integration. Each network that no op amp decouples is condensed by the DK method (Yeh, Abel and Smith 2010, "Automated Physical Modeling of Nonlinear Audio Circuits for Real-Time Audio Effects — Part I") into the update of its capacitors' voltages, and Newton's method then solves only its junctions' voltages, one to five unknowns, at every step of the circuit; the linear stages after the networks and the rim shot's resonators run by the trapezoidal rule (Zavalishin 2012, "The Art of VA Filter Design"). See [the circuit voices' solvers](page:theory/circuit-voices).

The circuits run at the rate their settings were fitted at, 8 times 44100 Hz or just above it: 8 times the device's rate at 44100 and 48000 Hz, 4 times at 96000 Hz. Each line is then brought down to the device's rate by cascaded half-band all-pass filters (Regalia, Mitra and Vaidyanathan 1988, "The Digital All-Pass Filter: A Versatile Signal Processing Building Block"), so the hits sound alike at every rate. See [oversampling](page:theory/oversampling).

One white noise generator, Marsaglia's xorshift (Marsaglia 2003, "Xorshift RNGs"), started when the machine is built and running on between hits, feeds every line that takes noise, each through its own filters. Its level is scaled with the circuit's rate, so its loudness in the audible band is the same at every device rate.

A hit's output in volts is multiplied by its line's gain and by the decay envelope, which starts at 1 at the hit and is multiplied each sample by $e^{-1 / (\tau f_s)}$. A sound ends where that envelope falls below $2^{-17}$ (−102 dB), at exactly 0, and the line then computes nothing until its next hit. The fades of a retrigger and of a choke are raised cosines, $\frac{1}{2}\left(1 + \cos \pi x\right)$ over 1 ms, which leave no click.
