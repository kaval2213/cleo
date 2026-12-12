# Francesca

Francesca is an 8-voice polyphonic synthesizer whose voice is a model of an analog circuit of 1977, part by part. Each voice is two channels, two complete synthesizers layered on every key: an oscillator linear in its key voltage with a saw, a pulse with width modulation and a sine, the noise, a high pass and a low pass in series under their envelope, and an amplifier under its own. MIX blends the channels and DETUNE CH II beats them. Over the voices sit BRILLIANCE, RESONANCE and KEYBOARD CONTROL, the touch response from velocity and pressure, SUSTAIN, portamento and glissando, a sub oscillator, a ring modulator with its own oscillator and envelope, a wah under the foot controller and the orchestra effect, a chorus and tremolo of two bucket brigades. Every key struck takes the next voice in turn; nothing is stolen. It plays the notes of its pattern, of 1 to 8 bars, or MIDI notes. The output is stereo and is not clipped.

## The panel

Every slider, lever and knob is a position $p$ from 0 to 1, shown 0.0 to 10.0 where its value has no unit of its own; every one moves continuously, and the switches have the positions they name. A slider's 10 is its top, a lever's is up and a knob's is right. Many levers do the most down, at 0, and nothing up, at 10: the touch response's and the sub oscillator's levers, the ring modulator's MODULATION and DEPTH.

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Francesca has no factory patterns; both can be undone.

**Notes.** The note roll: the pattern's bars of 16 steps against keys C0 to C8, as Astolfo's. A click places a note, a drag right lengthens it, a vertical drag changes its key, a right click deletes; the length button sets 1, 2, 4 or 8 bars. Values opens the value lane under the notes: each note's Vol is its velocity, the initial touch ([Touch response](#touch-response)); its Cut and Bal are kept with it and set nothing. Since nothing is stolen, a ninth note sounding at once is not heard ([the keys](#the-two-channels)).

**Header.** PITCH COARSE and PITCH FINE move the whole keyboard by one ratio, shown in cents: COARSE from −500 to +700 cents, linear in the key voltage on each half, FINE from −30.5 to +30.0 cents; centred, MIDI 69 sounds 440.000 Hz at 8', where they start. Like the ribbon, they move the filters with the pitch. They belong to the module, not to the sound: a preset neither stores nor changes them.

The panel has three rows. The top row holds Pattern, Notes and the sections over every voice: Controller, Sustain, P/G, Sub oscillator, Touch response, Ring modulator, Brilliance and resonance, Keyboard control, Orchestra effect, Foot pedal and Channels. Channel I's row is below it (VCO I, VCF I, VCA I, Touch I), then channel II's, alike. The button at the left of the channel rows folds both away, so the module takes one row in the rack; Unfold brings them back, every value kept. The defaults are in brackets; channel II's are channel I's.

