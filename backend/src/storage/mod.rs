pub mod catalog;
pub mod connections;
pub mod database;
pub mod discovery;
pub mod mappings;
pub mod policies;
pub mod sync;

#[cfg(feature = "embedded-database")]
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

#[cfg(feature = "embedded-database")]
pub(crate) fn lock_directory(directory: &Path) -> io::Result<File> {
    fs::create_dir_all(directory)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(directory.join(".lock"))?;
    lock.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => {
            io::Error::new(io::ErrorKind::WouldBlock, "data directory is in use")
        }
        TryLockError::Error(error) => error,
    })?;
    Ok(lock)
}
