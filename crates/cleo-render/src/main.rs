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
//! take = { wav = "take.wav", steps = 128 }
//! score = [{ sixteenth = 0, step = 0, steps = 32 }]
//! ```
//!
//! A parameter at time 0 is the module's value from its start, over the preset's; a later one
//! moves it as the panel would. A hit goes into a drum machine's pattern 0 (its line by id),
//! with any of the line's step values 0–127 by id, the line's id before it left out (`pitch`, or
//! `cutoff` for `noise-1-cutoff`); with any hit the transport plays from the start, a step every
//! sixteenth at the case's tempo.
//!
//! A take is Memoria's sample of that many steps, its path from the case file's folder; a run of
//! the score plays its steps from `step` at the song sixteenths from `sixteenth`, and with a take
//! the transport plays as with hits.
//!
//! `cleo-render presets <module>` lists the module's factory presets, `index<TAB>group<TAB>name`
//! a line.

use cleo_module::{Block, Event, EventKind, Midi, SampleData, SampleSettings, Setup, Transport};
use cleo_modules::{MemoriaEntry, ModuleState};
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
    take: Option<Take>,
    #[serde(default)]
    score: Vec<Run>,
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
struct Take {
    wav: PathBuf,
    steps: u32,
}

#[derive(Debug, Deserialize)]
struct Run {
    sixteenth: u32,
    step: u32,
    steps: u32,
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
    if let (Some(take), Some(folder)) = (&mut case.take, Path::new(case_path).parent()) {
        take.wav = folder.join(&take.wav);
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
    if !case.hit.is_empty() {
        write_hits(&mut state, &case.hit)?;
    }
    let samples: Vec<_> = (case.take.iter())
        .map(|take| write_take(&mut state, take, &case.score))
        .collect::<Result<_, _>>()?;
    let playing = !case.hit.is_empty() || case.take.is_some();
    if playing {
        events.extend(steps(case));
    }
    events.sort_by_key(|&(frame, later, _)| (frame, later));

    let mut module = state.build(&Setup {
        fs,
        max_block: BLOCK,
        settings: vec![SampleSettings::default(); samples.len()],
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

/// Play at frame 0, then a step every sixteenth of the case.
fn steps(case: &Case) -> impl Iterator<Item = (usize, bool, EventKind)> {
    let sixteenth = 15.0 / case.tempo;
    let fs = f64::from(case.rate);
    let play = (0, false, EventKind::Play);
    let steps = (0..(case.seconds / sixteenth).ceil() as u32).map(move |n| {
        let step = EventKind::Step {
            bar: (n / 16) as u16,
            sixteenth: (n % 16) as u8,
            sequence: false,
        };
        ((f64::from(n) * sixteenth * fs).round() as usize, true, step)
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

/// The take as Memoria's song sample 1, playing at the score's runs; its data for the build.
fn write_take(
    state: &mut ModuleState,
    take: &Take,
    runs: &[Run],
) -> Result<Arc<SampleData>, String> {
    let ModuleState::Memoria(memoria) = state else {
        return Err(format!("{} plays no take", state.module_type().id));
    };
    let data = cleo_formats::read_sample(&take.wav)
        .map_err(|error| error.to_string())?
        .data;
    let takes = BTreeMap::from([(1, take.steps)]);
    for run in runs {
        let entries: Vec<Option<MemoriaEntry>> = (run.step..run.step + run.steps)
            .map(|step| Some(MemoriaEntry { take: 1, step }))
            .collect();
        memoria.write_steps(run.sixteenth, &entries, &takes);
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
             take = {{ wav = {path:?}, steps = 4 }}\n\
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
