# Beatrice

Beatrice is the song's chord sequence: the key that every track set to follow her plays in. She sounds nothing herself; a follower transposes its notes to her playing step, each module by its own rule, which its page describes. Open her window from the key button in the tool bar, which shows her key at the play position.

## Patterns and steps

Beatrice has 64 patterns, A11 to D44, of 8 steps each. A step is half a bar: a key, C to B, major or minor, and an octave switch. So a pattern spans four bars: bar $b$ of the song plays step $2\,(b \operatorname{mod} 4) + h$ of her pattern there, $h$ 0 for the bar's first half and 1 for its second. A bar of 8 sixteenths or fewer plays only its first half's step.

A new song's patterns are all C major at octave 0, so a follower plays its notes as written.

## The window

**Pattern.** The 64 patterns. A click selects one: at once while the song is stopped, at the next bar while it plays; while it plays, the queued pattern blinks until it starts. Clear sets every step of the selected pattern to C minor at octave 0, Restore back to C major; both can be undone.

**The wheel.** The 12 major keys on the outer ring, a fifth apart clockwise, their relative minors on the inner ring. A press on a chord sets the selected step to it, and its release moves the selection to the next step, so eight presses write a pattern. The middle names the chord under the pointer; the selected step's chord is marked, the playing step's lit.

**The steps.** The pattern's 8 steps from top to bottom, each named by its chord; a click selects a step. The LED beside a step switches its octave: a follower plays that step an octave higher.

Keyboard: up and down select a step, left and right move its chord a fifth, Enter turns it into its relative minor or major (C and Am), O switches its octave. Editing steps cannot be undone; the window shows and edits the selected pattern.

## The pattern score

Beatrice has a row in the track view below the tracks, and her pattern score works like a module's: each bar may name the pattern that starts there, and a pattern plays on until the next bar that names another. Before her score's first entry she plays her selected pattern.

While the song records, a pattern selected while it plays is written at the bar where it starts, and the playing pattern is written every four bars where the score is empty. In static recording, selecting a pattern writes it into every selected bar. Bars of her row can be copied, cut and pasted like a track's.

## Follow

Every track whose module can follow her has a Follow switch on its track header. On, the module takes her steps as the song plays: at each half bar, and at the play position when the song starts or jumps, so a follower started mid-pattern plays in key at once. Off, the module plays untransposed, as in C major at octave 0. The switch is saved with the song and is not an undo step.
