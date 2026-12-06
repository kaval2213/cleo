# Fortuna

Fortuna is two turntables and a crossfader. Each deck plays a song sample as a record: a motor turns it in time with the song, your hand or a MIDI controller holds and scratches it, and the platter's weight carries it between them. The sample is read where the record stands, so its speed is its pitch, and it loops: past its end the record reads its beginning again. The two decks meet at the crossfader; their sum, a mono sample on both channels, is at unity and not clipped. Fortuna takes no MIDI notes.

## The panel

**Left deck** and **Right deck**, the right one mirrored:

- **Pitch**, the slider at the deck's outer edge, sets the motor's speed (below). Its value reads in semitones; a double click sets it back to the middle, the sample's own speed.
- **The record** turns as the deck plays: its mark shows a turn, 2 s of the sample. A press grabs it and stops it, as a hand on vinyl does; drag up to turn it forwards and down to turn it backwards, a five-hundredth of a turn a point, and drag sideways to move the crossfader from where it was, 0.01 a point, right towards the right deck. A ring at the record's edge shows the grip while you hold it; let go and the motor takes it again. Mod+click learns the deck's turntable from a MIDI controller (below). Drop a sample file, from the browser or your file manager, on a record to load it on that deck, as one undo step; a file that cannot be read shows why and loads nothing. A record without a sample is an empty platter.
- **Motor** switches the deck's motor on and off.
- **Loop bars** restarts the sample every so many bars (below), Off by default.
- The **sample's name** under the deck opens its properties, where its tempo and gain are set; "No sample" while the deck has none.

**Mixer.** The **Crossfader** between the decks (below).

## The motor and the pitch

While the song plays and a deck's motor is on, and neither your hand, a controller nor the scratch score holds its record, the record turns at

$$u = p \cdot \frac{T}{T_s}$$

times the sample's own speed, $T$ the song's tempo and $T_s$ the sample's tempo from its properties; a sample without a tempo plays at $p$ times its own speed. A loop with a tempo therefore plays at the song's tempo, and changing the song's tempo changes its pitch with it: Fortuna is a turntable, not a time stretch. A sample at any rate plays at its own pitch.

The pitch $p$ comes from the slider's position $t$, 0 to 1:

$$p = 1.25^{\,2t - 1}$$

from 0.8 to 1.25, 3.86 semitones each way. The middle is exactly the sample's own speed on both decks, so two loops of the same tempo stay together. A move of the slider glides over 20 ms.

The record follows the motor, the hand and the score through the platter's inertia, as a heavy platter would: a sudden jump of the hand is followed half way in 61 ms and 90 % of the way in 148 ms, without overshoot. A motor switched on brings the record to its speed within about a quarter of a second. When the motor stops turning the record, because Motor goes off or the song stops, the record slows down and stays where it comes to rest.

The record is read band-limited up to four times the sample's speed, so fast scratches stay clean; faster still, the read aliases. Its level is the sample's gain from its properties.

## The hand and the MIDI controller

A turn of the record is 2 s of the sample, 1.998 s exactly. While you hold a record, it goes where your hand puts it, a five-hundredth of a turn a point dragged, through the platter's inertia: drag quickly and the sample plays fast, stand still and it falls silent.

Mod+click on a record learns its turntable, and Mod+click on the crossfader learns the crossfader; the MIDI dialog names them Crossfader, Left turntable and Right turntable. A controller's first value grabs the record where it is; each step from that value moves it 13.6 ms of the sample (600 frames at 44.1 kHz); half a second after the controller's last value, the record is let go and the motor takes it again. A controller does not take a record your hand holds.

## Loop bars

With Loop bars at $N$, 1 to 16, the deck starts its sample again at every $N$-th bar counted from the song's first: while the motor turns the record by itself, the deck fades out over the last 1 ms before the bar and starts the sample's first sample exactly on the bar, keeping its speed. So a sample longer or shorter than $N$ bars, or played at another pitch, comes back on the bar. A record held by your hand, a controller or the score does not restart. Off plays the sample round and round.

## The crossfader

The crossfader's position $c$, 0 to 1, weighs the left deck by

$$\cos\frac{\pi c}{2}$$

and the right deck by $\sin\frac{\pi c}{2}$: an equal-power law, both decks −3 dB in the middle, and at each end the other deck exactly silent. A move goes there over 1 ms, so a cut stays quick without a click.

## Recording a scratch

While the song records, each record your hand or a controller holds writes its position into the scratch score, sixteen entries a sixteenth, and the crossfader writes its position after you move it. When the song plays them back, a deck with recorded entries is held by the score: the record moves from each entry's position straight to the next one's, through the platter's inertia, so a scratch replays as you played it; where the entries end, the motor takes the record again. A deck you do not hold while recording keeps playing what was recorded before, so you can record the two decks one after the other. A recorded crossfader position moves the crossfader. The score is kept in the song with the sample's positions, a recorded position reached the shorter way round the loop.

The crossfader and the turntables are also learnable controls, so the song's recording writes their controllers' moves into the track's control lanes as well; a turntable's lane replays as its controller.
