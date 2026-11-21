use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::{process::Command, sync::watch};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    services::{
        instance::InstanceService,
        notifications::{InAppNotifier, Notice, Notifier},
        providers::PostgresProviderRegistry,
    },
    storage::{audit::Event, database::postgres_runtime},
};

#[derive(Serialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Embedded backup. Times are Unix milliseconds. A recorded size means the snapshot passed verification and was published."
)]
pub(crate) struct BackupRun {
    id: Uuid,
    actor: String,
    started_at: i64,
    finished_at: Option<i64>,
    destination: String,
    encrypted: bool,
    size_bytes: Option<i64>,
    error: Option<String>,
    removed: bool,
}

#[derive(sqlx::FromRow)]
struct Pending {
    id: Uuid,
    actor: String,
    destination: String,
    recipient: String,
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}

fn unavailable(_: sqlx::Error) -> ApplicationError {
    ApplicationError::internal("Backup history is unavailable")
}

pub(crate) async fn destination(directory: &Path, path: &str) -> Result<PathBuf, ApplicationError> {
    if !Path::new(path).is_absolute() {
        return Err(invalid("Enter the full path to a backup directory."));
    }
    let target = tokio::fs::canonicalize(path)
        .await
        .map_err(|_| invalid("Choose an existing backup directory."))?;
    let root = tokio::fs::canonicalize(directory)
        .await
        .map_err(|_| invalid("Data directory unavailable"))?;
    if target.starts_with(&root) || !tokio::fs::metadata(&target).await.is_ok_and(|m| m.is_dir()) {
        return Err(invalid(
            "Choose a backup directory outside the Trakkin data directory",
        ));
    }
    Ok(target)
}

impl InstanceService {
    pub(crate) async fn backups(&self) -> Result<Vec<BackupRun>, ApplicationError> {
        sqlx::query_as(
            "SELECT
    id, actor, destination, recipient <> '' AS encrypted, size_bytes, error,
    (extract(EPOCH FROM started_at) * 1000)::BIGINT AS started_at,
    (extract(EPOCH FROM finished_at) * 1000)::BIGINT AS finished_at,
    removed_at IS NOT NULL AS removed
FROM instance_backups ORDER BY started_at DESC LIMIT 100",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(unavailable)
    }

    pub(crate) async fn queue_backup(&self, actor: &str) -> Result<(), ApplicationError> {
        if !self.backups_available {
            return Err(invalid(
                "Backups require embedded PostgreSQL and a local master key",
            ));
        }
        let options = self.preferences.borrow().backup.clone();
        if options.destination.is_empty() {
            return Err(invalid("Choose a backup directory first."));
        }
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO instance_backups (actor, destination, recipient)
VALUES ($1, $2, $3) ON CONFLICT DO NOTHING RETURNING id",
        )
        .bind(actor)
        .bind(&options.destination)
        .bind(&options.recipient)
        .fetch_optional(&mut *tx)
        .await
        .map_err(unavailable)?
        .ok_or_else(|| invalid("A backup is already running"))?;
        Event {
            actor,
            action: "Started backup",
            resource: "Backups",
            target: Some(&id.to_string()),
            status: 202,
        }
        .insert(&mut tx, None, None)
        .await?;
        tx.commit().await.map_err(unavailable)?;
        self.backup_requested.notify_one();
        Ok(())
    }
}

pub(crate) async fn run(
    instance: InstanceService,
    directory: PathBuf,
    registry: PostgresProviderRegistry,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut changes = instance.preferences.subscribe();
    while !*shutdown.borrow() {
        let now = OffsetDateTime::now_utc();
        let next = changes.borrow_and_update().backup.next_run(now);
        let delay = next
            .map(|time| (time - now).unsigned_abs())
            .unwrap_or(Duration::MAX);
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = changes.changed() => continue,
            _ = tokio::time::sleep(delay), if next.is_some() => {
                if let Err(error) = instance.queue_backup("Scheduler").await {
                    tracing::warn!(%error, "Could not schedule backup");
                }
                continue;
            },
            _ = instance.backup_requested.notified() => {}
        }
        if let Err(error) = execute(&instance, &directory, &registry).await {
            tracing::error!(%error, "Backup worker failed");
        }
    }
}

async fn execute(
    instance: &InstanceService,
    directory: &Path,
    registry: &PostgresProviderRegistry,
) -> Result<(), ApplicationError> {
    let pool = &instance.pool;
    let Some(job) = sqlx::query_as::<_, Pending>(
        "SELECT id, actor, destination, recipient FROM instance_backups
WHERE finished_at IS NULL",
    )
    .fetch_optional(pool)
    .await
    .map_err(unavailable)?
    else {
        return Ok(());
    };
    let result = snapshot(pool, directory, registry, &job).await;
    let (size, failure) = match result {
        Ok(size) => (Some(size), None),
        Err(message) => (None, Some(message)),
    };
    let mut tx = pool.begin().await.map_err(unavailable)?;
    sqlx::query(
        "UPDATE instance_backups SET
    finished_at = current_timestamp, size_bytes = $2, error = $3
WHERE id = $1",
    )
    .bind(job.id)
    .bind(size)
    .bind(failure)
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
    Event {
        actor: &job.actor,
        resource: "Backups",
        target: Some(&job.id.to_string()),
        action: if failure.is_some() {
            "Backup failed"
        } else {
            "Verified backup"
        },
        status: if failure.is_some() { 500 } else { 200 },
    }
    .insert(&mut tx, None, None)
    .await?;
    tx.commit().await.map_err(unavailable)?;
    let notifier = InAppNotifier::new(pool.clone());
    let error = if failure.is_none() {
        prune(instance, &job.destination).await.err()
    } else {
        failure
    };
    if let Some(message) = error {
        notifier
            .publish(Notice {
                id: "backup-failed".into(),
                user_id: None,
                kind: "backup".into(),
                severity: "warning".into(),
                title: "Backup needs attention".into(),
                message: message.into(),
                href: Some("/admin/configuration#backups".into()),
            })
            .await?;
    } else {
        notifier.resolve("backup-failed".into()).await?;
    }
    Ok(())
}

