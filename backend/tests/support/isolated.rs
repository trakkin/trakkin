use std::{fs, path::Path};

use trakkin::storage::database::DatabaseRuntime;

pub async fn start(path: &Path) -> anyhow::Result<DatabaseRuntime> {
    let isolated = path.join("isolated");
    let database = DatabaseRuntime::start(path).await?;
    if !isolated.try_exists()? {
        sqlx::raw_sql(
            "DELETE FROM provider_sources; DELETE FROM mapping_sources WHERE kind = 'git';",
        )
        .execute(&database.pool())
        .await?;
        fs::write(isolated, [])?;
    }
    Ok(database)
}
