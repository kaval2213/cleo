# Brigliadoro

Brigliadoro is an acoustic drum kit sample player of 41 lines: kicks, snares, toms, hi-hats and cymbals, each played in the ways a drummer plays it (centre, off-centre, rimshot, cross-stick, muted, flam, buzz; closed, half open, open), recorded from one kit of the CC0 library Virtuosity Drums. Each hit is the kit's kick, snare and overhead microphones mixed at equal level, so every line sounds in the same room with the same balance. Each line has its own MIDI key and plays its recordings at four levels; the drums were recorded at many strengths and the hats and cymbals with several takes of each, which Brigliadoro plays in turn so that a repeated hit does not sound mechanical. The lines play the hits of the pattern's 16 steps, or MIDI notes, and their sum is stereo and not clipped.

## The panel

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Brigliadoro has no factory patterns; both can be undone.

**Lines.** The drum grid: a row a line against the pattern's 16 steps, scrolled by its scroll bar; a drag on its bottom edge shows more or fewer rows.

- A cell shows its hit's level, 0 (no hit) to 4. A click raises the level by one, a right click or Mod+click lowers it, both round from 4 to 0 and back; a drag carries the new level along the row or the column it moves in. Each gesture is one undo step.
- A click on a line's name mutes it, a right click or Mod+click makes it solo. While any line is solo only the solo lines play, else every line that is not muted; this holds for MIDI hits too.
- Right of the steps, each line's own Pitch and Decay, as sliders: a drag of 128 points crosses the range. Their values play every hit of the line whose step has no value of its own. Both can be learnt and automated, and the piano roll's control lanes list them as "Snare 1 · Pitch".
- Under the grid, the lane of the selected line's per-step values, Pitch or Decay as its chooser says, a bar a step. A step's value overrides the line's own for that step's hit; a drag moves it one position a point.

Pitch is a transposition $p$ in semitones, from −12 to +12, 0 by default; as a position $t$ from 0 to 1 (a step's value divided by 127) it is $p = 24\,t - 12$.

Decay is a position from 0 to 127, 64 by default, shown as the time constant of the sound's fall:

$$\tau = -\frac{1}{44100 \ln d}, \quad d = 0.99 + 0.00999\,\frac{\ln(1 + c\,t)}{\ln(1 + c)}, \quad c = 2.148 \cdot 10^{9}$$

from 2.26 ms at 0 through 69.0 ms at 64 to 2.27 s at 127. The curve is bunched towards the long end: a quarter of the way already reaches 30 ms, so the lower part sets short, dry hits and the top lets a sound ring out.

## The lines

<lines module="brigliadoro"/>

Each line has one MIDI key: General MIDI's percussion key where General MIDI names the instrument (the bass drums on 35 and 36, the rim on 37, the snares on 38 and 40, the closed, pedal and open hats on 42, 44 and 46, the toms on 45 and 48, the crash on 49, the ride on 51 and its bell on 53, the flat ride on 59 and played as a crash on 57), the others from key 82 upwards in the table's order, up to 107. A note off does nothing: every hit plays to its end.

**Levels.** A step's level 1 to 4 chooses both the recording and the loudness. The kick, the hats and the cymbals were recorded at three or four strengths with several takes of each: a line recorded at $n$ strengths, soft to loud, plays strength $1 + \operatorname{round}\left((\ell - 1)(n - 1) / 3\right)$ at level $\ell$, so level 1 is the softest recording and level 4 the loudest. The snares and toms were recorded as a ladder of 8 to 36 single hits from soft to loud; the ladder is cut into four bands at MIDI velocities 32, 64 and 96, and each band's hits are its level's takes, each kept at its own recorded loudness, so the hand's variation stays. The recording gives the timbre and the level the loudness: each level sounds 6 dB under the next,

$$g_\ell = G \cdot 2^{\ell - 4} \cdot \frac{L_n}{L_k},$$

with $G$ the line's gain and $L_k$ the loudness of the strength $k$ that level $\ell$ plays (the median over its takes of the loudest 50 ms; for a ladder, the median over its band). An added articulation takes the gain of the line of the same drum or cymbal, so the kit keeps the balance the drummer played. A MIDI note of velocity $v$ plays the strength of level $\lceil v / 32 \rceil$ (1–32 level 1, 33–64 level 2, 65–96 level 3, 97–127 level 4) at the gain $g_4\,v / 127$.

**Takes.** Each strength keeps every take recorded of it, and a line plays them in turn, one a hit. The turn is counted per line and strength and starts again whenever the transport starts and at the start of an export, so a render repeats exactly.

**Pitch and Decay are taken at the hit.** A hit reads its step's values, or the line's own, when it starts; moving them later changes the next hit, not the sounding one.

**Retrigger.** A hit on a line that still sounds fades the old sound out over 1 ms while the new one starts at its own time. A line holds two sounds; a third hit inside the fade drops the older fading one.

**Choke group.** The six hats cut each other's ring as a hi-hat does, ranked from closed to open: Pedal hat 0, Closed hat 1, Half-open hat 2, Three-quarter hat 3, Open hat and Splash hat 4. A hit fades every sounding hat of a higher rank over 1 ms: a closed hat stops an open one ringing, while an open hit leaves a closed one alone, and the open and splash hats, of the same rank, never fade each other.

**The output.** The lines are summed per channel and not clipped; Brigliadoro has no pan of its own beyond the overhead microphones' stereo picture (the mixer strip pans). The loudest lines peak around +17 dBFS at level 4 (the rim), short transients at the loudness of the others, so a busy pattern may need the strip's level lowered.

## How it works

Each take is stored as 16-bit samples with its scale, at its recording's rate of 48000 Hz, and shared by every Brigliadoro in the song. A sound reads its take at

$$\rho\,\frac{s}{f_s} \text{ frames a sample}, \quad \rho = 2^{p / 12},$$

with $s$ the take's rate and $f_s$ the device's, so a take of another rate is converted as it plays and keeps its pitch at every device rate. The read is a Kaiser-windowed sinc interpolator, which keeps a transposed take's highs and folds no images back into the audible band. See [the interpolator](page:theory/interpolator).

The sound's envelope starts at 1 at the hit, without an attack, since the recording has its own, and is multiplied each sample by $e^{-1 / (\tau f_s)}$, so a decay takes the same time at every sample rate. A sound ends at its take's last frame or where the envelope falls below $2^{-17}$ (−102 dB), at exactly 0. The fades of a retrigger and of a choke are raised cosines, $\frac{1}{2}\left(1 + \cos \pi x\right)$ over 1 ms, which leave no click.
