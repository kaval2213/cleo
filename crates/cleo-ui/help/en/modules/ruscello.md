# Ruscello

Ruscello is a sample sequencer of four rows. Its patterns are four bars long, 64 sixteenths, and each row holds cells: a cell plays a song sample from its step, at the sample's own pitch, stretched to fill the cell's length at the song's tempo. The four rows are summed, a mono sample on both channels, at unity and not clipped. Ruscello takes no MIDI notes.

## The panel

**Pattern.** The 64 patterns, A11 to D44. A click selects one: at once while the song is stopped, at the next bar while it plays. Clear and Restore both empty the selected pattern, since Ruscello has no factory patterns; both can be undone.

**Cells** is the grid: the pattern's 64 sixteenths from left to right, all shown, a line every beat and a darker one every bar, and the four rows from top to bottom. The bar under the grid marks the playing step. A cell is a block from its step over its length, or over its sample's duration at the song's tempo when it has no length; its height shows its volume, its sample's name is written inside, and its transpose at the top right when not 0. A sample still loading reads "loading…", a missing one is drawn in the error colour.

- A click selects a cell; it is outlined.
- Drag a cell's right edge to set its length, from one sixteenth to the grid's end; drag its top edge to set its volume, up louder.
- Drag a cell's body to move it to another step or row, or hold Mod to copy it there. The cell leaves its place only when you let go over the grid; Escape, or letting go outside the grid, keeps it where it was. A cell dropped on another replaces it.
- Delete removes the selected cell. The right click offers Sample properties…, Natural length (the cell plays its sample's own duration) and Remove.
- Drop sample files, from the browser or your file manager, or steps dragged from Memoria's take view, on the grid: the first lands at the step and row under the pointer, the next in the rows below it, and those past the last row are left out. A new cell has volume 15 and no transpose; its length is the sample's beats when the file gives them and they fit the pattern, else none. A file that cannot be read shows why and is left out.

Every change on the grid is one undo step.

**Transpose** is a keyboard of two octaves around middle C: the selected cell's transpose is the key picked, from −12 to +12 semitones. It is not an undo step, and it is disabled while no cell is selected.

## Cells

A cell holds a sample, a length, a volume and a transpose.

- **Length** is the sixteenths the sample fills, 1 to 64. With a length, Ruscello stretches the sample to end exactly where its length does, whatever the song's tempo, following tempo changes as they come. Without one, the sample plays at its own speed and for its own duration.
- **Volume** is a position $v$ from 0 to 15, with the gain

$$g = 2^{(v - 9)/6} \cdot 10^{G/20}$$

$G$ the sample's own gain in dB from its properties: very nearly $v - 9$ dB, so 15 is +6.0 dB, 9 unity, 4 −5.0 dB and 0 −9.0 dB. A new cell has 15; the grid drags it from 4 to 15. A change while the cell sounds glides over 20 ms.
- **Transpose** is $n$ semitones, −12 to +12. It changes the pitch and keeps the duration; a change while the cell sounds acts within 20 ms.

A cell sounds until its sample ends or the row's next cell starts, whatever its length: a cell shorter than its sample's stretched duration does not cut it, and a longer one leaves silence after it. A new cell on a sounding row fades the old sound out over 1 ms and starts at its own step at once; a sample's end and Stop fade out over 1 ms too. Play starts the cells from the play cursor's step.

## Time stretching

The pitch a sample is read at is its own, moved by the transpose and its fine tune $d$ in cents (its properties):

$$\rho = 2^{d/1200} \cdot 2^{n/12}$$

as a ratio to the sample's own speed. Where the cell's length asks for another speed than $\rho$, Ruscello stretches the sample without changing that pitch: it reads it in overlapping pieces of 40 ms, each at the pitch, and chooses where each piece is read from so that it joins its neighbour smoothly, never further than 10 ms from where the length asks. A sample at its own tempo and pitch plays exactly as it is. A strong stretch, the cell's length below 0.7 or above 1.4 of the sample's own duration at the song's tempo, or a transpose beyond ±6 semitones, can smear an attack over up to 40 ms.

## Following Beatrice

While its track follows Beatrice, Ruscello moves each sample that has a key (its properties, with pitch shifting on) by the distance from that key to the chord's, folded into −7 to +4 semitones so the shift stays small: a sample in C plays 4 semitones up on an E chord, but 5 down on a G chord and 7 down on an F chord. The cell's transpose adds to it. A sample without a key keeps its pitch. While the track does not follow Beatrice, every sample keeps its own key.
