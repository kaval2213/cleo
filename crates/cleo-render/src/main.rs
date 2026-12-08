//! Renders one module offline from a case file into a 32-bit float stereo WAV, so a module can
//! be heard against another rendering of the same notes and control moves.
//!
//! `cleo-render [--resources <dir>] <case.toml> <out.wav>`; a drum machine's takes come from
//! the resource folder, by default the workspace's `resources/`. A case, its times in seconds
//! from the start:
//!
//! ```toml
//! module = "rodomonte"
//! rate = 44100
//! seconds = 2.0
//! tempo = 120.0  # the default
//! preset = 3      # a factory preset's index, its values from the start; none by default
//! param = [{ at = 0.0, id = "cutoff", value = 64.0 }]
//! note = [{ at = 0.0, key = 36, velocity = 100, length = 0.2 }]
//! hit = [{ step = 4, line = "conga-1", level = 3, pitch = 0, decay = 127 }]
//! sample = { wav = "take.wav", steps = 128, key = 0, tempo = 120.0 }
//! score = [{ sixteenth = 0, step = 0, steps = 32 }]
//! cell = [{ step = 0, row = 0, length = 32, volume = 9, transpose = 7 }]
//! chord = [{ at = 0.0, key = 5 }]
//! midi = [{ at = 0.0, bytes = [176, 64, 127] }]
//!
//! [scratch.left]  # and right, crossfader: a bar's 256 entries, −1 empty
//! 1 = [88200.0, 88210.0, -1.0]
//! ```
//!
//! A parameter at time 0 is the module's value from its start, over the preset's; a later one
//! moves it as the panel would. A hit goes into a drum machine's pattern 0 (its line by id),
//! with any of the line's step values 0–127 by id, the line's id before it left out (`pitch`, or
//! `cutoff` for `noise-1-cutoff`); with any hit the transport plays from the start, a step every
//! sixteenth at the case's tempo.
//!
//! The sample is song sample 1, its path from the case file's folder, `key` its key (0 is C),
//! `tempo` its tempo, and with a sample the transport plays as with hits. For Memoria it is a
//! take of `steps` steps, and a run of the score plays its steps from `step` at the song
//! sixteenths from `sixteenth`; for Ruscello the cells go into pattern 0; Fortuna plays it on both
//! decks, with the scratch score. A chord is Beatrice's, sent as to a following module. A MIDI
//! message is any channel message by its bytes, as from a MIDI input; on its frame it comes
//! after a note's off and before a note's on.
//!
//! `cleo-render presets <module>` lists the module's factory presets, `index<TAB>group<TAB>name`
//! a line.

use cleo_module::{
    Block, Chord, Event, EventKind, Midi, SampleData, SampleSettings, Setup, Transport,
};
use cleo_modules::{MemoriaEntry, ModuleState, Pattern, RuscelloCell, ScratchScore};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const BLOCK: usize = 1024;

#[derive(Debug, Deserialize)]
struct Case {
    module: String,
    rate: u32,
    seconds: f64,
    #[serde(default = "default_tempo")]
    tempo: f64,
    preset: Option<usize>,
    #[serde(default)]
    param: Vec<ParamChange>,
    #[serde(default)]
    note: Vec<Note>,
    #[serde(default)]
    hit: Vec<Hit>,
    sample: Option<Sample>,
    #[serde(default)]
    score: Vec<Run>,
    #[serde(default)]
    cell: Vec<Cell>,
    #[serde(default)]
    chord: Vec<ChordChange>,
    #[serde(default)]
    midi: Vec<Message>,
    scratch: Option<ScratchScore>,
}

fn default_tempo() -> f64 {
    120.0
}

#[derive(Debug, Deserialize)]
struct ParamChange {
    at: f64,
    id: String,
    value: f32,
}

#[derive(Debug, Deserialize)]
struct Note {
    at: f64,
    key: u8,
    velocity: u8,
    length: f64,
}

#[derive(Debug, Deserialize)]
struct Hit {
    step: u16,
    line: String,
    level: u8,
    #[serde(flatten)]
    values: BTreeMap<String, u8>,
}

