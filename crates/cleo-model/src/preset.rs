//! The `.cleopreset` file: one preset of one module, to move it between songs.

use crate::file::{parse, to_ron};
use crate::{Error, write_file};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

const FORMAT: &str = "cleo-preset";
/// The version this build writes and the newest it reads.
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct PresetFile {
    format: String,
    version: u32,
    module: String,
    name: String,
    values: BTreeMap<String, f32>,
}

impl Default for PresetFile {
    fn default() -> Self {
        Self {
            format: String::new(),
            version: VERSION,
            module: String::new(),
            name: String::new(),
            values: BTreeMap::new(),
        }
    }
}

/// Writes a preset of the module `module_id`, its `values` by parameter id, as a whole new file.
pub fn save_preset(
    path: &Path,
    module_id: &str,
    name: &str,
    values: &BTreeMap<String, f32>,
) -> Result<(), Error> {
    let file = PresetFile {
        format: FORMAT.to_owned(),
        version: VERSION,
        module: module_id.to_owned(),
        name: name.to_owned(),
        values: values.clone(),
    };
    write_file(path, |out| out.write_all(to_ron(&file).as_bytes()))
}

/// The name and the values by parameter id of the preset in the file, which must be one of the
/// module `module_id`. The values are as written: unknown ids and the edge rule are the module's.
pub fn open_preset(path: &Path, module_id: &str) -> Result<(String, BTreeMap<String, f32>), Error> {
    let damaged = |reason: String| Error::Damaged {
        path: path.to_owned(),
        reason,
    };
    let bytes = fs::read(path).map_err(|source| Error::Read {
        path: path.to_owned(),
        source,
    })?;
    let text = String::from_utf8(bytes).map_err(|error| damaged(error.to_string()))?;
    let (value, _version) = parse(path, &text, FORMAT, VERSION, || Error::NotAPreset {
        path: path.to_owned(),
    })?;
    let file = PresetFile::deserialize(value).map_err(|error| damaged(error.to_string()))?;
    if file.module != module_id {
        return Err(Error::OtherModule {
            path: path.to_owned(),
            found: file.module,
            expected: module_id.to_owned(),
        });
    }
    Ok((file.name, file.values))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writing::tests::TempDir;

    fn values() -> BTreeMap<String, f32> {
        BTreeMap::from([("level".to_owned(), 0.25), ("cutoff".to_owned(), 0.1)])
    }

    #[test]
    fn preset_round_trip() {
        let dir = TempDir::new();
        let path = dir.0.join("warm.cleopreset");
        save_preset(&path, "probe", "Warm \"pad\"", &values()).unwrap();
        let (name, read) = open_preset(&path, "probe").unwrap();
        assert_eq!(name, "Warm \"pad\"");
        assert_eq!(read, values());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("format: \"cleo-preset\""), "{text}");
    }

    #[test]
    fn preset_of_another_module_is_refused_naming_both() {
        let dir = TempDir::new();
        let path = dir.0.join("warm.cleopreset");
        save_preset(&path, "chorus", "Warm", &values()).unwrap();
        let error = open_preset(&path, "compressor").unwrap_err();
        assert!(
            matches!(
                &error,
                Error::OtherModule { found, expected, .. }
                    if (found == "chorus")
                    && (expected == "compressor")
            ),
            "{error}",
        );
        let message = error.to_string();
        assert!(
            message.contains("chorus") && message.contains("compressor"),
            "{message}",
        );
    }

    #[test]
    fn a_song_or_a_newer_preset_is_refused() {
        let dir = TempDir::new();
        let path = dir.0.join("odd.cleopreset");
        fs::write(&path, "(format: \"cleo-song\")").unwrap();
        assert!(matches!(
            open_preset(&path, "probe"),
            Err(Error::NotAPreset { .. }),
        ));
        fs::write(
            &path,
            "\u{feff}(format: \"cleo-preset\", version: 2, module: \"probe\")",
        )
        .unwrap();
        assert!(matches!(
            open_preset(&path, "probe"),
            Err(Error::NewerVersion {
                found: 2,
                supported: 1,
                ..
            }),
        ));
    }
}
