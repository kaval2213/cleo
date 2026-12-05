# Memoria

Memoria is an audio track. It records its input in time with the song, a take at a time, and plays the takes back where the song's score places them, stretched to the song's tempo at their own pitch. Its output is the takes and, with Thru on, the input, at unity and not clipped.

## The panel

**Record.**

- **Rec** arms a recording. Its LED blinks while Memoria waits for the take to start and is lit while it records. A take starts at a bar start: with Punch off, the first bar start after the bar Rec was armed in, or the first bar start after Play when it was armed while the song was stopped; with Punch on, the punch's first bar. It ends when the song stops, when the position jumps, at the end of the punch's last bar, or when Rec goes off. One arming records one take: when it ends Rec goes off, and the take is placed in the score from the step it started on. A song always opens with Rec off.
- **Thru** adds the input to the output, so you hear what you play; switching it fades the input in or out over 20 ms.
- **Mode.** In Mix, the take records the input together with what Memoria plays at that moment, so an overdub keeps the old take and adds to it. In Erase, the take records the input alone, and the playback fades out over 5 ms as the take starts and stays silent until it ends.
- **Input** opens the input selector: the driver inputs that feed Memoria's left and right channels. Their gains are in Settings › Connections.

**Takes** is the take view: the song's sixteenths from left to right, the left channel's lane above the right one's (a mono take draws both), each sixteenth showing the part of its take the score plays there, with a line where a take starts and ends; a take being recorded grows from its first step as it records, over what the score held there. A line marks every eighth, a darker one every bar, numbered from 1. The strip on top shows the punch's bars, in the accent colour while Punch is on and dimmed while it is off; an arrow at the view's edge points to a punch out of sight. On the strip, drag a punch edge to move it by bars (the punch keeps at least one bar), click inside the punch to turn Punch on or off, click elsewhere for a one-bar punch there, or Shift+click to extend the punch from its nearer edge to the clicked bar; all of these but the inside click turn Punch on, and none is an undo step. On the lanes, press and drag to select sixteenths; drag a selection edge to move it, or Shift+click to extend the selection from its nearer edge. Dragging past the view's left or right edge scrolls it, the edge following the pointer. Once you press on the view, the edit keys act on its selection: Copy copies the selected steps, Cut copies and clears them, Paste writes the copied steps from the selection's start and selects them, and Delete clears the selected steps; the right click offers the same four. Cut, Paste and Delete are undo steps. Steps pasted past the song's last bar are dropped. Drop sample files, from the browser or your file manager, on the lanes to place them: while you drag, a band shows the steps the first file will fill from the sixteenth under the pointer, and dragging near the view's left or right edge scrolls it. The files are placed one after the other, each over its beats when the file gives them, else over its length at the song's tempo, as one undo step; a file that cannot be read shows why and is left out. The scroll bar under it scrolls the song's 400 bars; Alt and the wheel zoom from 2 to 16 bars. While the song plays, the view turns to the play cursor's page as soon as the cursor leaves it; scrolling stops that, and Play or arming Rec starts it again.

## Takes

A take is kept in the song as a sample of 32-bit floating point at the device's rate, neither rounded nor clipped, so an overdub louder than full scale keeps its peaks. It is named after the track, "Voice", then "Voice_2" and so on.

Each take knows how many sixteenths it spans. When the song's tempo differs from the one it was recorded at, Memoria stretches it to keep it on its sixteenths, without changing its pitch: it reads the take in overlapping pieces of 40 ms and chooses where each piece is read from so that it joins its neighbour smoothly, never further than 10 ms from where the score asks. A take at its own tempo plays exactly as recorded. A strong stretch, below 0.7 or above 1.4 of the recorded tempo, can smear an attack over up to 40 ms.

Where the score jumps to another take or another part of a take, the old read and the new one cross over 5 ms; a take that starts or ends, an empty step, and Stop fade in or out over 5 ms.

## Latency

A sound played into the input reaches Memoria later than the song it was played to: the time the audio device takes to deliver the output and to capture the input. Memoria records against a copy of the song's transport delayed by that time, so a take lines up with what you heard while you played, and in Mix the playback it records is the one you heard, delayed by the same time.
