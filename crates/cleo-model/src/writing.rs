use crate::Error;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// `path` with `extension` added when its name has none (`mix`, `mix.`), any other kept in its case.
pub(crate) fn with_extension(mut path: PathBuf, extension: &str) -> PathBuf {
    if path.extension().is_none_or(OsStr::is_empty) {
        path.set_extension(extension);
    }
    path
}

/// Writes a new file beside the target and renames it over the target, so a failure leaves the
/// old file as it was and no temporary file behind.
pub fn write_file(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<(), Error> {
    replace(path, write).map_err(|source| Error::Write {
        path: path.to_owned(),
        source,
    })
}

fn replace(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let target = resolve(path)?;
    let folder = target.parent().expect("a resolved file path has a folder");
    let name = target.file_name().expect("a resolved file path has a name");
    let (temporary, mut file) = create_temporary(folder, name)?;
    let written = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    let renamed = written.and_then(|()| fs::rename(&temporary, &target));
    if renamed.is_err() {
        // The write's own error is the one reported.
        let _ = fs::remove_file(&temporary);
    }
    renamed?;
    if cfg!(unix) {
        // Windows cannot open a folder to sync it.
        File::open(folder)?.sync_all()?;
    }
    Ok(())
}

/// Through symbolic links, so a linked file stays a link to the new one.
pub(crate) fn resolve(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let name = path
                .file_name()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file name"))?;
            let folder = match path.parent() {
                Some(folder) if !folder.as_os_str().is_empty() => folder,
                _ => Path::new("."),
            };
            Ok(fs::canonicalize(folder)?.join(name))
        }
        resolved => resolved,
    }
}

/// `.<name>.<process>-<clock>.tmp`, the clock counted on past a name taken.
pub(crate) fn create_temporary(folder: &Path, name: &OsStr) -> io::Result<(PathBuf, File)> {
    let mut clock = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    loop {
        let mut temporary = OsString::from(".");
        temporary.push(name);
        temporary.push(format!(".{}-{clock:x}.tmp", std::process::id()));
        let temporary = folder.join(temporary);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => clock += 1,
            opened => return opened.map(|file| (temporary, file)),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A folder of its own in the temp folder, deleted when dropped.
    pub(crate) struct TempDir(pub(crate) PathBuf);

    impl TempDir {
        pub(crate) fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "cleo-model-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        pub(crate) fn entries(&self) -> Vec<OsString> {
            let mut names: Vec<OsString> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), Error> {
        write_file(path, |file| file.write_all(bytes))
    }

    /// The old file intact, no temporary file left, the error naming the file.
    fn assert_kept(dir: &TempDir, path: &Path, error: &Error) {
        assert_eq!(fs::read(path).unwrap(), b"old");
        assert_eq!(dir.entries(), [OsString::from("song.cleo")]);
        assert!(
            error.to_string().starts_with(&path.display().to_string()),
            "{error}",
        );
    }

    #[test]
    fn typed_name_gets_its_extension() {
        for (typed, extension, named) in [
            ("mix", "wav", "mix.wav"),
            ("mix", "aif", "mix.aif"),
            ("mix", "mp3", "mix.mp3"),
            ("song", "cleo", "song.cleo"),
            ("mix.", "wav", "mix.wav"),
            ("mix.WAV", "wav", "mix.WAV"),
            ("mix.v2", "wav", "mix.v2"),
            ("dir.d/mix", "wav", "dir.d/mix.wav"),
        ] {
            let path = with_extension(PathBuf::from(typed), extension);
            assert_eq!(path, Path::new(named), "{typed} as {extension}");
        }
    }

    #[test]
    fn a_new_file_and_a_replaced_one_hold_what_was_written() {
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        write_bytes(&path, b"old").unwrap();
        write_bytes(&path, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(dir.entries(), [OsString::from("song.cleo")]);
    }

    #[test]
    fn failed_save_keeps_the_old_song() {
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        fs::write(&path, b"old").unwrap();

        let error = write_file(&path, |file| {
            file.write_all(b"half of it")?;
            Err(io::Error::other("the disk is full"))
        })
        .unwrap_err();
        assert_kept(&dir, &path, &error);
        assert!(error.to_string().ends_with("the disk is full"), "{error}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o555)).unwrap();
            let error = write_bytes(&path, b"new").unwrap_err();
            fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o755)).unwrap();
            assert_kept(&dir, &path, &error);
        }

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            // As another program holding the song open without delete sharing.
            let held = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&path)
                .unwrap();
            let error = write_bytes(&path, b"new").unwrap_err();
            drop(held);
            assert_kept(&dir, &path, &error);
        }
    }

    #[cfg(unix)]
    #[test]
    fn save_through_a_link_keeps_the_link() {
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        let link = dir.0.join("link.cleo");
        fs::write(&path, b"old").unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        write_bytes(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }
}
