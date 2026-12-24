use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
};

use tempfile::TempDir;
use trakkin::storage::database::DatabaseRuntime;

/// Creates a data directory whose database only has to be started.
///
/// Setting up PostgreSQL takes longer than most tests, so they copy one shared database.
pub async fn prepared_directory() -> TempDir {
    let shared = shared_directory().await.join("postgres");
    let directory = tempfile::tempdir().unwrap();
    let copy = directory.path().join("postgres");
    copy_directory(&shared.join("data"), &copy.join("data")).unwrap();
    fs::copy(shared.join("password"), copy.join("password")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(shared.join("runtime"), copy.join("runtime")).unwrap();
    directory
}

/// Returns the directory with the shared database, which is set up again when its sources change.
async fn shared_directory() -> PathBuf {
    let mut sources = DefaultHasher::new();
    env!("TRAKKIN_APP_POSTGRESQL_VERSION").hash(&mut sources);
    include_str!("../../src/storage/database.rs").hash(&mut sources);
    for migration in sqlx::migrate!("./migrations").iter() {
        migration.checksum.hash(&mut sources);
    }
    let output = Path::new(env!("OUT_DIR"));
    let databases = output.join("databases");
    let directory = databases.join(format!("{:016x}", sources.finish()));
    let lock = fs::File::create(output.join("databases.lock")).unwrap();
    lock.lock().unwrap();
    if !directory.exists() {
        let _ = fs::remove_dir_all(&databases);
        fs::create_dir(&databases).unwrap();
        let staging = tempfile::tempdir_in(&databases).unwrap();
        let database = DatabaseRuntime::start(staging.path()).await.unwrap();
        database.shutdown().await.unwrap();
        fs::rename(staging.keep(), &directory).unwrap();
    }
    directory
}

fn copy_directory(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    fs::set_permissions(destination, fs::metadata(source)?.permissions())?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let destination = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_directory(&entry.path(), &destination)?;
        } else {
            fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}