#[derive(Debug, Deserialize)]
struct Sample {
    wav: PathBuf,
    steps: Option<u32>,
    key: Option<u8>,
    tempo: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct Run {
    sixteenth: u32,
    step: u32,
    steps: u32,
}

#[derive(Debug, Deserialize)]
struct Cell {
    step: usize,
    row: usize,
    length: u8,
    volume: u8,
    transpose: i8,
}

#[derive(Debug, Deserialize)]
struct ChordChange {
    at: f64,
    key: u8,
}

#[derive(Debug, Deserialize)]
struct Message {
    at: f64,
    bytes: Vec<u8>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args: Vec<String> = std::env::args().collect();
    let mut resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources");
    if let Some(at) = args.iter().position(|arg| arg == "--resources") {
        let folder = args.get(at + 1).ok_or("--resources names a folder")?;
        resources = PathBuf::from(folder);
        args.drain(at..at + 2);
    }
    if let [_, command, module] = &args[..]
        && (command == "presets")
    {
        let state = ModuleState::new(module).ok_or_else(|| format!("no module {module}"))?;
        for (index, preset) in state.module_type().presets.iter().enumerate() {
            println!("{index}\t{}\t{}", preset.group, preset.name);
        }
        return Ok(());
    }
    let [_, case_path, out] = &args[..] else {
        return Err(
            "usage: cleo-render [--resources <dir>] <case.toml> <out.wav> | cleo-render presets \
             <module>"
                .into(),
        );
    };
    let mut case: Case = toml::from_str(&std::fs::read_to_string(case_path)?)?;
    if let (Some(sample), Some(folder)) = (&mut case.sample, Path::new(case_path).parent()) {
        sample.wav = folder.join(&sample.wav);
    }
    write(Path::new(out), case.rate, &render(&case, &resources)?)?;
    Ok(())
}

/// The case's frames, left and right interleaved; a line whose takes fail to load is silent,
/// its error printed.
fn apply_preset(state: &mut ModuleState, index: usize) -> Result<(), String> {
    let module_type = state.module_type();
    let preset = (module_type.presets.get(index))
        .ok_or_else(|| format!("{} has no preset {index}", module_type.id))?;
    for &(id, value) in preset.values {
        let index = (module_type.params.iter())
            .position(|desc| desc.id == id)
            .expect("a factory preset names its module's parameters");
        state.set_param(index, value);
    }
    Ok(())
}

fn render(case: &Case, resources: &Path) -> Result<Vec<f32>, String> {
    let mut state =
        ModuleState::new(&case.module).ok_or_else(|| format!("no module {}", case.module))?;
    let module_type = state.module_type();
    let fs = f64::from(case.rate);
    let frame = |seconds: f64| (seconds * fs).round().max(0.0) as usize;

    if let Some(index) = case.preset {
        apply_preset(&mut state, index)?;
    }

    // By frame, a note off before a note on of the same frame, so a repeated key restarts; with
    // hits, Play first and a step after the frame's parameters, as the engine sends them.
    let mut events: Vec<(usize, bool, EventKind)> = Vec::new();
    for change in &case.param {
        let index = (module_type.params.iter())
            .position(|desc| desc.id == change.id)
            .ok_or_else(|| format!("{} has no parameter {}", module_type.id, change.id))?;
        if frame(change.at) == 0 {
            state.set_param(index, change.value);
        } else {
            let kind = EventKind::Param {
                index: index as u16,
                value: change.value,
            };
            events.push((frame(change.at), true, kind));
        }
    }
    for message in &case.midi {
        let midi = Midi::decode(&message.bytes)
            .ok_or_else(|| format!("{:?} is no channel message", message.bytes))?;
        events.push((frame(message.at), true, EventKind::Midi(midi)));
    }
    events.extend(notes_and_chords(case));
    if !case.hit.is_empty() {
        write_hits(&mut state, &case.hit)?;
    }
    let (mut samples, mut settings) = (Vec::new(), Vec::new());
    if let Some(sample) = &case.sample {
        let data = write_sample(&mut state, sample, case)?;
        let each = SampleSettings {
            key: sample.key,
            tempo_bpm: sample.tempo,
            ..SampleSettings::default()
        };
        // One a sample id the module plays, as the model gives them: Fortuna's decks twice.
        for _ in state.sample_ids() {
            samples.push(Arc::clone(&data));
            settings.push(each);
        }
    }
    let playing = !case.hit.is_empty() || case.sample.is_some();
    if playing {
        events.extend(steps(case));
    }
    events.sort_by_key(|&(frame, later, _)| (frame, later));

    let mut module = state.build(&Setup {
        fs,
        max_block: BLOCK,
        settings,
        samples,
    });
    if let Some(table) = state.resources() {
        let (takes, errors) = cleo_model::load_takes(resources, table);
        for error in errors {
            eprintln!("{error}");
        }
        module.edit(state.takes_loaded(&takes));
    }
    let transport = Transport {
        tempo_bpm: case.tempo,
        playing,
        ..Transport::default()
    };
    let frames = frame(case.seconds);
    let mut out = Vec::with_capacity(2 * frames);
    let mut changed_params = vec![None; module_type.params.len()];
    let mut indicators = vec![0.0; module_type.indicators.len()];
    let mut next = 0;
    for start in (0..frames).step_by(BLOCK) {
        let end = (start + BLOCK).min(frames);
        let due = events[next..].partition_point(|&(frame, ..)| frame < end);
        let mut block_events: Vec<Event> = (events[next..next + due].iter())
            .map(|&(frame, _, kind)| Event {
                frame: frame - start,
                kind,
            })
            .collect();
        next += due;
        let (mut left, mut right) = (vec![0.0; end - start], vec![0.0; end - start]);
        module.process(&mut Block::new(
            &[],
            [&mut left, &mut right],
            transport,
            &mut block_events,
            &mut changed_params,
            &mut indicators,
        ));
        out.extend(left.iter().zip(&right).flat_map(|(&l, &r)| [l, r]));
    }
    Ok(out)
}

/// The notes, an off before an on of its frame, and the chords before a step of theirs.
fn notes_and_chords(case: &Case) -> Vec<(usize, bool, EventKind)> {
    let fs = f64::from(case.rate);
    let frame = |seconds: f64| (seconds * fs).round().max(0.0) as usize;
    let mut events = Vec::new();
    for note in &case.note {
        let (channel, key) = (0, note.key);
        let on = Midi::NoteOn {
            channel,
            key,
            velocity: note.velocity,
        };
        let off = Midi::NoteOff {
            channel,
            key,
            velocity: 64,
        };
        events.push((frame(note.at), true, EventKind::Midi(on)));
        events.push((frame(note.at + note.length), false, EventKind::Midi(off)));
    }
    for change in &case.chord {
        let chord = Chord {
            key: change.key,
            ..Chord::default()
        };
        events.push((frame(change.at), false, EventKind::Chord(Some(chord))));
    }
    events
}

/// Play at frame 0, then a step every sixteenth of the case, pattern 0's event before each bar's
/// first, as the engine sends them.
fn steps(case: &Case) -> impl Iterator<Item = (usize, bool, EventKind)> {
    let sixteenth = 15.0 / case.tempo;
    let fs = f64::from(case.rate);
    let play = (0, false, EventKind::Play);
    let steps = (0..(case.seconds / sixteenth).ceil() as u32).flat_map(move |n| {
        let frame = (f64::from(n) * sixteenth * fs).round() as usize;
        let bar = (n / 16) as u16;
        let pattern = EventKind::Pattern {
            index: 0,
            since: bar,
        };
        let step = EventKind::Step {
            bar,
            sixteenth: (n % 16) as u8,
            sequence: false,
        };
        let bar_start = (n % 16 == 0).then_some((frame, true, pattern));
        bar_start.into_iter().chain([(frame, true, step)])
    });
    std::iter::once(play).chain(steps)
}

/// The hits into the drum machine's pattern 0.
fn write_hits(state: &mut ModuleState, case_hits: &[Hit]) -> Result<(), String> {
    let mut pattern = state.pattern(0).ok_or("hits need a pattern module")?;
    let hits =
        (pattern.hits_mut()).ok_or_else(|| format!("{} plays no hits", state.module_type().id))?;
    for hit in case_hits {
        let line = (hits.lines().iter())
            .position(|line| line.id == hit.line)
            .ok_or_else(|| format!("{} has no line {}", state.module_type().id, hit.line))?;
        if (hit.step >= hits.steps())
            || (hit.level > 4)
            || (hit.values.values().any(|&value| value > 127))
        {
            return Err(format!("hit {hit:?} out of range"));
        }
        hits.set_level(hit.step, line, hit.level);
        for (name, &value) in &hit.values {
            let index = (hits.values(line).iter())
                .position(|desc| {
                    let short = desc
                        .id
                        .strip_prefix(&hit.line)
                        .and_then(|id| id.strip_prefix('-'));
                    (desc.id == name) || (short == Some(name))
                })
                .ok_or_else(|| format!("line {} has no step value {name}", hit.line))?;
            hits.set_value(hit.step, line, index, value);
        }
    }
    state.set_pattern(0, pattern);
    Ok(())
}

/// The sample as song sample 1: Memoria's take playing at the score's runs, the sample of
/// Ruscello's cells in pattern 0, or Fortuna's on both decks with the scratch score; its data.
fn write_sample(
    state: &mut ModuleState,
    sample: &Sample,
    case: &Case,
) -> Result<Arc<SampleData>, String> {
    let data = cleo_formats::read_sample(&sample.wav)
        .map_err(|error| error.to_string())?
        .data;
    match state {
        ModuleState::Memoria(memoria) => {
            let steps = sample.steps.ok_or("Memoria's take needs its steps")?;
            let takes = BTreeMap::from([(1, steps)]);
            for run in &case.score {
                let entries: Vec<Option<MemoriaEntry>> = (run.step..run.step + run.steps)
                    .map(|step| Some(MemoriaEntry { take: 1, step }))
                    .collect();
                memoria.write_steps(run.sixteenth, &entries, &takes);
            }
        }
        ModuleState::Ruscello(_) => {
            let Some(Pattern::Ruscello(mut pattern)) = state.pattern(0) else {
                unreachable!("Ruscello's patterns are its grids")
            };
            for cell in &case.cell {
                if (cell.step >= cleo_modules::RUSCELLO_STEPS)
                    || (cell.row >= cleo_modules::RUSCELLO_ROWS)
                {
                    return Err(format!("cell {cell:?} out of the grid"));
                }
                let placed = RuscelloCell {
                    sample: 1,
                    length: cell.length,
                    volume: cell.volume,
                    transpose: cell.transpose,
                };
                pattern.set_cell(cell.step, cell.row, Some(placed));
            }
            state.set_pattern(0, Pattern::Ruscello(pattern));
        }
        ModuleState::Fortuna(fortuna) => {
            for deck in 0..2 {
                fortuna.set_deck(deck, Some(1));
            }
            fortuna.set_score(case.scratch.clone().unwrap_or_default());
        }
        _ => return Err(format!("{} plays no sample", state.module_type().id)),
    }
    Ok(Arc::new(data))
}

fn write(path: &Path, rate: u32, samples: &[f32]) -> Result<(), hound::Error> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for &sample in samples {
        writer.write_sample(sample)?;
    }
    writer.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_case_writes_one_second_of_zeros() {
        let case: Case =
            toml::from_str("module = \"rodomonte\"\nrate = 44100\nseconds = 1.0").expect("a case");
        let path = std::env::temp_dir().join(format!("cleo-render-{}.wav", std::process::id()));
        write(
            &path,
            case.rate,
            &render(&case, Path::new("")).expect("rendered"),
        )
        .expect("written");
        let mut reader = hound::WavReader::open(&path).expect("readable");
        let spec = reader.spec();
        let samples: Vec<f32> = (reader.samples::<f32>())
            .map(|sample| sample.expect("a sample"))
            .collect();
        std::fs::remove_file(&path).expect("removed");
        assert_eq!((spec.channels, spec.sample_rate), (2, 44100));
        assert_eq!(reader.duration(), 44100, "one second");
        assert!(samples.iter().all(|&x| x == 0.0), "silent");
    }

