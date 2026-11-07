pub mod activity;
pub(crate) mod audit;
pub mod auth;
pub mod catalog;
pub mod connections;
pub mod database;
pub mod discovery;
pub mod mappings;
pub mod sync;

#[cfg(feature = "embedded-database")]
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::Path,
};

#[cfg(feature = "embedded-database")]
pub(crate) fn lock_directory(directory: &Path) -> io::Result<File> {
    fs::create_dir_all(directory)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let lock = options.open(directory.join(".lock"))?;
    lock.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => {
            io::Error::new(io::ErrorKind::WouldBlock, "data directory is in use")
        }
        TryLockError::Error(error) => error,
    })?;
    Ok(lock)
}