| Control | Group | Formula |
|---|---|---|
| RIBBON | Controller | $-1$ to 1 (shown −10.0 to 10.0), back to 0 on release; MIDI pitch bend sets it, the last wins: an octave up or down at its ends ([below](#the-ribbon-and-the-foot-controller)) [0] |
| SUSTAIN | Sustain | the release time while sustain is on, $t_R' = \max(t_R,\ 10\ \text{ms} \cdot 1000^p)$, shown as its time: 10 ms, 316 ms, 10 s at 0, 5.0, 10 [0: 10 ms] |
| SUSTAIN MODE | Sustain | I: every released note sustains; II: sustain is off while any key is held [I] |
| SUSTAIN FOOT SWITCH ASSIGNER | Sustain | on: sustain only while CC 64 is down [off] |
| P/G | P/G | the glide's time an octave, $t_{\text{oct}} = 20\ \text{ms} \cdot 100^p$, shown in ms: 20 ms, 200 ms, 2 s at 0, 5.0, 10; at 0 there is no glide [0] |
| P/G SELECTOR | P/G | PORTAMENTO or GLISSANDO [PORTAMENTO] |
| P/G FOOT SWITCH ASSIGNER | P/G | on: the glide only while CC 64 is down [off] |
| FUNCTION | Sub oscillator | SINE, SAW DOWN, SAW UP, SQUARE, NOISE [SINE] |
| SPEED | Sub oscillator | $0.7\ \text{Hz} \cdot (60 / 0.7)^{V / 10.6\ \text{V}}$, $V = 10.6\ \text{V} \cdot (1 - p)$ plus the touch response's SPEED, shown in Hz: 60, 6.48, 0.7 Hz at 0, 5.0, 10 [5.0: 6.48 Hz] |
| VCO, VCF, VCA | Sub oscillator | the share $1 - p$ of the sub oscillator into every voice's pitch, filters and level: down, the sine moves the pitch +106 and −113 cents, the low pass ±1.60 and the high pass ±0.52 octaves, the level between 0.50 and 1.50 of LEVEL 10's [10] |
| PITCH BEND | Touch response | each key starts below its pitch by the velocity and slides up in 100 ms: down at velocity 127 814 cents below [10] |
| SPEED, VCO, VCF | Touch response | pressure speeds the sub oscillator and deepens its pitch and filter modulation, voice by voice [10] |
| MODULATION | Ring modulator | $y = p \cdot x + (1 - p) \cdot x \sin(2\pi \int f\,dt)$: up the dry signal, down the ring modulator alone [10] |
| SPEED | Ring modulator | the carrier $f = 0.7\ \text{Hz} \cdot (100 / 0.7)^{V / 10.6\ \text{V}}$, $V = 10.6\ \text{V} \cdot (1 - p)$ plus DEPTH's, shown in Hz: 100, 8.37, 0.7 Hz at 0, 5.0, 10 [5.0: 8.37 Hz] |
| DEPTH | Ring modulator | the envelope's share in the carrier's rate: down, ×13.5 at its peak [10] |
| ATTACK TIME, DECAY TIME | Ring modulator | the envelope's $1\ \text{ms} \cdot 1000^{1 - p}$ and $10\ \text{ms} \cdot 1000^{1 - p}$, shown in ms: up short, down long [10: 1 ms, 10 ms] |
| BRILLIANCE | Brilliance and resonance | $15\ \text{V} \cdot (1 - 2p)$ on every filter: down, the high pass +0.86 and the low pass +2.66 octaves; up the same down [5.0] |
| RESONANCE | Brilliance and resonance | $r = p$ in each RES's $Q$ (below): down the most [5.0] |
| BRILLIANCE LOW, BRILLIANCE HIGH | Keyboard control | the filters below and above the middle key: down brighter, up darker, at their end key the low pass ±5 and the high pass ±1.6 octaves [5.0] |
| LEVEL LOW, LEVEL HIGH | Keyboard control | the level below and above the middle key: down louder, at its end key 2.04 at LEVEL 10; up quieter, silence at the end key [5.0] |
| ORCHESTRA EFFECT | Orchestra effect | OFF, CHORUS, TREMOLO; a change to or from OFF crossfades over 20 ms [OFF] |
| SPEED | Orchestra effect | CHORUS $0.5\ \text{Hz} \cdot 10^p$ (0.5, 1.58, 5 Hz), TREMOLO $5\ \text{Hz} \cdot 4^p$ (5, 10, 20 Hz) at 0, 5.0, 10, the slow rotor at 0.22 of it [5.0] |
| DEPTH | Orchestra effect | linear: at 10 in CHORUS the delay 4.620 to 5.620 ms and the outputs' levels 0.296 to 1.704 [5.0] |
| FOOT PEDAL SELECTOR | Foot pedal | EXP: CC 11 the volume; EXP & WAH: the volume and the wah [EXP] |
| DETUNE CH II | Channels | channel II's pitch times $1 + 5.95\,\% \cdot (2p - 1)$, shown in cents: −106 at 0, +100 at 10 [5.0: 0 cents] |
| MIX | Channels | $(1 - p)\,\Sigma_{\text{I}} + p\,\Sigma_{\text{II}}$: channel I alone at 0, channel II alone at 10 [0] |
| FEET | VCO I, VCO II | 16', 8', 5⅓', 4', 2⅔', 2': the pitch times 1/2, 1, 3/2, 2, 3, 4 [8'] |
| PWM SPEED | VCO I, VCO II | the channel's PWM triangle, $0.7\ \text{Hz} \cdot (60 / 0.7)^p$, shown in Hz: 0.7, 6.48, 60 Hz at 0, 5.0, 10 [3.0: 2.66 Hz] |
| PW, PWM | VCO I, VCO II | the pulse's width $w = 50\,\% + 40\,\% \cdot \text{PW} + 20\,\% \cdot \text{PWM} \cdot \text{lfo}$, vanishing past 100 % [0] |
| SQUARE, SAW | VCO I, VCO II | the waves into the filters, each on or off [SQUARE off, SAW on] |
| NOISE | VCO I, VCO II | the channel's white noise, σ $1.0\ \text{V} \cdot p$ [0] |
| HPF, LPF | VCF I, VCF II | $f = 1\ \text{kHz} \cdot (KV / 0.25\ \text{V}) \cdot 2^{10 p - 5}$: 31.25 Hz, 1 kHz, 32 kHz at 0, 5.0, 10 at the C2 key, MIDI 48; half at C1, 16 times at C6 [HPF 0, LPF 10] |
| HPF RES, LPF RES | VCF I, VCF II | $Q = 5 \cdot 10^{-((1 - p) + r) / 2}$, $r$ RESONANCE: 0.89, 1.58, 2.81 at 0, 5.0, 10 with RESONANCE centred, 5 with RES at 10 and RESONANCE down [0] |
| IL, AL | VCF I, VCF II | the filter envelope's rest, 0 to −5 V, and peak, 0 to +5 V, linear [0] |
| A, D, R | VCF I, VCF II | A $1\ \text{ms} \cdot 1000^p$, D and R $10\ \text{ms} \cdot 1000^p$, each a full 5 V step, shown in ms: 31.6 ms and 316 ms at 5.0 [0: 1 ms, 10 ms, 10 ms] |
| SINE, VCF LEVEL | VCA I, VCA II | the sine's and the filters' gains, linear; the sine skips the filters [SINE 0, VCF LEVEL 10] |
| A, D, R | VCA I, VCA II | as the filter envelope's, each a full 10 V step [A 0: 1 ms, D 0: 10 ms, R 2.3: 49.0 ms] |
| S | VCA I, VCA II | the sustain $10\ \text{V} \cdot p$ [10] |
| LEVEL | VCA I, VCA II | $g = \max(0,\ p + \ldots)$, the touch response, KEYBOARD CONTROL LEVEL and the sub oscillator added ([below](#the-two-channels)) [10] |
| INITIAL BRILLIANCE, INITIAL LEVEL | Touch I, Touch II | the velocity into the filters and the level: at 10 and velocity 127 the low pass +5.00 and the high pass +1.62 octaves, the level +1.04 [0] |
| AFTER BRILLIANCE, AFTER LEVEL | Touch I, Touch II | the pressure into the filters and the level, alike [0] |

A preset stores every control but PITCH COARSE and PITCH FINE, both channels' and RIBBON included. Velocity, key and channel pressure, CC 64 and CC 11 come from MIDI and are not stored; CC 1 sets nothing.

## The two channels

**The keys.** A new key takes the next free voice after the last one taken; a voice is free once its key is up, in its release or not. Nothing is stolen: with eight keys held a ninth is not heard. A key struck again takes the next voice, not its own, and a MIDI note on for a key still held takes none. Every MIDI key sounds at its pitch, also outside the 61 keys C1 to C6 (MIDI 36 to 96). A released voice keeps its key's pitch, so its release sounds at its note. When both its envelopes have fallen below 1 mV, its output is exactly 0.

**Pitch.** Each key gives a voltage linear in frequency, $KV = TU \cdot 2^{(n - 96)/12}$ at MIDI key $n$, $TU$ 4.000 V with PITCH centred: 4 V at C6, 0.125 V at C1. Each channel's oscillator runs at

$$f = 523.25\ \text{Hz/V} \cdot m \cdot KV,$$

$m$ FEET's multiple of 8': C6 at 2093 Hz at 8'. The fifths, 5⅓' and 2⅔', are just, 1.96 cents wider than tempered. Every voice's every channel has its own fixed residual within ±1 cent, as the machine's trimmed oscillators, so eight voices on one note are not identical. DETUNE CH II moves channel II alone.

**The waves.** The oscillator is a falling saw, 3.5 V peak to peak, inverted into SAW's rising one. The pulse is high for the width $w$ (the table), 3.5 V peak to peak: 50 % is a square, PW 10 gives 90 %, and with PWM the channel's PWM triangle swings it ±20 % at 10, so PW 7.5 with PWM 10 swings from 55 % to 95 %. Past 100 % the pulse vanishes. Near the top of PWM SPEED a second tone is heard. The sine is the oscillator's triangle rounded by a transistor pair, $\tanh(1.40\,x) / \tanh 1.40$, at −37.3 dB of distortion. Every wave's alias stays below −79 dB from C1 to C6, at 8' and at 2'.

**The mixer.** SAW, SQUARE and the noise meet on one node, which is their sum over the number switched on plus 2: the saw alone is a third of itself, and switching on the square too lowers it 2.5 dB. The noise is one white source for every voice of the channel, always loading the node, its NOISE slider 0 to σ 1.0 V. With both switches off and NOISE at 0 the filters pass nothing, and only the sine can sound.

**The filters.** The node passes a high pass, then a low pass, each with its own resonance, at twice the sample rate. Their cutoffs follow the key fully, an octave a key's octave: PITCH and the ribbon move them with the pitch, FEET and DETUNE CH II do not. Each cutoff is

$$f = 1\ \text{kHz} \cdot \frac{KV}{0.25\ \text{V}} \cdot 2^{V_f - 5\ \text{V}},$$

$V_f$ the slider's 0 to 10 V plus every source in volts at its weight: the filter envelope 0.39 for the high pass and 0.83 for the low pass, BRILLIANCE 0.057 and 0.177, KEYBOARD CONTROL BRILLIANCE, the touch response and the sub oscillator 0.325 and 1.0. HPF and LPF are equal up: the high pass closes going up, the low pass opens. A RES at 0 is a gentle slope; at 10 with RESONANCE down the filter rings. RESONANCE's effect depends on BRILLIANCE: set it down to hear the RES sliders' peak.

**The filter envelope.** It rests at IL; a key starts the attack toward AL from where it stands; within 50 mV of AL it decays to 0 V, where it stays while the key is held; after the key it returns to IL in R's time. So HPF and LPF set the steady cutoffs, AL the peak above them and IL a rest below them; with IL and AL at 0 there is no envelope. Each stage runs nearly straight and bends into its target over its last volt:

$$\frac{dv}{dt} = \frac{1\ \text{V}}{\tau} \tanh\frac{\text{target} - v}{1\ \text{V}}, \quad \tau = t / 7.30,$$

$t$ the slider's time for a full 5 V step. AL at 10 lifts the low pass 4.15 and the high pass 1.95 octaves.

**The amplifier.** Each voice's channel is

$$y = \frac{V_{\text{env}}}{10\ \text{V}} \cdot g \cdot (\text{VCF LEVEL} \cdot \text{lp} + \text{SINE} \cdot \text{sine}),$$

the sine beside the filters, skipping them. The amplifier envelope rests at 0 V, attacks toward +10 V, decays to S and holds it while the key is held, and releases to 0 V, on the filter envelope's law with $\tau = t / 12.30$ for a full 10 V step. LEVEL's gain is

$$g = \max\left(0,\ p + 2.074\,\frac{V_{\text{KB}} + V_{\text{TI}} + V_{\text{TA}}}{10\ \text{V}} + 3.111\,\frac{V_{\text{AM}}}{10\ \text{V}}\right),$$

with KEYBOARD CONTROL LEVEL's $V_{\text{KB}}$, the touch response's initial and after level and the sub oscillator's VCA depth, never below 0.

**MIX and DETUNE CH II.** The two channels are two voices layered on each key, each with its own sound. MIX blends them, linear; centred both sound at half. DETUNE CH II lifts or lowers channel II up to a semitone: a few cents beat against channel I, slowly or fast, and thicken the sound. Full scale at the output is 5 V; the track's fader takes the level.

## Sustain, portamento and glissando

**SUSTAIN** lengthens both envelopes' release on both channels to its time, $10\ \text{ms}$ to $10\ \text{s}$, wherever R is shorter; the gates and the attacks stay the key's. It is on with its assigner off; with the assigner on, while CC 64 is down. SUSTAIN I sustains every released note. SUSTAIN II ends the sustain of the notes before each time a new note or chord is played: sustain is off while any key is held, so the released voices go on from where they stand at R's time, and the last note or chord, released with no key held, keeps it.

**SUSTAIN I and II and the pitch.** A voice's pitch follows its key while the key is down. In SUSTAIN I a released note keeps its pitch: the ribbon, PITCH and a glide no longer move it. In SUSTAIN II, while sustain is enabled (its assigner off, or CC 64 down), a released note goes on following them.

**P/G.** Each voice glides from its own last pitch toward its new key at $12 / t_{\text{oct}}$ half steps a second: 20 ms an octave at 0, 2 s at 10, so 10 s over the keyboard. PORTAMENTO glides smoothly, linear in half steps; GLISSANDO steps in half steps. With the rotation a single line glides from the note the voice played last, not from the note before. A voice's first key starts at its key. P/G at 0 is off. With its assigner on it glides only while CC 64 is down, and releasing the pedal ends the glide at once: every voice jumps to its key. In SUSTAIN I a glide stops at the key's release; in SUSTAIN II it goes on into the release.

## The sub oscillator, the ring modulator and the orchestra effect

**The sub oscillator** is one free-running oscillator for every voice. FUNCTION picks its wave: SINE, 3.2 V peak to peak; SAW DOWN, a jump up and a slow fall, 3.5 V; SAW UP, its inverse; SQUARE, ±1.39 V; NOISE, white noise through one pole at 555 Hz, σ 1.0 V, which SPEED does not change. Its VCO, VCF and VCA levers send it, down all of it, into every voice's pitch (the sine +106 and −113 cents at its peaks, the square +93 and −98 cents, a trill of a whole tone), its filters (the low pass ±1.60 octaves, the high pass ±0.52) and its level (between 0.50 and 1.50 at LEVEL 10). SPEED down with SINE and VCO is vibrato; SQUARE is a trill; VCF a wah; VCA a tremolo.

**The ring modulator** comes after MIX, on the sum of all voices. Its carrier is a sine of its own, free running: $x \sin(2\pi \int f\,dt)$ gives the sums and differences of the voices' and the carrier's frequencies, the voices themselves cancelled. At a slow SPEED the result pulses like a tremolo; at a fast one it rings like a bell. MODULATION blends the dry sum (up) into it (down). Its envelope rests at 0 V, attacks to 10 V at the first key with none held, and decays to 0 while keys are held; playing more keys meanwhile does not restart it; after the last key it falls to 0 in 339 ms. DEPTH sends the envelope into the carrier's rate:

$$f = 0.7\ \text{Hz} \cdot (100 / 0.7)^{V / 10.6\ \text{V}}, \quad V = 10.6\ \text{V} \cdot (1 - p_{\text{SPEED}}) + 0.556\,(1 - p_{\text{DEPTH}})\,E_0,$$

so the carrier sweeps up and back with each attack, at DEPTH down ×13.5 at the peak, up to 1347 Hz from SPEED down.

**The orchestra effect** comes after the ring modulator and the wah, and makes the module stereo. Two free-running sines, a fast and a slow rotor at 0.22 of it, swing a delay of 5.12 ms by up to ±0.5 ms and two amplifiers in antiphase, as a rotating speaker:

$$\text{left} = 0.405\,x + 0.595\,w\,(1 + m), \quad \text{right} = 0.405\,x + 0.595\,w\,(1 - m),$$

$x$ the dry signal, $w$ the delayed one, $m$ the rotors' swing. CHORUS is slow, 0.5 to 5 Hz: at SPEED and DEPTH 10 the delay swings 4.620 to 5.620 ms, ±16.5 cents, and the levels 0.296 to 1.704. TREMOLO is fast, 5 to 20 Hz, at 0.769 of the depth: 4.735 to 5.505 ms, ±50.3 cents, the levels 0.459 to 1.541. The delayed path is darker, −1.7 dB at 10 kHz, and the dry and delayed sum is a comb that moves with the delay: the output drops a little when the effect is on, about 4 dB on white noise. OFF passes the dry signal to both outputs; a change to or from OFF crossfades over 20 ms, and CHORUS to TREMOLO switches at once.

## Touch response

**Velocity and pressure.** A key's velocity $v$ is its initial touch, $b = 5\ \text{V} \cdot v / 127$, held from the key's start to the voice's next key, its release included. Pressure is the after touch $a$, the 100 ms lag of $5\ \text{V}$ times the pressure: MIDI key pressure presses that key's voice, channel pressure every voice whose key is down, a voice taking the larger. A released key presses nothing, also with SUSTAIN. A pattern holds velocity but no pressure; pressure comes from MIDI input and from a track's MIDI sequence.

**Each channel's Touch.** INITIAL BRILLIANCE and AFTER BRILLIANCE send $b$ and $a$ into the channel's filters at the slider's share, at the same weights as KEYBOARD CONTROL BRILLIANCE; INITIAL LEVEL and AFTER LEVEL into its level, beside KEYBOARD CONTROL LEVEL. So a hard key is brighter or louder at once, and pressing a held key brightens or swells it.

**PITCH BEND** starts each key below its pitch by its velocity and slides it up: a pulse $c = b \cdot e^{-t / 100\ \text{ms}}$ from the key's start, $-c \cdot 10.6\ \text{V} \cdot (1 - p) / 10\ \text{V}$ on the pitch at 7.08 % a volt. Down at velocity 127 the key starts 814 cents below and is within a cent 648 ms later; at velocity 72, 414 cents below; centred, half the volts.

**SPEED, VCO and VCF** do what the sub oscillator's levers do, by pressure, with its FUNCTION and SPEED: SPEED adds the hardest-pressed voice's $a$ to the sub oscillator's rate, $a_{\max} \cdot 10.6\ \text{V} \cdot (1 - p) / 10\ \text{V}$ on its SPEED's volts, the same rate for every voice; VCO and VCF send the sub oscillator into each voice's pitch and filters in proportion to that voice's own pressure. So pressing a key brings in its own vibrato or wah.

## Brilliance, resonance and keyboard control

**BRILLIANCE** moves every filter of every voice, both channels, from brighter (down) to mellower (up): down, the high pass +0.86 and the low pass +2.66 octaves. **RESONANCE** adds to each RES slider's: each filter's $Q$ is $5 \cdot 10^{-((1 - p) + r)/2}$ with $p$ its RES and $r$ the lever, from 0.5 with RES at 0 and the lever up to 5 with RES at 10 and the lever down.

**KEYBOARD CONTROL** shapes the keyboard, the same for both channels. BRILLIANCE LOW acts below the middle key, F♯4 (MIDI 66), more toward the lowest key; BRILLIANCE HIGH above it; with no step at the middle:

$$V_{\text{KC}} = 5\ \text{V} \cdot \left((1 - 2L) \max\left(0, \frac{66 - n}{30}\right) + (1 - 2H) \max\left(0, \frac{n - 66}{30}\right)\right),$$

for MIDI key $n$, $L$ and $H$ the levers, centred nothing, linear in the key. It enters the filters at the weights 0.325 and 1.0: a lever down at its end key moves the low pass 5 octaves and the high pass 1.6. LEVEL LOW and LEVEL HIGH are the same rule on the level, $V_{\text{KB}}$ into LEVEL's gain: down at its end key 2.04 at LEVEL 10 (+6.2 dB), up silence at the end key, to balance the volume across the keyboard.

## The ribbon and the foot controller

**RIBBON** multiplies every voice's key voltage by one ratio: $TU \cdot (1 + b)$ up, $TU \cdot (1 + b/2)$ down, for $b$ from −1 to 1, so an octave at either end, linear in the voltage on each half. MIDI pitch bend sets it, unsmoothed; so does dragging it, which returns it to 0 on release. Since the key voltage is the filters' too, the ribbon moves the cutoffs with the pitch. In SUSTAIN I it moves only the voices whose keys are held; in SUSTAIN II, while sustain is enabled, the released ones too.

**The foot switch** is CC 64: it acts only through the two assigners, SUSTAIN's and P/G's, and does nothing with both off. The pedal is always plugged in, so an assigner on with the pedal up gives no sustain or no glide.

**The foot controller** is CC 11, the light of a lamp under the pedal through the photocells' 20 ms lag, 127 until a CC 11 comes. With EXP it is the volume, its square: $40 \log_{10}(\text{cc} / 127)$ dB, −11.9 dB at 64, silence at 0. With EXP & WAH it also moves the wah, a peak of +8.0 dB over a band at −19.0 dB, from 968 Hz dark (Q 9.0) to 4434 Hz lit (Q 2.5), exponential in the light: rocking the pedal swells the volume and sweeps the wah together. The wah sits after the ring modulator and before the orchestra effect; the volume after the orchestra effect, on both outputs.

The track's fader is the volume.

## How it works

The voice is solved from its circuit, part by part, rather than imitated. See [the circuit voices' solvers](page:theory/circuit-voices).

Each channel's oscillator is a capacitor charged at a rate linear in the key voltage and emptied at once: an ideal falling ramp, its reset a band-limited step (BLEP: Stilson and Smith 1996, "Alias-Free Digital Synthesis of Classic Analog Waveforms"). The pulse's edges take band-limited steps too, each at its exact time within its sample, and the triangle is the ramp folded. See [band-limited steps](page:theory/band-limited-steps). The sine's transistor pair and both filters run at twice the sample rate and are filtered back down. See [oversampling](page:theory/oversampling). The PWM oscillators, the sub oscillator and the ring modulator's carrier are free-running ramps of the same kind.

Each filter is a two-integrator loop whose integrators saturate, a high pass, band pass and low pass at once (Zavalishin 2012, "The Art of VA Filter Design"): $\dot{bp} = \omega V_s \tanh(hp / V_s)$, $\dot{lp} = \omega V_s \tanh(bp / V_s)$, $hp = x - lp - bp / Q$, with $V_s$ 5 V. Each sample is solved by Newton's method, each integrator by the trapezoidal rule. The eight voices' filters of one kind run side by side, one lane a voice and channel. See [the state-variable filter](page:theory/state-variable-filter).

Each envelope is a capacitor slewed toward its target through a saturating amplifier, so its stages run nearly straight and bend at their ends. Each amplifier is linear in its control. The ring modulator multiplies by a sine. The wah is two all-pass stages in a loop, which peak where they turn the phase half round, each solved per sample (Zavalishin 2012).

The orchestra effect's bucket brigade is taken as its analog filters around a delay: its input and output filters run at the sample rate, and the delay is read between samples by a Kaiser-windowed sinc. See [the interpolator](page:theory/interpolator).

The circuit's values come from its service manual and owner's manual and from its chips' data sheets.