    #[test]
    fn notes_and_moves_land_on_their_frames() {
        let case: Case = toml::from_str(
            "module = \"rodomonte\"\nrate = 48000\nseconds = 0.5\n\
             param = [{ at = 0.0, id = \"cutoff\", value = 127.0 }, \
                      { at = 0.3, id = \"cutoff\", value = 0.0 }]\n\
             note = [{ at = 0.1, key = 36, velocity = 127, length = 0.1 }]",
        )
        .expect("a case");
        let out = render(&case, Path::new("")).expect("rendered");
        assert_eq!(out.len(), 2 * 24000);
        let first = out.iter().position(|&x| x != 0.0).expect("the note sounds");
        assert_eq!(first / 2, 4800, "from its frame");
    }

    #[test]
    fn a_hit_sounds_from_its_step() {
        let case: Case = toml::from_str(
            "module = \"probe-drums\"\nrate = 48000\nseconds = 1.0\n\
             hit = [{ step = 4, line = \"sine\", level = 4, pitch = 127 }]",
        )
        .expect("a case");
        let out = render(&case, Path::new("")).expect("rendered");
        let first = out.iter().position(|&x| x != 0.0).expect("the hit sounds");
        assert_eq!(first / 2, 4 * 6000, "a sixteenth at 120 BPM is 6000 frames");
    }