fn filename(id: Uuid, encrypted: bool) -> String {
    format!("trakkin-{id}.tar{}", if encrypted { ".age" } else { "" })
}

async fn snapshot(
    pool: &PgPool,
    directory: &Path,
    registry: &PostgresProviderRegistry,
    job: &Pending,
) -> Result<i64, &'static str> {
    let target = destination(directory, &job.destination)
        .await
        .map_err(|_| "Check that the destination exists outside the data directory.")?;
    let output = target.join(filename(job.id, !job.recipient.is_empty()));
    let port: i32 = sqlx::query_scalar("SELECT inet_server_port()")
        .fetch_one(pool)
        .await
        .map_err(|_| "PostgreSQL is unavailable.")?;
    let password = tokio::fs::read_to_string(directory.join("postgres/password"))
        .await
        .map_err(|_| "Could not read the database credentials.")?;
    let staging = directory.join(".backup-staging");
    tokio::fs::create_dir_all(&staging)
        .await
        .map_err(|_| "Could not create the staging directory.")?;
    let temp = tempfile::tempdir_in(staging).map_err(|_| "Could not prepare the backup.")?;
    let data = temp.path().join("postgres/data");
    let lock = registry
        .acquire_lifecycle_lock()
        .await
        .map_err(|_| "Providers are being updated. Try again in a moment.")?;
    let bin = postgres_runtime(directory).join("bin");
    let mut command = Command::new(bin.join("pg_basebackup"));
    command
        .env("PGPASSWORD", password.trim())
        .args([
            "-h",
            "127.0.0.1",
            "-U",
            "postgres",
            "-p",
            &port.to_string(),
            "-w",
            "--checkpoint=fast",
            "--wal-method=stream",
            "--manifest-checksums=SHA256",
            "-D",
        ])
        .arg(&data);
    tool(
        command,
        "Could not snapshot embedded PostgreSQL. Check available disk space.",
    )
    .await?;
    let mut command = Command::new(bin.join("pg_verifybackup"));
    command.arg("--exit-on-error").arg(&data);
    tool(command, "Embedded PostgreSQL backup verification failed.").await?;
    let directory = directory.to_owned();
    let recipient = job.recipient.clone();
    tokio::task::spawn_blocking(move || {
        let _lock = lock;
        for path in ["master.key", "postgres/password", "providers"] {
            copy(&directory.join(path), &temp.path().join(path))
                .map_err(|_| "Could not snapshot application files.")?;
        }
        drop(_lock);
        super::publish(temp.path(), &output, &recipient).map_err(
            |_| "Could not publish the archive. Check destination permissions and free space.",
        )?;
        let size = fs::metadata(&output)
            .map_err(|_| "Could not inspect the published archive.")?
            .len();
        Ok(size as i64)
    })
    .await
    .map_err(|_| "Backup interrupted.")?
}

async fn tool(mut command: Command, error: &'static str) -> Result<(), &'static str> {
    let output = command
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|_| error)?;
    if !output.status.success() {
        return Err(error);
    }
    Ok(())
}

fn copy(source: &Path, target: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(source)?;
    if meta.is_dir() {
        fs::create_dir(target)?;
        for child in fs::read_dir(source)? {
            let child = child?;
            copy(&child.path(), &target.join(child.file_name()))?;
        }
    } else if meta.is_file() {
        fs::copy(source, target)?;
    } else {
        return Err(std::io::Error::other("Unsupported backup entry"));
    }
    Ok(())
}

async fn prune(instance: &InstanceService, directory: &str) -> Result<(), &'static str> {
    let options = instance.preferences.borrow().backup.clone();
    let error = "The backup finished, but some older archives could not be removed.";
    let expired: Vec<(Uuid, bool)> = sqlx::query_as(
        "WITH ranked AS (
    SELECT
        id,
        recipient <> '' AS encrypted,
        finished_at,
        row_number() OVER (ORDER BY finished_at DESC) AS rank
    FROM instance_backups
    WHERE destination = $1 AND removed_at IS NULL AND size_bytes IS NOT NULL
)

SELECT id, encrypted FROM ranked
WHERE
    rank > 1
    AND (
        ($2::BIGINT > 0 AND rank > $2)
        OR (
            $3::BIGINT > 0
            AND finished_at < now() - $3::BIGINT * INTERVAL '1 day'
        )
    )",
    )
    .bind(directory)
    .bind(i64::from(options.retain_count))
    .bind(i64::from(options.retain_days))
    .fetch_all(&instance.pool)
    .await
    .map_err(|_| error)?;
    for (id, encrypted) in expired {
        let path = Path::new(directory).join(filename(id, encrypted));
        if let Err(cause) = tokio::fs::remove_file(path).await
            && cause.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error);
        }
        sqlx::query("UPDATE instance_backups SET removed_at = current_timestamp WHERE id = $1")
            .bind(id)
            .execute(&instance.pool)
            .await
            .map_err(|_| error)?;
    }
    Ok(())
}
