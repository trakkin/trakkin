use std::{fs, path::Path};

use trakkin::storage::database::DatabaseRuntime;

pub async fn start(path: &Path) -> anyhow::Result<DatabaseRuntime> {
    let pending = path.join("isolation-pending");
    if !path.join("postgres").try_exists()? {
        fs::create_dir_all(path)?;
        fs::write(&pending, [])?;
    }
    let database = DatabaseRuntime::start(path).await?;
    if pending.try_exists()? {
        sqlx::raw_sql(
            "DELETE FROM provider_sources; DELETE FROM mapping_sources WHERE kind = 'git';",
        )
        .execute(&database.pool())
        .await?;
        fs::remove_file(pending)?;
    }
    Ok(database)
}