    #[test]
    fn a_hit_sets_its_line_values_by_name() {
        let render_with = |values: &str| {
            let text = format!(
                "module = \"baiardo\"\nrate = 44100\nseconds = 0.3\n\
                 hit = [{{ step = 0, line = \"noise-1\", level = 4{values} }}]"
            );
            render(&toml::from_str(&text).expect("a case"), Path::new(""))
        };
        let low = render_with(", cutoff = 0, decay = 127").expect("rendered");
        let high = render_with(", cutoff = 127").expect("rendered");
        assert_ne!(low, high, "the cutoff reaches the noise line");
        assert!(
            render_with(", pitch = 0").is_err(),
            "a noise line has no pitch"
        );
    }

    #[test]
    fn a_take_plays_its_score_runs() {
        // Four steps of 6000 frames, each its own level: (step + 1) / 10.
        let path =
            std::env::temp_dir().join(format!("cleo-render-take-{}.wav", std::process::id()));
        let levels: Vec<f32> = (0..24000).map(|i| (i / 6000 + 1) as f32 / 10.0).collect();
        write(
            &path,
            48000,
            &levels.iter().flat_map(|&x| [x, x]).collect::<Vec<_>>(),
        )
        .expect("written");
        let text = format!(
            "module = \"memoria\"\nrate = 48000\nseconds = 0.5\n\
             sample = {{ wav = {path:?}, steps = 4 }}\n\
             score = [{{ sixteenth = 0, step = 2, steps = 2 }}]"
        );
        let out = render(&toml::from_str(&text).expect("a case"), Path::new("")).expect("rendered");
        std::fs::remove_file(&path).expect("removed");
        let at = |frame: usize| out[2 * frame];
        assert!(
            (at(3000) - 0.3).abs() < 1e-3,
            "step 2 at sixteenth 0: {}",
            at(3000)
        );
        assert!(
            (at(9000) - 0.4).abs() < 1e-3,
            "step 3 at sixteenth 1: {}",
            at(9000)
        );
        assert_eq!(at(20000), 0.0, "silent past the run");
    }

