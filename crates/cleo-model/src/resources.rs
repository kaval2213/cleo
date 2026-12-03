//! The drum machines' takes in the resource folder: `resources.toml` names each file with its
//! SHA-256 and the scale of its `i16` samples, and each line's loudness per layer.

use crate::Error;
use cleo_formats::read_sample_bytes;
use cleo_module::{SampleData, Samples};
use cleo_modules::{Recorded, Takes};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

/// A module's tables in `resources.toml`.
#[derive(Deserialize)]
struct Table {
    #[serde(default)]
    loudness: BTreeMap<String, Vec<f32>>,
    #[serde(default)]
    files: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    sha256: String,
    scale: f32,
}

/// A line's takes by layer and take, each `None` where its file failed.
type LineFiles = BTreeMap<(u32, u32), Option<Arc<SampleData>>>;

/// Every song playing a module's takes shares them.
static LOADED: Mutex<BTreeMap<(PathBuf, String), Weak<Takes>>> = Mutex::new(BTreeMap::new());

/// The takes of `module`'s table in the folder's `resources.toml`, and what kept a line out: a
/// file missing, its SHA-256 not the table's, not 16-bit, or a line without its loudness each
/// leave the line out. Takes some song still holds are shared, not read again.
pub fn load(folder: &Path, module: &str) -> (Arc<Takes>, Vec<Error>) {
    let key = (folder.to_owned(), module.to_owned());
    if let Some(takes) = loaded().get(&key).and_then(Weak::upgrade) {
        return (takes, Vec::new());
    }
    // Read unlocked: another module's long load must not wait for this one.
    let (takes, errors) = read(folder, module);
    let takes = Arc::new(takes);
    let mut loaded = loaded();
    loaded.retain(|_, held| held.strong_count() > 0);
    loaded.insert(key, Arc::downgrade(&takes));
    (takes, errors)
}

fn loaded() -> std::sync::MutexGuard<'static, BTreeMap<(PathBuf, String), Weak<Takes>>> {
    LOADED.lock().expect("no panic while holding the map")
}

fn read(folder: &Path, module: &str) -> (Takes, Vec<Error>) {
    let toml_path = folder.join("resources.toml");
    let mut errors = Vec::new();
    let table = std::fs::read_to_string(&toml_path)
        .map_err(|source| Error::Read {
            path: toml_path.clone(),
            source,
        })
        .and_then(|text| {
            let mut tables: BTreeMap<String, Table> =
                toml::from_str(&text).map_err(|error| Error::Damaged {
                    path: toml_path.clone(),
                    reason: error.message().to_owned(),
                })?;
            tables.remove(module).ok_or_else(|| Error::Damaged {
                path: toml_path.clone(),
                reason: format!("no table {module}"),
            })
        });
    let table = match table {
        Ok(table) => table,
        Err(error) => return (Takes::new(), vec![error]),
    };
    let mut lines: BTreeMap<&str, LineFiles> = BTreeMap::new();
    for (name, entry) in &table.files {
        let path = folder.join(module).join(name);
        let Some((line, layer, take)) = parse_name(name) else {
            errors.push(Error::Damaged {
                path: toml_path.clone(),
                reason: format!("{name} is not <line>-<layer>-<take>.flac"),
            });
            continue;
        };
        let take_data = read_take(&path, entry)
            .map_err(|error| errors.push(error))
            .ok();
        lines
            .entry(line)
            .or_default()
            .insert((layer, take), take_data);
    }
    let mut takes = Takes::new();
    for (line, files) in lines {
        let Some(files) = files
            .into_iter()
            .map(|(at, data)| Some((at, data?)))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let mut by_layer: BTreeMap<u32, Vec<Arc<SampleData>>> = BTreeMap::new();
        for ((layer, _), data) in files {
            by_layer.entry(layer).or_default().push(data);
        }
        let layers: Vec<_> = by_layer.into_values().collect();
        match table.loudness.get(line) {
            Some(loudness) if loudness.len() == layers.len() => {
                let loudness = loudness.clone();
                takes.insert(line.to_owned(), Recorded { layers, loudness });
            }
            _ => errors.push(Error::Damaged {
                path: toml_path.clone(),
                reason: format!(
                    "{line} has no loudness for each of its {} layers",
                    layers.len()
                ),
            }),
        }
    }
    (takes, errors)
}

/// `<line>-<layer>-<take>.flac`, the line's id holding dashes of its own.
fn parse_name(name: &str) -> Option<(&str, u32, u32)> {
    let mut parts = name.strip_suffix(".flac")?.rsplitn(3, '-');
    let take = parts.next()?.parse().ok()?;
    let layer = parts.next()?.parse().ok()?;
    Some((parts.next()?, layer, take))
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            write!(hex, "{byte:02x}").expect("a String takes any text");
            hex
        })
}

