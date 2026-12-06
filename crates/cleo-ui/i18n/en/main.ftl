## Main window

panel-browser = Browser
panel-rack = Rack
panel-tracks = Tracks
track-beatrice = Beatrice
track-time-in = Zoom in (Alt+wheel)
track-time-out = Zoom out (Alt+wheel)
track-rows-in = Taller rows (Alt+Shift+wheel)
track-rows-out = Lower rows (Alt+Shift+wheel)
track-overview = Overview
track-selection = { $name }, { $bars ->
    [one] bar { $first }
   *[other] bars { $first }–{ $last }
} of { $tracks ->
    [one] 1 track
   *[other] { $tracks } tracks
}
track-arm = MIDI
track-arm-label = Arm MIDI
track-follow = Follow
track-follow-label = Follow Beatrice
track-channel = MIDI channel
track-channel-all = All
bars-mute = Mute
bars-unmute = Unmute
bars-static = Begin static recording
bars-static-end = End static recording
static-strip = Static recording: a control or pattern you set is written into the selected bars
static-end = End
key-set = Key set to { $key }
key-use = Use { $key } instead
key-not-found = No key found, Beatrice unchanged
key-no-free-pattern = Key { $key } found, no free Beatrice pattern
key-major = { $tonic } major
key-minor = { $tonic } minor
bars-edit = Edit
bars-set-tempo = Set tempo…
bars-set-length = Set length…
bars-colour = Colour
bars-create-sequence = Create MIDI sequence
bars-convert = Convert to MIDI
bars-export-range = Export range…
bars-fit = Fit
bars-tempo = Tempo of the bars (BPM)
bars-length = Length of the bars (sixteenths)
tab-mixer = Mixer
tab-piano-roll = Piano roll
piano-grid = Grid
piano-grid-bar = Bar
piano-previous = Previous
piano-next = Next
piano-history = History
piano-track = Track
piano-sequence = { $track } · MIDI { $bar }
piano-pattern = { $track } · Pattern { $pattern }
piano-draw = Draw
piano-erase = Erase
piano-select = Select
piano-velocity = Velocity
piano-lane = { $track } · { $lane }
piano-lanes = Lane
piano-lane-none = None
piano-mixer-automation = Mixer automation
piano-messages = MIDI messages
piano-controller = Controller { $number }
piano-other-controller = Other controller
piano-bend = Pitch bend
piano-pressure = Channel pressure
step-roll = Step roll
step-edit = Edit
step-link = Link
step-rows = Rows
pattern-octave = Octave
pattern-transpose = Transpose
chord-steps = Chord steps
chord-view = Chord view
chord-major = Major
chord-dominant-7th = Dominant 7th
chord-major-7th = Major 7th
chord-auto = Auto
chord-custom = Custom
chord-place = oct { $octave } · inv { $inversion }
chord-bass = { $bass ->
    [0] no bass
   *[other] bass { $bass }
}
chord-tooltip = { $name } · { $mode } · octave { $octave }, inversion { $inversion }, { $bass ->
    [0] no bass
    [1] bass 1 octave below
   *[other] bass { $bass } octaves below
}
chord-octave = Octave { $octave }
chord-inversion = Inversion { $inversion }
chord-bass-down = { $bass ->
    [0] None
    [1] 1 octave down
   *[other] { $bass } octaves down
}
group-pattern = Pattern
group-notes = Notes
group-chords = Chords
group-oscillator = Oscillator
group-oscillators = Oscillators
group-amplifier = Amplifier
group-filter = Filter
group-filter-envelope = Filter envelope
group-string = String
group-vibrato = Vibrato
group-wave = Wave
group-osc-1 = Osc 1
group-osc-2 = Osc 2
group-mix = Mix
group-amplifier-envelope = Amplifier envelope
group-lfo-1 = LFO 1
group-lfo-2 = LFO 2
group-pad = Pad
group-envelope = Envelope
group-noise = Noise
group-osc = Osc
group-record = Record
group-takes = Takes
group-controller = Controller
group-lfo = LFO
group-dco = DCO
group-hpf = HPF
group-vcf = VCF
group-vca = VCA
group-env = ENV
group-chorus = Chorus
switch-off = Off
switch-on = On
value-bars = { $count ->
    [0] Off
    [one] 1 bar
   *[other] { $count } bars
}
pad-mix = Mix
pad-tune-2 = Tune 2
pad-envelope = Envelope
pad-lfo = LFO
pad-wave-1 = Wave 1
pad-wave-2 = Wave 2
panel-fold = Fold
panel-unfold = Unfold
note-roll = Note roll
note-bars = Bars
note-values = Values
note-length = { $bars ->
    [one] 1 bar
   *[other] { $bars } bars
}
beatrice-wheel = Chord wheel
beatrice-steps = Steps
beatrice-step = Step { $step }: { $chord }
beatrice-step-octave = Step { $step }: { $chord }, octave up
drum-grid = Drum grid
drum-lines = Lines
drum-line-tooltip = { $line } · key { $key }
drum-hits = { $count ->
    [one] 1 hit
   *[other] { $count } hits
} in { $lines ->
    [one] 1 line
   *[other] { $lines } lines
}
drum-value = Value
lane-velocity = Velocity
lane-velocity-short = Vel
lane-vibrato = Vibrato
lane-vibrato-short = Vib
lane-accent = Accent
lane-accent-short = Acc
lane-volume = Volume
lane-volume-short = Vol
lane-cutoff = Cutoff
lane-cutoff-short = Cut
lane-balance = Balance
lane-balance-short = Bal
piano-selection = { $count ->
    [one] 1 note, { $low }
   *[other] { $count } notes, { $low } to { $high }
}, bar { $bar }
window-title = { $song } — Cleo
window-title-modified = • { $song } — Cleo