    #[test]
    fn a_cell_sounds_from_its_step_and_follows_the_chord() {
        let path =
            std::env::temp_dir().join(format!("cleo-render-cell-{}.wav", std::process::id()));
        let sine: Vec<f32> = (0..24000)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / 48000.0).sin() / 2.0)
            .collect();
        write(
            &path,
            48000,
            &sine.iter().flat_map(|&x| [x, x]).collect::<Vec<_>>(),
        )
        .expect("written");
        let render_with = |chord: &str| {
            let text = format!(
                "module = \"ruscello\"\nrate = 48000\nseconds = 0.5\n\
                 sample = {{ wav = {path:?}, key = 0 }}\n\
                 cell = [{{ step = 2, row = 1, length = 0, volume = 9, transpose = 0 }}]\n{chord}"
            );
            render(&toml::from_str(&text).expect("a case"), Path::new("")).expect("rendered")
        };
        let plain = render_with("");
        let followed = render_with("chord = [{ at = 0.0, key = 7 }]");
        std::fs::remove_file(&path).expect("removed");
        let first = plain
            .iter()
            .position(|&x| x != 0.0)
            .expect("the cell sounds");
        assert_eq!(first / 2, 2 * 6000, "from its step");
        assert_ne!(plain, followed, "the chord transposes the keyed sample");
    }

    #[test]
    fn a_scratch_score_holds_the_left_deck() {
        // A ramp of one second: the frame a deck reads is its level.
        let path =
            std::env::temp_dir().join(format!("cleo-render-deck-{}.wav", std::process::id()));
        let ramp: Vec<f32> = (0..48000).map(|i| i as f32 / 48000.0).collect();
        write(
            &path,
            48000,
            &ramp.iter().flat_map(|&x| [x, x]).collect::<Vec<_>>(),
        )
        .expect("written");
        let render_with = |scratch: &str| {
            let text = format!(
                "module = \"fortuna\"\nrate = 48000\nseconds = 0.5\n\
                 sample = {{ wav = {path:?}, tempo = 120.0 }}\n\
                 param = [{{ at = 0.0, id = \"crossfader\", value = 0.0 }}]\n{scratch}"
            );
            render(&toml::from_str(&text).expect("a case"), Path::new("")).expect("rendered")
        };
        let held = format!("[scratch.left]\n0 = {:?}\n", vec![12000.0; 256]);
        let (motor, scratched) = (render_with(""), render_with(&held));
        std::fs::remove_file(&path).expect("removed");
        let at = |out: &[f32]| out[2 * 21600];
        assert!(
            (at(&motor) - 0.45).abs() < 1e-3,
            "the motor turns the record: {}",
            at(&motor)
        );
        assert!(
            (at(&scratched) - 0.25).abs() < 1e-3,
            "the score holds it at frame 12000: {}",
            at(&scratched)
        );
    }

    #[test]
    fn a_pitch_bend_message_moves_atlante_s_pitch() {
        // VOICE INIT is a sine; BEND RANGE 2, so the bend's top is two semitones up.
        let rising_crossings = |midi: &str| {
            let text = format!(
                "module = \"atlante\"\nrate = 48000\nseconds = 1.0\n{midi}\n\
                 note = [{{ at = 0.0, key = 69, velocity = 100, length = 1.0 }}]"
            );
            let out =
                render(&toml::from_str(&text).expect("a case"), Path::new("")).expect("rendered");
            let left: Vec<f32> = out.iter().step_by(2).skip(24000).copied().collect();
            left.windows(2)
                .filter(|pair| (pair[0] < 0.0) && (pair[1] >= 0.0))
                .count() as f64
        };
        let plain = rising_crossings("");
        let bent = rising_crossings("midi = [{ at = 0.0, bytes = [224, 0, 127] }]");
        assert!((plain - 220.0).abs() <= 1.0, "A4 over 0.5 s: {plain}");
        let semitones = 12.0 * (bent / plain).log2();
        assert!(
            (semitones - 2.0).abs() < 0.05,
            "two semitones up: {semitones}"
        );
        let refused = toml::from_str(
            "module = \"atlante\"\nrate = 48000\nseconds = 0.1\n\
                                      midi = [{ at = 0.0, bytes = [240, 1] }]",
        )
        .expect("a case");
        assert!(
            render(&refused, Path::new("")).is_err(),
            "no channel message"
        );
    }

    #[test]
    fn a_preset_sets_its_values_before_the_case_params() {
        let note = "note = [{ at = 0.0, key = 60, velocity = 100, length = 0.2 }]";
        let render_with = |extra: &str| {
            let text =
                format!("module = \"astolfo\"\nrate = 44100\nseconds = 0.3\n{extra}\n{note}");
            render(&toml::from_str(&text).expect("a case"), Path::new("")).expect("rendered")
        };
        let plain = render_with("");
        let bell = render_with("preset = 23");
        assert_ne!(plain, bell, "the preset changes the sound");
        let override_all = (cleo_modules::ModuleState::new("astolfo")
            .unwrap()
            .module_type()
            .params
            .iter())
        .map(|desc| {
            format!(
                "{{ at = 0.0, id = \"{}\", value = {:?} }}",
                desc.id, desc.default
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
        let back = render_with(&format!("preset = 23\nparam = [{override_all}]"));
        assert_eq!(plain, back, "the case's params come after the preset");
    }
}
