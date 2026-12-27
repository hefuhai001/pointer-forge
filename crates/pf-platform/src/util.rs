use crate::error::BackendError;
use std::io::Write;
use std::path::Path;

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), BackendError> {
    let parent = path
        .parent()
        .ok_or_else(|| BackendError::Other("target path has no parent directory".into()))?;
    std::fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)
        .map(|_| ())
        .map_err(|err| BackendError::Io(err.error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn atomic_write_preserves_state_when_replacement_is_denied() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, b"old state").unwrap();
        // Allow reads, but not replacement while this handle is open.
        let _lock = std::fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(matches!(
            atomic_write(&path, b"new state"),
            Err(BackendError::Io(_))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"old state");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn atomic_write_replaces_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, b"old state").unwrap();

        atomic_write(&path, b"new state").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"new state");
    }
}