## Browser

browser-modules = Modules
browser-samples = Samples
browser-filter = Filter
browser-instruments = Instruments
browser-effects = Effects
browser-add-folder = Add folder…
browser-refresh = Refresh
browser-remove-folder = Remove
browser-listen = Listen
browser-stop = Stop
sample-broken = { $sample } (broken)
sample-unused = { $sample } (unused)
sample-broken-tooltip = Broken
sample-loading = loading…
sample-gone = (no sample)
sample-unused-tooltip = Unused
sample-users-tooltip = Played by { $tracks }
sample-properties = Properties…
sample-export = Export…
sample-locate = Locate…
sample-delete = Delete
sample-properties-title = Sample properties
sample-name = Name
sample-tempo = Tempo (BPM)
sample-steps = Length (sixteenths)
sample-fine-tune = Fine tune (cents)
sample-gain = Gain (dB)
sample-stretch = Time stretching
sample-pitch-shift = Pitch shifting
sample-key = Key
sample-key-none = None
sample-reset = Reset
sample-reset-tooltip = Back to the file's value
sample-rate = Rate
sample-hz = { $hz } Hz
sample-depth = Depth
sample-bits = { $bits }-bit
sample-float = 32-bit float
sample-channels = Channels
sample-duration = Duration
sample-seconds = { $seconds } s

## Song properties

