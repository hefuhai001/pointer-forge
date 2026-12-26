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
    match temp.persist(path) {
        Ok(_) => Ok(()),
        Err(err) => {
            let _ = std::fs::remove_file(path);
            err.file
                .persist(path)
                .map_err(|persist_err| BackendError::Io(persist_err.error))?;
            Ok(())
        }
    }
}
