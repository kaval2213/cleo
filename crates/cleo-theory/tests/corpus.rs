use std::path::Path;

use midly::{MidiMessage, Smf, TrackEventKind};

fn tracks_with_notes(smf: &Smf) -> usize {
    smf.tracks
        .iter()
        .filter(|track| {
            track.iter().any(|event| {
                matches!(
                    event.kind,
                    TrackEventKind::Midi {
                        message: MidiMessage::NoteOn { .. },
                        ..
                    }
                )
            })
        })
        .count()
}

#[test]
fn exported_works_have_a_track_per_part() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("content");
    let manifest =
        std::fs::read_to_string(content.join("manifest.tsv")).expect("content/manifest.tsv");
    for row in manifest.lines().skip(1) {
        let fields: Vec<&str> = row.split('\t').collect();
        let (stem, _extension) = fields[0]
            .rsplit_once('.')
            .expect("a corpus path has an extension");
        let path = content.join("out").join(stem.replace('/', "_") + ".mid");
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let smf = Smf::parse(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let parts: usize = fields[3].parse().expect("the parts column is a count");
        assert_eq!(tracks_with_notes(&smf), parts, "{}", path.display());
    }
}
