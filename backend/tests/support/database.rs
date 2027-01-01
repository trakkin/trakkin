use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io, mem,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

use sqlx::{
    AssertSqlSafe, ConnectOptions, Connection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use tempfile::TempDir;
use tokio::sync::OnceCell;
use trakkin::storage::database::DatabaseRuntime;
use uuid::Uuid;

const REMOVE_DEFAULT_SOURCES: &str =
    "DELETE FROM provider_sources; DELETE FROM mapping_sources WHERE kind = 'git'";

/// Runs PostgreSQL until the test program closes the pipe, which also happens when it is killed.
const SUPERVISOR: &str = r#"
trap '' INT
directory=$1
shift
"$@" &
read -r _
kill -INT $!
wait
rm -rf "$directory"
"#;

/// The PostgreSQL server that all tests of this program share.
static SERVER: OnceCell<Server> = OnceCell::const_new();
/// Databases of finished tests. The next test drops them, as together they take over a gigabyte.
static FINISHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Server {
    directory: PathBuf,
    options: PgConnectOptions,
    _supervisor: Child,
}

/// A database of the shared server and a directory for the files of its test.
///
/// It has the schema but no provider sources or remote mapping sources.
pub struct TestDatabase {
    pub pool: PgPool,
    name: String,
    directory: TempDir,
    options: PgConnectOptions,
}

impl Server {
    async fn start() -> Self {
        let shared = shared_directory().await.join("postgres");
        let directory = tempfile::tempdir().unwrap().keep();
        let data = directory.join("data");
        copy_directory(&shared.join("data"), &data).unwrap();
        fs::write(data.join("pg_hba.conf"), "local all all trust\n").unwrap();
        let engine = shared
            .join("runtime")
            .join(env!("TRAKKIN_APP_POSTGRESQL_VERSION"));
        let supervisor = Command::new("/bin/sh")
            .args(["-c", SUPERVISOR, "postgres"])
            .arg(&directory)
            .arg(engine.join("bin/postgres"))
            .arg("-D")
            .arg(data)
            .arg("-k")
            .arg(&directory)
            .args(["-c", "listen_addresses="])
            .args(["-c", "max_connections=300"])
            .args(["-c", "autovacuum=off"])
            .args(["-c", "fsync=off"])
            .args(["-c", "full_page_writes=off"])
            .args(["-c", "synchronous_commit=off"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(fs::File::create(directory.join("log")).unwrap())
            .spawn()
            .unwrap();
        let options = PgConnectOptions::new_without_pgpass()
            .socket(&directory)
            .username("postgres")
            .database("postgres");
        let started = Instant::now();
        while let Err(error) = options.connect().await {
            if started.elapsed() > Duration::from_secs(30) {
                let log = fs::read_to_string(directory.join("log")).unwrap_or_default();
                panic!("the shared PostgreSQL server didn't start: {error}\n{log}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Self {
            directory,
            options,
            _supervisor: supervisor,
        }
    }
}

impl TestDatabase {
    pub async fn create() -> Self {
        let server = SERVER.get_or_init(Server::start).await;
        let name = format!("test_{}", Uuid::new_v4().simple());
        let mut connection = server.options.connect().await.unwrap();
        let finished = mem::take(&mut *FINISHED.lock().unwrap());
        let mut statements = finished
            .iter()
            .map(|name| format!("DROP DATABASE {name} WITH (FORCE)"))
            .collect::<Vec<_>>();
        statements.push(format!(
            "CREATE DATABASE {name} TEMPLATE trakkin STRATEGY FILE_COPY"
        ));
        for statement in statements {
            sqlx::raw_sql(AssertSqlSafe(statement))
                .execute(&mut connection)
                .await
                .unwrap();
        }
        connection.close().await.unwrap();
        let options = server.options.clone().database(&name);
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect_with(options.clone().username("trakkin"))
            .await
            .unwrap();
        Self {
            pool,
            name,
            directory: tempfile::tempdir_in(&server.directory).unwrap(),
            options,
        }
    }

    pub fn path(&self) -> &Path {
        self.directory.path()
    }

    /// The address for programs that connect and migrate on their own.
    pub fn url(&self) -> String {
        self.options.to_url_lossy().to_string()
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        FINISHED.lock().unwrap().push(mem::take(&mut self.name));
    }
}

/// Creates a data directory for tests that start PostgreSQL themselves.
pub async fn prepared_directory() -> TempDir {
    let shared = shared_directory().await.join("postgres");
    let directory = tempfile::tempdir().unwrap();
    let copy = directory.path().join("postgres");
    copy_directory(&shared.join("data"), &copy.join("data")).unwrap();
    fs::copy(shared.join("password"), copy.join("password")).unwrap();
    std::os::unix::fs::symlink(shared.join("runtime"), copy.join("runtime")).unwrap();
    directory
}

/// Returns a data directory to copy. Setting up PostgreSQL takes longer than most tests, so it is
/// kept next to the build output until its sources change.
async fn shared_directory() -> PathBuf {
    let mut sources = DefaultHasher::new();
    env!("TRAKKIN_APP_POSTGRESQL_VERSION").hash(&mut sources);
    include_str!("../../src/storage/database.rs").hash(&mut sources);
    REMOVE_DEFAULT_SOURCES.hash(&mut sources);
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
        sqlx::raw_sql(REMOVE_DEFAULT_SOURCES)
            .execute(&database.pool())
            .await
            .unwrap();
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
