use std::path::Path;

use trakkin::storage::database::DatabaseRuntime;

pub async fn start(path: &Path) -> DatabaseRuntime {
    let created = !path.join("postgres").exists();
    let database = DatabaseRuntime::start(path).await.unwrap();
    if created {
        sqlx::raw_sql(
            "DELETE FROM provider_sources; DELETE FROM mapping_sources WHERE kind = 'git';",
        )
        .execute(&database.pool())
        .await
        .unwrap();
    }
    database
}