fn read_take(path: &Path, entry: &Entry) -> Result<Arc<SampleData>, Error> {
    let bytes = std::fs::read(path).map_err(|source| Error::Read {
        path: path.to_owned(),
        source,
    })?;
    let sum = sha256(&bytes);
    if !sum.eq_ignore_ascii_case(&entry.sha256) {
        return Err(Error::Damaged {
            path: path.to_owned(),
            reason: "its SHA-256 is not resources.toml's".to_owned(),
        });
    }
    let file = read_sample_bytes(path, bytes).map_err(Error::Format)?;
    let Samples::I16 { channels, .. } = file.data.samples() else {
        return Err(Error::Damaged {
            path: path.to_owned(),
            reason: "not 16-bit".to_owned(),
        });
    };
    let samples = Samples::I16 {
        channels: channels.clone(),
        scale: entry.scale,
    };
    Ok(Arc::new(SampleData::new(
        file.data.fs(),
        file.data.depth(),
        samples,
    )))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cleo_formats::write_flac;
    use cleo_module::Depth;

    /// A folder under the system's temp folder, removed when dropped.
    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("cleo-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(path.join("probe-drums")).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A mono 16-bit take of `frames` frames of `value`.
    fn flac(value: i16, frames: usize) -> Vec<u8> {
        let channels = vec![vec![value; frames].into_boxed_slice()].into();
        let samples = Samples::I16 {
            channels,
            scale: 1.0 / 32768.0,
        };
        let mut bytes = Vec::new();
        write_flac(
            &mut bytes,
            &SampleData::new(44100.0, Depth::Int(16), samples),
        )
        .unwrap();
        bytes
    }

    /// Writes the takes `(file name, value, scale)` and their toml, the loudness of `lines`.
    pub(crate) fn write_takes(folder: &Path, takes: &[(&str, i16, f32)], lines: &[(&str, &str)]) {
        let mut toml = String::from("[probe-drums.files]\n");
        for &(name, value, scale) in takes {
            let bytes = flac(value, 100);
            std::fs::write(folder.join("probe-drums").join(name), &bytes).unwrap();
            let sum = sha256(&bytes);
            writeln!(
                toml,
                "\"{name}\" = {{ sha256 = \"{sum}\", scale = {scale} }}"
            )
            .unwrap();
        }
        toml.push_str("[probe-drums.loudness]\n");
        for (line, loudness) in lines {
            writeln!(toml, "{line} = {loudness}").unwrap();
        }
        std::fs::write(folder.join("resources.toml"), toml).unwrap();
    }

    fn first_value(data: &SampleData) -> f32 {
        let Samples::I16 { channels, scale } = data.samples() else {
            panic!("16-bit");
        };
        f32::from(channels[0][0]) * scale
    }

    #[test]
    fn takes_load_by_layer_and_take_with_their_scale() {
        let folder = Folder::new("takes-load");
        write_takes(
            &folder.0,
            &[
                ("open-hat-1-1.flac", 1000, 0.5),
                ("open-hat-1-2.flac", 2000, 0.5),
                ("open-hat-2-1.flac", 3000, 0.25),
            ],
            &[("open-hat", "[0.1, 0.2]")],
        );
        let (takes, errors) = load(&folder.0, "probe-drums");
        assert!(errors.is_empty(), "{errors:?}");
        let line = &takes["open-hat"];
        assert_eq!(line.loudness, [0.1, 0.2]);
        let values: Vec<Vec<f32>> = (line.layers.iter())
            .map(|takes| takes.iter().map(|data| first_value(data)).collect())
            .collect();
        assert_eq!(values, [vec![500.0, 1000.0], vec![750.0]]);
    }

    #[test]
    fn a_bad_file_drops_its_line_alone() {
        let folder = Folder::new("takes-bad");
        write_takes(
            &folder.0,
            &[
                ("sine-1-1.flac", 1000, 1.0),
                ("click-1-1.flac", 1000, 1.0),
                ("click-1-2.flac", 1000, 1.0),
                ("open-1-1.flac", 1000, 1.0),
            ],
            &[("sine", "[1.0]"), ("click", "[1.0]"), ("open", "[1.0]")],
        );
        let lines = folder.0.join("probe-drums");
        std::fs::write(lines.join("click-1-2.flac"), flac(999, 100)).unwrap();
        std::fs::remove_file(lines.join("open-1-1.flac")).unwrap();
        let (takes, errors) = load(&folder.0, "probe-drums");
        assert_eq!(takes.keys().collect::<Vec<_>>(), ["sine"]);
        let paths: Vec<_> = (errors.iter())
            .map(|error| match error {
                Error::Damaged { path, .. } | Error::Read { path, .. } => path.clone(),
                other => panic!("{other}"),
            })
            .collect();
        assert_eq!(
            paths,
            [lines.join("click-1-2.flac"), lines.join("open-1-1.flac")]
        );
    }

    #[test]
    fn held_takes_are_shared_not_read_again() {
        let folder = Folder::new("takes-shared");
        write_takes(
            &folder.0,
            &[("sine-1-1.flac", 1000, 1.0)],
            &[("sine", "[1.0]")],
        );
        let (first, _) = load(&folder.0, "probe-drums");
        std::fs::remove_dir_all(folder.0.join("probe-drums")).unwrap();
        let (second, errors) = load(&folder.0, "probe-drums");
        assert!(Arc::ptr_eq(&first, &second) && errors.is_empty());
        drop((first, second));
        let (third, errors) = load(&folder.0, "probe-drums");
        assert!(third.is_empty() && (errors.len() == 1));
    }
}
