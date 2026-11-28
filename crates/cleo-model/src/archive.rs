//! The `.cleo` song: a zip archive of `song.ron` deflated beside its picture stored.

use crate::file::{picture_entry, song_from_ron, song_to_ron};
use crate::samples::{SaveMode, Stored, export_embedded, stored};
use crate::{Error, Location, Song, write_file};
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const SONG: &str = "song.ron";

/// Writes the song as a whole new file, so a failed save keeps the old one; the samples it
/// includes are then the song's own. By path, the song's own samples are first exported beside
/// it and are then those files'.
pub fn save_song(path: &Path, song: &mut Song, mode: SaveMode) -> Result<(), Error> {
    if mode == SaveMode::ByPath {
        export_embedded(song, path)?;
    }
    let options = |method| SimpleFileOptions::default().compression_method(method);
    let dir = std::path::absolute(path)
        .ok()
        .and_then(|path| path.parent()?.canonicalize().ok());
    let stored = stored(song, mode, dir.as_deref());
    write_file(path, |file| {
        let mut zip = ZipWriter::new(file);
        zip.start_file(SONG, options(CompressionMethod::Deflated))?;
        zip.write_all(song_to_ron(song, &stored).as_bytes())?;
        // Pictures and audio are compressed already, or barely deflate.
        if let Some(picture) = &song.info.picture {
            zip.start_file(picture_entry(picture), options(CompressionMethod::Stored))?;
            zip.write_all(picture)?;
        }
        for (id, stored) in &stored {
            if let Stored::Entry(name) = stored {
                zip.start_file(name, options(CompressionMethod::Stored))?;
                song.samples[id].write_entry(mode, &mut zip)?;
            }
        }
        zip.finish()?;
        Ok(())
    })?;
    for (id, stored) in &stored {
        if let Stored::Entry(_) = stored {
            song.samples
                .get_mut(id)
                .expect("stored is by the song's ids")
                .location = Location::Embedded;
        }
    }
    Ok(())
}

/// The song in the file and the ids of the modules it skipped, which this build does not know.
pub fn open_song(path: &Path) -> Result<(Song, Vec<String>), Error> {
    let read_error = |source| Error::Read {
        path: path.to_owned(),
        source,
    };
    let not_a_song = || Error::NotASong {
        path: path.to_owned(),
    };
    let damaged = |reason: String| Error::Damaged {
        path: path.to_owned(),
        reason,
    };
    let file = File::open(path).map_err(read_error)?;
    let mut archive = ZipArchive::new(BufReader::new(file)).map_err(|error| match error {
        ZipError::Io(source) => read_error(source),
        _ => not_a_song(),
    })?;
    // `\` read as `/`, as some Windows tools write it; a folder's name ends in `/`, so it is
    // never one asked for.
    let names: Vec<Option<String>> = (0..archive.len())
        .map(|index| {
            let name = archive.name_for_index(index)?.ok()?;
            Some(name.replace('\\', "/"))
        })
        .collect();
    let mut entry = |name: &str| {
        let Some(index) = names
            .iter()
            .position(|other| other.as_deref() == Some(name))
        else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        (archive.by_index(index).map_err(io::Error::from))
            .and_then(|mut file| file.read_to_end(&mut bytes))
            .map_err(|error| damaged(error.to_string()))?;
        Ok(Some(bytes))
    };
    let text = entry(SONG)?.ok_or_else(not_a_song)?;
    let text = String::from_utf8(text).map_err(|error| damaged(error.to_string()))?;
    song_from_ron(path, &text, entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::full_song;
    use crate::writing::tests::TempDir;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and the rest";

    /// The every-field song with a picture.
    fn fixture_song() -> Song {
        let mut song = full_song();
        song.info.picture = Some(PNG.to_vec());
        song
    }

    fn fixture_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/song-v1.cleo")
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, bytes) in entries {
            if name.ends_with(['/', '\\']) {
                zip.add_directory(*name, SimpleFileOptions::default())
                    .unwrap();
            } else {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(bytes).unwrap();
            }
        }
        zip.finish().unwrap();
    }

    #[test]
    fn saved_song_opens_as_it_was() {
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        save_song(&path, &mut fixture_song(), SaveMode::Include).unwrap();
        assert_eq!(open_song(&path).unwrap(), (fixture_song(), Vec::new()));
        let mut archive = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let methods: Vec<(String, CompressionMethod)> = (0..archive.len())
            .map(|index| {
                let file = archive.by_index(index).unwrap();
                (file.name().unwrap().into_owned(), file.compression())
            })
            .collect();
        assert_eq!(
            methods,
            [
                ("song.ron".to_owned(), CompressionMethod::Deflated),
                ("picture.png".to_owned(), CompressionMethod::Stored),
            ],
        );
    }

    #[test]
    fn picture_is_named_by_its_content() {
        assert_eq!(picture_entry(PNG), "picture.png");
        assert_eq!(picture_entry(b"GIF89a"), "picture.gif");
        assert_eq!(picture_entry(b"\xff\xd8\xff\xe0"), "picture.jpg");
    }

    #[test]
    fn backslash_entry_names_are_read() {
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        let text = song_to_ron(&fixture_song(), &BTreeMap::new()).replacen(
            "picture.png",
            "art/picture.png",
            1,
        );
        write_zip(
            &path,
            &[
                ("art\\", b""),
                ("art\\picture.png", PNG),
                ("notes.txt", b"ignored"),
                ("song.ron", text.as_bytes()),
            ],
        );
        assert_eq!(open_song(&path).unwrap().0, fixture_song());
    }

    #[test]
    fn not_a_zip_is_not_a_cleo_song() {
        let dir = TempDir::new();
        let text = dir.0.join("text.cleo");
        std::fs::write(&text, song_to_ron(&Song::new(120), &BTreeMap::new())).unwrap();
        let no_song = dir.0.join("no-song.cleo");
        write_zip(&no_song, &[("picture.png", PNG)]);
        for path in [text, no_song] {
            assert!(
                matches!(open_song(&path), Err(Error::NotASong { path: named }) if named == path),
                "{}",
                path.display(),
            );
        }
        let missing = dir.0.join("missing.cleo");
        assert!(matches!(open_song(&missing), Err(Error::Read { .. })));
    }

    #[test]
    fn version_1_fixture_loads() {
        assert_eq!(
            open_song(&fixture_path()).unwrap(),
            (fixture_song(), Vec::new()),
        );
    }

    /// Run once by hand when the fixture is first made; an older version's fixture is never
    /// rewritten, since the migration tests read it as that version wrote it.
    #[test]
    #[ignore = "writes the committed fixture"]
    fn write_version_1_fixture() {
        std::fs::create_dir_all(fixture_path().parent().unwrap()).unwrap();
        save_song(&fixture_path(), &mut fixture_song(), SaveMode::Include).unwrap();
    }
}