song-properties-title = Song properties
song-title = Title
song-author = Author
song-author-info = About the author
song-email = E-mail
song-website = Website
song-style = Style
song-year = Year
song-comment = Comments
song-picture = Picture
song-picture-choose = Choose…
song-picture-remove = Remove
song-picture-refused = { $file } is not a PNG, JPEG or GIF picture; the song keeps its picture.
save-mode-title = Save mode
save-mode-include = Include the samples in the song
save-mode-compress = Compress them
missing-samples-title = Missing samples
missing-samples-none = Every sample of the song is found.
missing-samples-select = Select the file…
missing-samples-found-as = found as { $file }
missing-samples-use = Use
missing-samples-search = Search a folder…
missing-samples-searching = Searching { $folder }
missing-samples-ignore = Ignore
connections-title = Connections
connections-output-left = Output left
connections-output-right = Output right
connections-input-left = Input left
connections-input-right = Input right
connections-none = None
connections-gain = Input gains
connections-input = Input { $channel }
export-audio-title = Export audio
export-stems-title = Export stems
export-start = Start
export-end = End
export-format = Format
export-depth = Depth
export-bits = { $bits } bits
export-rate = Rate
export-rate-device = { $rate } Hz (the device's)
export-hz = { $rate } Hz
export-tracks = Tracks
export-export = Export
export-rendering = Rendering…

## Tool bar

edit-undo-step = Undo { $step }
edit-redo-step = Redo { $step }
tool-position = Position
tool-tempo = Tempo
tool-colour = Recording colour: { $colour }
colour-none = None
colour-blue = Blue
colour-red = Red
colour-green = Green
colour-yellow = Yellow
colour-purple = Purple
tool-key = Beatrice's key: { $key }
tool-cpu = CPU { $percent } %
tool-cpu-callback = Audio thread: { $percent } %
tool-cpu-worker = Worker { $worker }: { $percent } %
tool-xruns = Dropouts: { $count }
tool-xruns-reset = Click to count from zero

## Controls

control-default = Default
control-enter-value = Enter value…
control-enter-named = Enter { $name }…
control-learn = Learn MIDI…
control-forget = Forget MIDI
learned-any-channel = CC { $controller } on any channel
learned-channel = CC { $controller } on channel { $channel }
learn-on = On
learn-any = Any
learn-port = Input
learn-channel = Channel
learn-controller = Controller
learn-learn = Learn
pattern-chooser = { $track } · Pattern
pattern-letter = Letter { $letter }
pattern-first-digit = First digit { $digit }
pattern-second-digit = Second digit { $digit }
pattern-number = Pattern { $number }
pattern-clear = Clear
pattern-restore = Restore
preset-none = No preset
preset-save-as = Save as user preset…
preset-rename = Rename…
preset-delete = Delete
preset-save-file = Save preset file…
preset-load-file = Load preset file…
preset-name = Preset name
preset-link = Link
preset-link-label = Recall the preset as the pattern starts
name-field = Module name

## Scope

scope-title = Scope · { $point }
scope-master = Master
scope-pre = { $track } · Before the strip
scope-post = { $track } · After the strip
scope-input = { $track } · Input
scope-removed = Removed track
scope-view = View
scope-waveform = Waveform
scope-xy = Goniometer
scope-spectrum = Spectrum
scope-division = Time per division
scope-trigger = Trigger
scope-free = Free
scope-edge = Rising edge
scope-bar = Bar
scope-beat = Beat
scope-level = Level
scope-channels = Channels
scope-left = L
scope-right = R
scope-both = L and R
scope-mid = M
scope-side = S
scope-gain = Gain
scope-freeze = Freeze

## Mixer

strip-master = Master
strip-volume = Volume
strip-pan = Pan
strip-send-1 = Send 1
strip-send-2 = Send 2
strip-send-3 = Send 3
strip-bass = Bass
strip-medium = Medium
strip-treble = Treble
strip-frequency = Frequency
strip-group = Strip
strip-send-effect = { $send } effect
strip-send-none = None
strip-pre = Pre
strip-equaliser = Equaliser
strip-mute = Mute
strip-solo = Solo
strip-mute-short = M
strip-solo-short = S

## Dialogs

dialog-close = Close
dialog-ok = OK
dialog-cancel = Cancel
kind-information = Information
kind-question = Question
kind-warning = Warning
kind-error = Error
song-untitled = Untitled
save-first = Save the changes to { $song } first?
save-first-save = Save
save-first-dont-save = Don't save
unknown-modules = The song holds modules this version of Cleo does not know: { $modules }. Open it without them?
unknown-modules-open = Open without them
remove-module = Remove { $module }? Removing a module clears the undo history.
remove-module-remove = Remove
skipped = Imported { $bars ->
    [one] 1 bar
   *[other] { $bars } bars
}, { $skipped ->
    [one] 1 part
   *[other] { $skipped } parts
} skipped
skipped-copy = Copy
skipped-line = Line
skipped-token = Token
skipped-reason = Reason
skipped-copied = line { $line }: `{ $token }`: { $reason }
skip-tag = tag not read
skip-time-signature = time signature
skip-variant = variant reading
skip-repeat-ending = repeat ending
skip-measure-number = measure number
skip-copy = copy
skip-mark = repeat mark
skip-optional-key = optional key
skip-key-signature = key signature
skip-key = key
skip-beat = beat
skip-pivot = pivot chord
skip-figure = figure outside the subset
musicxml-moved = { $moved ->
    [one] 1 note
   *[other] { $moved } notes
} moved to the nearest sixteenth
assistant = Progression assistant
assistant-key = Key
assistant-major = Major
assistant-minor = Minor
assistant-figures = Figures
assistant-chords-per-bar = Chords per bar
assistant-unsupported = Not a supported figure: { $figure }
assistant-no-transition = No voice leading from { $from } to { $to }
assistant-no-voicing = No voicing for { $figure }
assistant-chords = Chords
assistant-parts = Parts
assistant-bass = Bass
assistant-tenor = Tenor
assistant-alto = Alto
assistant-soprano = Soprano
assistant-beatrice = Beatrice's steps
assistant-place = Place
assistant-play = Play
assistant-stop = Stop
delete-sample = Delete the sample { $sample }? { $tracks } will no longer play it.

## File dialogs

files-song = Cleo song
files-audio = Audio file
files-preset = Cleo preset
files-picture = Picture
files-all = All files
files-path = Path
files-open = Open
files-save = Save

## Failures

error-send-loop = The effect would feed its own send.
error-write = Could not write { $path }.
error-read = Could not read { $path }.
error-not-a-song = { $path } is not a Cleo song.
error-not-a-preset = { $path } is not a Cleo preset.
error-other-module = { $path } is a preset of { $found }, not of { $expected }.
error-newer-version = { $path } was written by a newer Cleo (version { $found }; this one reads up to { $supported }).
error-damaged-song = { $path } is damaged.
error-no-notes = The song has no notes to export.
error-fifth-voice = A note { $note } in { $track } at bar { $bar } would need a fifth voice.
error-below-c0 = A note { $note } in { $track } at bar { $bar } is below C0, which MusicXML cannot write.
error-no-free-pattern = No free Beatrice pattern for the 4 bars from bar { $bar }.
error-file = Could not use { $path }.
error-unknown-format = { $path } is not a file Cleo reads.
error-damaged-file = { $path } is a damaged { $format } file.
error-unsupported = { $path } is a { $format } file in { $coding }, which Cleo does not decode.
error-no-mp3-encoder = No MP3 encoder found: install lame or ffmpeg, or set the path to one in the settings.
error-mp3-encoder = The MP3 encoder { $program } failed.
memoria-pool-ran-out = { $track } stopped recording: the take came in faster than it could be stored. The take is kept up to there.

## Keys

action-play-stop = Play or stop
action-record = Record on or off
action-to-start = To start
action-back = Back
action-forward = Forward
action-loop = Loop
action-mute-bars = Mute the selected bars
action-static = Begin or end static recording
action-delete = Delete
action-left = Move left
action-right = Move right
action-up = Move up
action-down = Move down
action-new = New
action-open = Open
action-save = Save
action-save-as = Save as
action-song-properties = Song properties
action-quit = Quit
action-undo = Undo
action-redo = Redo
action-select-all = Select all
action-settings = Settings
action-help = Help
action-cut = Cut
action-copy = Copy
action-paste = Paste
key-map = Keys
key-map-press = Press a key…
key-map-taken = { $key } is taken by { $action }.
key-map-reset = Reset
clipboard-pattern = { $module } pattern
clipboard-lane = { $lane } values
clipboard-steps = { $module } steps

## Undo steps

undo-clear-pattern = Clear pattern { $pattern }
undo-reset-pattern = Restore pattern { $pattern }
undo-clear-all-patterns = Clear all patterns
undo-cut = Cut
undo-paste = Paste
undo-delete-bars = Delete bars
undo-delete-steps = Delete steps
undo-drop-samples = Drop { $count ->
    [one] 1 sample
   *[other] { $count } samples
} on Memoria
undo-import-key = Set the imported key
undo-import-romantext = Import RomanText
undo-use-key = Beatrice: use { $key }
undo-static = Static recording
undo-place-progression = Place progression
undo-draw-notes = Draw { $count ->
    [one] 1 note
   *[other] { $count } notes
}
undo-move-notes = Move { $count ->
    [one] 1 note
   *[other] { $count } notes
}
undo-resize-notes = Resize { $count ->
    [one] 1 note
   *[other] { $count } notes
}
undo-velocity-notes = Set velocity of { $count ->
    [one] 1 note
   *[other] { $count } notes
}
undo-delete-notes = Delete { $count ->
    [one] 1 note
   *[other] { $count } notes
}
undo-draw-hits = Draw hits on { $line }
undo-line-states = Mute or solo { $line }
undo-move-cell = Move cell
undo-copy-cell = Copy cell
undo-cell-length = Set cell length
undo-cell-volume = Set cell volume
undo-remove-cell = Remove cell
undo-add-samples = Add { $count ->
    [one] 1 sample
   *[other] { $count } samples
}
undo-load-left-deck = Load sample on left deck
undo-load-right-deck = Load sample on right deck

## Modules

module-rodomonte = Rodomonte
module-rodomonte-tooltip = A monophonic bass line synthesizer: one oscillator through a resonant low-pass
rodomonte-wave = Wave
rodomonte-wave-saw = Saw
rodomonte-wave-pulse = Pulse
rodomonte-width = Width
rodomonte-attack = Attack
rodomonte-decay = Decay
rodomonte-cutoff = Cutoff
rodomonte-resonance = Resonance
rodomonte-amount = Amount
rodomonte-mod-attack = Filter envelope attack
rodomonte-mod-decay = Filter envelope decay
module-ferrau = Ferrau
module-ferrau-tooltip = A monophonic plucked-string bass: a string tuned to every key, plucked by filtered noise
ferrau-attack-filter = Attack filter
ferrau-release-filter = Release filter
ferrau-vibrato-rate = Vibrato rate
module-angelica = Angelica
module-angelica-tooltip = A three-voice chord synthesizer: two detuned oscillators a voice through a resonant low-pass
angelica-wave = Wave
angelica-wave-saw = Saw
angelica-wave-pulse = Pulse
angelica-width = Width
angelica-decay = Decay
angelica-release = Release
angelica-cutoff = Cutoff
angelica-resonance = Resonance
angelica-amount = Amount
angelica-mod-attack = Filter envelope attack
angelica-mod-decay = Filter envelope decay
module-astolfo = Astolfo
module-astolfo-tooltip = A 16-voice wavetable synthesizer: two oscillators over families of waves, FM and sync, a multimode filter a voice
astolfo-osc1-family = Osc 1 family
astolfo-osc1-coarse = Osc 1 coarse
astolfo-osc1-fine = Osc 1 fine
astolfo-osc1-sync = Osc 1 sync to Osc 2
astolfo-osc2-family = Osc 2 family
astolfo-osc2-fm = Osc 2 FM from Osc 1
astolfo-pad-x = Wave X (Osc 1)
astolfo-pad-y = Wave Y (Osc 2)
astolfo-balance = Balance
astolfo-cutoff = Cutoff
astolfo-resonance = Resonance
astolfo-envelope-amount = Filter envelope amount
astolfo-keyboard = Keyboard tracking
astolfo-mode = Filter mode
astolfo-amp-attack = Amplifier envelope attack
astolfo-amp-decay = Amplifier envelope decay
astolfo-amp-sustain = Amplifier envelope sustain
astolfo-amp-release = Amplifier envelope release
astolfo-filter-attack = Filter envelope attack
astolfo-filter-decay = Filter envelope decay
astolfo-filter-sustain = Filter envelope sustain
astolfo-filter-release = Filter envelope release
astolfo-lfo1-rate = LFO 1 rate
astolfo-lfo1-amount = LFO 1 amount
astolfo-lfo1-wave = LFO 1 wave
astolfo-lfo1-destination = LFO 1 destination
astolfo-lfo2-rate = LFO 2 rate
astolfo-lfo2-amount = LFO 2 amount
astolfo-lfo2-wave = LFO 2 wave
astolfo-lfo2-destination = LFO 2 destination
astolfo-family-noise = Noise
astolfo-family-sines = Sines
astolfo-family-saws = Saws
astolfo-family-saw-octaves = Saw octaves
astolfo-family-pulses = Pulses
astolfo-family-organ = Organ
astolfo-family-bells = Bells
astolfo-family-registrations = Registrations
astolfo-family-strings-1 = Strings 1
astolfo-family-strings-2 = Strings 2
astolfo-family-strings-3 = Strings 3
astolfo-family-voices-1 = Voices 1
astolfo-family-voices-2 = Voices 2
astolfo-family-fm-1 = FM 1
astolfo-family-fm-2 = FM 2
astolfo-family-fm-3 = FM 3
astolfo-family-fm-4 = FM 4
astolfo-family-bass-1 = Bass 1
astolfo-family-bass-2 = Bass 2
astolfo-off = Off
astolfo-on = On
astolfo-mode-low-pass = Low pass
astolfo-mode-band-pass = Band pass
astolfo-mode-high-pass = High pass
astolfo-mode-notch = Notch
astolfo-lfo-sine = Sine
astolfo-lfo-square = Square
astolfo-lfo-falling = Falling
astolfo-lfo-rising = Rising
astolfo-lfo-random = Random
astolfo-destination-cutoff = Cutoff
astolfo-destination-volume = Volume
astolfo-destination-osc2-pitch = Osc 2 pitch
astolfo-destination-wave-x = Wave X
astolfo-destination-fm = FM
astolfo-destination-both-pitches = Both pitches
astolfo-destination-balance = Balance
astolfo-destination-osc1-pitch = Osc 1 pitch
astolfo-destination-wave-y = Wave Y
astolfo-destination-lfo1-rate = LFO 1 rate
module-armida = Armida
module-armida-tooltip = An 8-voice chord synthesizer: two oscillators and noise a voice, two envelopes, two LFOs and a modulation matrix into a multimode filter
armida-off = Off
armida-on = On
armida-filter-low-pass = Low pass
armida-filter-high-pass = High pass
armida-filter-band-pass = Band pass
armida-filter-bell = Bell
armida-filter-notch = Notch
armida-filter-ladder = Ladder
armida-envelope-hold = Hold
armida-envelope-loop = Loop
armida-envelope-one-shot = One shot
armida-lfo-sine = Sine
armida-lfo-falling = Falling saw
armida-lfo-rising = Rising saw
armida-lfo-square = Square
armida-lfo-logistic = Logistic
armida-bell-gain = Bell gain
armida-osc1-fine = Osc 1 fine
armida-osc1-coarse = Osc 1 coarse
armida-amp-decay = Amplifier envelope decay
armida-amp-sustain = Amplifier envelope sustain
armida-mod-attack = Modulation envelope attack
armida-mod-decay = Modulation envelope decay
armida-mod-sustain = Modulation envelope sustain
armida-mod-release = Modulation envelope release
armida-mod-start = Modulation envelope start level
armida-mod-peak = Modulation envelope peak level
armida-mod-end = Modulation envelope end level
armida-lfo2-rate = LFO 2 rate
armida-lfo1-rate = LFO 1 rate
armida-lfo2-width = LFO 2 width
armida-lfo1-width = LFO 1 width
armida-amp-env-osc1-pitch = Amplifier envelope to Osc 1 pitch
armida-amp-env-osc1-width = Amplifier envelope to Osc 1 width
armida-amp-env-osc1-level = Amplifier envelope to Osc 1 level
armida-amp-env-osc1-shape = Amplifier envelope to Osc 1 shape
armida-amp-env-osc2-pitch = Amplifier envelope to Osc 2 pitch
armida-amp-env-osc2-width = Amplifier envelope to Osc 2 width
armida-amp-env-osc2-level = Amplifier envelope to Osc 2 level
armida-amp-env-osc2-shape = Amplifier envelope to Osc 2 shape
armida-amp-env-cutoff = Amplifier envelope to cutoff
armida-amp-env-resonance = Amplifier envelope to resonance
armida-velocity-levels = Velocity to both levels
armida-velocity-cutoff = Velocity to cutoff
armida-mod-env-osc1-pitch = Modulation envelope to Osc 1 pitch
armida-mod-env-osc1-width = Modulation envelope to Osc 1 width
armida-mod-env-osc1-level = Modulation envelope to Osc 1 level
armida-mod-env-osc1-shape = Modulation envelope to Osc 1 shape
armida-mod-env-osc2-pitch = Modulation envelope to Osc 2 pitch
armida-mod-env-osc2-width = Modulation envelope to Osc 2 width
armida-mod-env-osc2-level = Modulation envelope to Osc 2 level
armida-mod-env-osc2-shape = Modulation envelope to Osc 2 shape
armida-mod-env-cutoff = Modulation envelope to cutoff
armida-mod-env-resonance = Modulation envelope to resonance
armida-lfo1-osc1-width = LFO 1 to Osc 1 width
armida-lfo1-osc1-level = LFO 1 to Osc 1 level
armida-lfo1-osc1-shape = LFO 1 to Osc 1 shape
armida-lfo1-osc2-width = LFO 1 to Osc 2 width
armida-lfo1-osc2-level = LFO 1 to Osc 2 level
armida-lfo1-osc2-shape = LFO 1 to Osc 2 shape
armida-lfo1-resonance = LFO 1 to resonance
armida-lfo1-lfo2-rate = LFO 1 to LFO 2 rate
armida-lfo1-lfo2-width = LFO 1 to LFO 2 width
armida-lfo2-osc1-pitch = LFO 2 to Osc 1 pitch
armida-lfo2-osc1-width = LFO 2 to Osc 1 width
armida-lfo2-osc1-level = LFO 2 to Osc 1 level
armida-lfo2-osc1-shape = LFO 2 to Osc 1 shape
armida-lfo2-osc2-pitch = LFO 2 to Osc 2 pitch
armida-lfo2-osc2-width = LFO 2 to Osc 2 width
armida-lfo2-osc2-level = LFO 2 to Osc 2 level
armida-lfo2-osc2-shape = LFO 2 to Osc 2 shape
armida-lfo2-cutoff = LFO 2 to cutoff
armida-lfo2-resonance = LFO 2 to resonance
armida-lfo2-lfo1-rate = LFO 2 to LFO 1 rate
armida-lfo2-lfo1-width = LFO 2 to LFO 1 width
armida-filter-mode = Filter mode
armida-sync = Osc 2 sync to Osc 1
armida-amp-mode = Amplifier envelope mode
armida-mod-mode = Modulation envelope mode
armida-lfo2-shape = LFO 2 shape
armida-lfo1-shape = LFO 1 shape
armida-key-tracking = Key tracking
armida-tempo-sync = LFO tempo sync
armida-mix-balance = Balance (Osc 1 share)
armida-mix-noise = Noise
armida-osc2-fine = Osc 2 fine
armida-osc2-coarse = Osc 2 coarse
armida-amp-release = Amplifier envelope release
armida-amp-attack = Amplifier envelope attack
armida-lfo1-cutoff = LFO 1 to cutoff
armida-lfo1-pitch = LFO 1 to both pitches
armida-osc1-shape = Osc 1 shape
armida-osc1-width = Osc 1 width
armida-osc2-shape = Osc 2 shape
armida-osc2-width = Osc 2 width
armida-cutoff = Cutoff
armida-resonance = Resonance

drum-pitch = Pitch
drum-decay = Decay
module-marfisa = Marfisa
module-marfisa-tooltip = A percussion sample player: 61 hand, orchestral and Latin percussion lines from CC0 libraries, each with velocity layers and alternating takes
marfisa-conga-1 = Conga 1
marfisa-conga-2 = Conga 2
marfisa-cabasa = Cabasa
marfisa-shaker = Shaker
marfisa-derbuka-1 = Derbuka 1
marfisa-derbuka-2 = Derbuka 2
marfisa-timbal-low = Timbal low
marfisa-timbal-high = Timbal high
marfisa-temple-block-low = Temple block low
marfisa-temple-block-high = Temple block high
marfisa-bongo-high = Bongo high
marfisa-bongo-low = Bongo low
marfisa-agogo-high = Agogo high
marfisa-agogo-low = Agogo low
marfisa-cowbell = Cowbell
marfisa-claves = Claves
marfisa-guiro-short = Guiro short
marfisa-guiro-long = Guiro long
marfisa-large-shaker = Large shaker
marfisa-tambourine = Tambourine
marfisa-triangle-mute = Triangle mute
marfisa-triangle-open = Triangle open
marfisa-vibraslap = Vibraslap
marfisa-sleigh-bells = Sleigh bells
marfisa-bell-tree = Bell tree
marfisa-whistle-short = Whistle short
marfisa-whistle-long = Whistle long
marfisa-cuica-open = Cuica open
marfisa-cuica-mute = Cuica mute
marfisa-cajon-high = Cajon high
marfisa-cajon-low = Cajon low
marfisa-frame-drum-low = Frame drum low
marfisa-frame-drum-low-mute = Frame drum low mute
marfisa-frame-drum-high = Frame drum high
marfisa-frame-drum-high-mute = Frame drum high mute
marfisa-slit-drum-low = Slit drum low
marfisa-slit-drum-high = Slit drum high
marfisa-clap = Clap
marfisa-solo-clap = Solo clap
marfisa-anvil = Anvil
marfisa-brake-drum = Brake drum
marfisa-ratchet = Ratchet
marfisa-ratchet-roll = Ratchet roll
marfisa-flexatone = Flexatone
marfisa-flexatone-slap = Flexatone slap
marfisa-slapstick = Slapstick
marfisa-finger-cymbals = Finger cymbals
marfisa-mark-trees = Mark trees
marfisa-gong = Gong
marfisa-timpani-low = Timpani low
marfisa-timpani-high = Timpani high
marfisa-concert-bass-drum = Concert bass drum
marfisa-concert-bass-drum-mute = Concert bass drum mute
marfisa-clash-cymbals = Clash cymbals
marfisa-clash-cymbals-choked = Clash cymbals choked
marfisa-suspended-cymbal-1 = Suspended cymbal 1
marfisa-suspended-cymbal-2 = Suspended cymbal 2
marfisa-concert-snare = Concert snare
marfisa-field-snare = Field snare
marfisa-tom-high = Tom high
marfisa-tom-low = Tom low
module-brigliadoro = Brigliadoro
module-brigliadoro-tooltip = An acoustic drum kit sample player: 41 kick, snare, tom, hi-hat and cymbal lines from a CC0 library, each with velocity layers and alternating takes
brigliadoro-bass-drum = Bass drum
brigliadoro-snare-1 = Snare 1
brigliadoro-snare-2 = Snare 2
brigliadoro-closed-hat = Closed hat
brigliadoro-rim = Rim
brigliadoro-open-hat = Open hat
brigliadoro-half-open-hat = Half-open hat
brigliadoro-tom-low = Tom low
brigliadoro-tom-high = Tom high
brigliadoro-ride = Ride
brigliadoro-crash = Crash
brigliadoro-bass-drum-snares-on = Bass drum, snares on
brigliadoro-tom-high-off-centre = Tom high off-centre
brigliadoro-tom-low-off-centre = Tom low off-centre
brigliadoro-tom-low-rimshot = Tom low rimshot
brigliadoro-tom-low-half-muted = Tom low half-muted
brigliadoro-tom-low-muted = Tom low muted
brigliadoro-tom-low-cross-stick = Tom low cross-stick
brigliadoro-snare-1-off-centre = Snare 1 off-centre
brigliadoro-snare-1-rimshot = Snare 1 rimshot
brigliadoro-snare-1-stick-shot = Snare 1 stick shot
brigliadoro-snare-1-stick-shot-2 = Snare 1 stick shot 2
brigliadoro-snare-1-half-muted = Snare 1 half-muted
brigliadoro-snare-1-muted = Snare 1 muted
brigliadoro-snare-1-flam = Snare 1 flam
brigliadoro-snare-1-buzz = Snare 1 buzz
brigliadoro-snare-2-off-centre = Snare 2 off-centre
brigliadoro-snare-2-cross-stick = Snare 2 cross-stick
brigliadoro-snare-2-stick-shot = Snare 2 stick shot
brigliadoro-snare-2-stick-shot-2 = Snare 2 stick shot 2
brigliadoro-snare-2-half-muted = Snare 2 half-muted
brigliadoro-snare-2-muted = Snare 2 muted
brigliadoro-snare-2-flam = Snare 2 flam
brigliadoro-snare-2-buzz = Snare 2 buzz
brigliadoro-pedal-hat = Pedal hat
brigliadoro-three-quarter-hat = Three-quarter hat
brigliadoro-splash-hat = Splash hat
brigliadoro-ride-bell = Ride bell
brigliadoro-flat-ride = Flat ride
brigliadoro-crash-sizzle = Crash sizzle
brigliadoro-flat-ride-crash = Flat ride crash
module-baiardo = Baiardo
module-baiardo-tooltip = A synthesised drum machine: four lines of noise through a resonant band-pass and four sines with a rising pitch envelope
baiardo-noise-1 = Noise 1
baiardo-noise-2 = Noise 2
baiardo-noise-3 = Noise 3
baiardo-noise-4 = Noise 4
baiardo-osc-1 = Osc 1
baiardo-osc-2 = Osc 2
baiardo-osc-3 = Osc 3
baiardo-osc-4 = Osc 4
baiardo-level = Level
baiardo-pan = Pan
baiardo-attack = Attack
baiardo-decay = Decay
baiardo-cutoff = Cutoff
baiardo-resonance = Resonance
baiardo-mod-attack = Mod attack
baiardo-mod-decay = Mod decay
baiardo-amount = Mod amount
baiardo-pitch = Pitch
module-rabicano = Rabicano
module-rabicano-tooltip = An analog drum machine: ten lines, each a circuit model of a classic drum machine's voice, from bass drum to cymbals
rabicano-bass = Bass
rabicano-snare = Snare
rabicano-tom-low = Low tom
rabicano-tom-high = High tom
rabicano-clap = Clap
rabicano-rim = Rim shot
rabicano-closed-hat = Closed hat
rabicano-open-hat = Open hat
rabicano-crash = Crash
rabicano-ride = Ride
module-scintilla = Scintilla
module-scintilla-tooltip = An analog drum machine: ten lines, each a circuit model of a classic drum machine's voice, from bass drum to cowbell and cymbal
scintilla-bass = Bass
scintilla-snare = Snare
scintilla-tom = Tom
scintilla-clap = Clap
scintilla-rim = Rim shot
scintilla-claves = Claves
scintilla-cowbell = Cowbell
scintilla-closed-hat = Closed hat
scintilla-open-hat = Open hat
scintilla-ride = Ride
module-memoria = Memoria
module-memoria-tooltip = An audio track: records its input in time with the song and plays the takes stretched to the song's tempo at their own pitch
memoria-thru = Thru
memoria-rec = Rec
memoria-mode = Mode
memoria-mode-mix = Mix
memoria-mode-erase = Erase
memoria-punch = Punch
memoria-punch-first = Punch first bar
memoria-punch-last = Punch last bar
memoria-input = Input
memoria-take-view = Take view
ruscello-cells = Cells
ruscello-transpose = Transpose
ruscello-properties = Sample properties…
ruscello-natural-length = Natural length
ruscello-remove = Remove

module-ruscello = Ruscello
module-ruscello-tooltip = A sample sequencer of four rows: each cell plays a sample at its pitch, stretched to its length at the song's tempo

module-fortuna = Fortuna
module-fortuna-tooltip = Two turntables and a crossfader: each record turns at the song's tempo and scratches under the hand
fortuna-left-pitch = Pitch
fortuna-right-pitch = Pitch
fortuna-left-motor = Motor
fortuna-right-motor = Motor
fortuna-left-loop-bars = Loop bars
fortuna-right-loop-bars = Loop bars
fortuna-crossfader = Crossfader
fortuna-left-turntable = Left turntable
fortuna-right-turntable = Right turntable
fortuna-left-deck = Left deck
fortuna-mixer = Mixer
fortuna-right-deck = Right deck
fortuna-no-sample = No sample

## Modules for the tests

module-probe = Probe
module-probe-tooltip = A test instrument: a tone and a pattern of steps
module-probe-effect = Probe effect
module-probe-effect-tooltip = A test effect: its input at a level
module-probe-drums = Probe drums
module-probe-drums-tooltip = A test drum machine: synthetic lines and a choke group
probe-level = Level
probe-shape = Shape
probe-shape-sine = Sine
probe-shape-square = Square
probe-shape-saw = Saw
module-margutte = Margutte
module-margutte-tooltip = A monophonic bass line synthesizer on a circuit model: a saw or square through a diode ladder low-pass, with accents and slides
margutte-waveform = Waveform
margutte-waveform-saw = Saw
margutte-waveform-square = Square
margutte-tuning = Tuning
margutte-cutoff = Cutoff
margutte-resonance = Resonance
margutte-env-mod = Env mod
margutte-decay = Decay
margutte-accent = Accent
module-erminia = Erminia
module-erminia-tooltip = A six-voice polyphonic synthesizer on a circuit model: a saw, a pulse and a sub square from one master clock, a four-pole low-pass and a chorus
erminia-bender = Bend
erminia-bend-dco = BEND SENS DCO
erminia-bend-vcf = BEND SENS VCF
erminia-octave = OCTAVE TRANSPOSE
erminia-octave-down = DOWN
erminia-octave-normal = NORMAL
erminia-octave-up = UP
erminia-lfo-trig = LFO TRIG
erminia-lfo-rate = RATE
erminia-lfo-delay = DELAY TIME
erminia-lfo-mode = TRIG MODE
erminia-lfo-mode-auto = AUTO
erminia-lfo-mode-man = MAN
erminia-range = RANGE
erminia-range-16 = 16'
erminia-range-8 = 8'
erminia-range-4 = 4'
erminia-dco-lfo = LFO
erminia-pwm = PWM
erminia-pwm-mode = PWM mode
erminia-pwm-mode-lfo = LFO
erminia-pwm-mode-man = MAN
erminia-pwm-mode-env = ENV
erminia-pulse = Pulse
erminia-saw = Saw
erminia-sub = Sub
erminia-sub-level = SUB
erminia-noise = NOISE
erminia-hpf = FREQ
erminia-hpf-0 = 0
erminia-hpf-1 = 1
erminia-hpf-2 = 2
erminia-hpf-3 = 3
erminia-vcf-freq = FREQ
erminia-vcf-res = RES
erminia-vcf-env = ENV
erminia-vcf-polarity = Polarity
erminia-vcf-polarity-plus = +
erminia-vcf-polarity-minus = −
erminia-vcf-lfo = LFO
erminia-vcf-kybd = KYBD
erminia-vca-mode = Mode
erminia-vca-mode-env = ENV
erminia-vca-mode-gate = GATE
erminia-vca-level = LEVEL
erminia-attack = A
erminia-decay = D
erminia-sustain = S
erminia-release = R
erminia-chorus-1 = I
erminia-chorus-2 = II
erminia-tune = TUNE
