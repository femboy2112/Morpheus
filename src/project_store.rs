use morpheus::digest;
use morpheus::project::{Project, MAX_PROJECT_BYTES};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

fn sibling(path: &Path, suffix: &str) -> Result<PathBuf, String> {
    let mut name = path
        .file_name()
        .ok_or("Expected a project filename")?
        .to_owned();
    name.push(suffix);
    Ok(path.with_file_name(name))
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn error(path: &Path, cause: io::Error) -> String {
    format!("{}: {cause}", path.display())
}

fn regular_file(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(format!("{}: expected a regular file", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(error(path, e)),
    }
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    if !regular_file(path)? {
        return Ok(None);
    }
    let file = File::open(path).map_err(|e| error(path, e))?;
    let mut bytes = Vec::new();
    file.take(MAX_PROJECT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| error(path, e))?;
    if bytes.len() > MAX_PROJECT_BYTES {
        return Err(format!(
            "{} exceeds {MAX_PROJECT_BYTES} bytes",
            path.display()
        ));
    }
    Ok(Some(bytes))
}

fn sync_parent(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    File::open(parent(path))
        .and_then(|dir| dir.sync_all())
        .map_err(|e| {
            format!(
                "{}: project publication may need verification after directory sync failed: {e}",
                parent(path).display()
            )
        })?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

struct Staged(PathBuf);

impl Staged {
    fn write(path: &Path, bytes: &[u8]) -> Result<Self, String> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let stage = parent(path).join(format!(
            ".morpheus-{}-{time:x}-{sequence:x}.tmp",
            std::process::id()
        ));
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&stage).map_err(|e| error(&stage, e))?;
        let staged = Self(stage);
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| error(&staged.0, e))?;
        Ok(staged)
    }

    fn publish(&self, path: &Path, replace: bool) -> Result<(), String> {
        let result = if replace {
            fs::rename(&self.0, path)
        } else {
            fs::hard_link(&self.0, path)
        };
        result.map_err(|e| error(path, e))?;
        sync_parent(path)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    Staged::write(path, bytes)?.publish(path, false)
}

pub fn recover(path: &Path) -> Result<Vec<u8>, String> {
    let previous = sibling(path, ".previous")?;
    let bytes = read_optional(&previous)?
        .ok_or_else(|| format!("{}: no previous project save", previous.display()))?;
    Project::read(&bytes).map_err(|e| format!("{}: {e}", previous.display()))?;
    Ok(bytes)
}

pub fn save(path: &Path, bytes: &[u8], expected: Option<&str>) -> Result<(), String> {
    save_with(path, bytes, expected, || Ok(()))
}

fn save_with(
    path: &Path,
    bytes: &[u8],
    expected: Option<&str>,
    before_publish: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    Project::read(bytes)?;
    let lock_path = sibling(path, ".lock")?;
    regular_file(&lock_path)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| error(&lock_path, e))?;
    lock.lock().map_err(|e| error(&lock_path, e))?;

    let current = read_optional(path)?;
    let actual = current.as_deref().map(digest);
    if actual.as_deref() != expected {
        return Err(format!(
            "{}: stale project save (expected {}, found {})",
            path.display(),
            expected.unwrap_or("a new file"),
            actual.as_deref().unwrap_or("no file")
        ));
    }
    let staged = Staged::write(path, bytes)?;
    if let Some(valid) = current.as_deref().filter(|old| Project::read(old).is_ok()) {
        let previous = sibling(path, ".previous")?;
        regular_file(&previous)?;
        Staged::write(&previous, valid)?.publish(&previous, true)?;
    }
    before_publish()?;
    staged.publish(path, current.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use morpheus::fixture;

    #[test]
    fn interrupted_publication_preserves_last_valid_project() {
        let temp = std::env::temp_dir().join(format!(
            "morpheus-interruption-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        fs::create_dir(&temp).unwrap();
        let project = temp.join("project.json");
        let source = fixture().unwrap();
        let old = Project::new(&source, "Original".into(), None)
            .unwrap()
            .write()
            .unwrap();
        let new = Project::new(&source, "Renamed".into(), None)
            .unwrap()
            .write()
            .unwrap();
        save(&project, &old, None).unwrap();
        let result = save_with(&project, &new, Some(&digest(&old)), || {
            assert_eq!(recover(&project).unwrap(), old);
            Err("injected interruption before rename".into())
        });
        assert_eq!(result.unwrap_err(), "injected interruption before rename");
        assert_eq!(fs::read(&project).unwrap(), old);
        assert_eq!(recover(&project).unwrap(), old);
        assert_eq!(fs::read_dir(&temp).unwrap().count(), 3);
        fs::remove_dir_all(temp).unwrap();
    }
}
