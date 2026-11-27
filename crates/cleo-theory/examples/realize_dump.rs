//! Prints the realization of every test progression for `tools/oracle.py realize-check`:
//! one line per voicing, `name, chord index, bass, tenor, alto, soprano`.

use std::error::Error;
use std::path::Path;

use cleo_theory::realize::{self, Ranges};
use cleo_theory::roman::{self, Chord};
use cleo_theory::{Key, PitchClass, romantext};

const FIXTURES: [&str; 3] = ["blues", "modulation", "siciliana"];

fn main() -> Result<(), Box<dyn Error>> {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let mut progressions: Vec<(String, Vec<Chord>)> = Vec::new();
    for name in FIXTURES {
        let text = std::fs::read_to_string(data.join(format!("romantext/{name}.rntxt")))?;
        let chords = romantext::parse(&text).0.chords()?;
        progressions.push((
            name.to_owned(),
            chords.iter().filter_map(|timed| timed.chord).collect(),
        ));
    }
    let table = std::fs::read_to_string(data.join("progressions.tsv"))?;
    for (line, row) in table.lines().enumerate() {
        let fields: Vec<&str> = row.split('\t').collect();
        let [tonic, mode, figures] = fields[..] else {
            return Err(format!("progressions.tsv line {} has not three fields", line + 1).into());
        };
        let key = Key {
            tonic: PitchClass::new(tonic.parse()?).ok_or("tonic above 11")?,
            minor: mode == "minor",
        };
        let chords = figures
            .split(' ')
            .map(|figure| roman::parse(figure, key))
            .collect::<Result<_, _>>()?;
        progressions.push((format!("progressions:{line}"), chords));
    }
    for (name, chords) in progressions {
        let voicings = realize::realize(&chords, Ranges::CHORALE)
            .map_err(|error| format!("{name}: {error}"))?;
        for (index, [bass, tenor, alto, soprano]) in voicings.into_iter().enumerate() {
            println!("{name}\t{index}\t{bass}\t{tenor}\t{alto}\t{soprano}");
        }
    }
    Ok(())
}
