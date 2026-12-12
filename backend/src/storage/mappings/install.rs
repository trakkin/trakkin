use sqlx::PgConnection;

use super::{ApplicationError, database_error, git::Update, invalid_request, origins};

pub(super) async fn stage(
    connection: &mut PgConnection,
    update: &mut Update,
) -> Result<(), ApplicationError> {
    origins::prepare(connection).await?;
    while let Some(batch) = update.next().await? {
        origins::stage(connection, &batch.changed).await?;
        origins::stage_removals(connection, &batch.removed).await?;
    }
    sqlx::query("ANALYZE staged_origins, staged_removals")
        .execute(connection)
        .await
        .map_err(database_error)?;
    Ok(())
}

pub(super) async fn apply(
    connection: &mut PgConnection,
    source: &str,
    update: &Update,
) -> Result<(), ApplicationError> {
    let installed: Option<String> =
        sqlx::query_scalar("SELECT instance FROM mapping_sources WHERE id = $1")
            .bind(source)
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
    if installed.is_some_and(|installed| installed != update.instance) {
        return Err(invalid_request(
            "The repository now holds a different corpus; add it as a new source",
        ));
    }
    if !origins::partitioned(connection, source).await? {
        origins::load(connection, source).await?;
    } else {
        if update.complete {
            origins::stage_unstaged_removals(connection, source).await?;
        }
        origins::merge(connection, source).await?;
    }
    sqlx::query(
        "UPDATE mapping_sources
SET revision = $2, instance = $3, last_updated_at = now()
WHERE id = $1
",
    )
    .bind(source)
    .bind(&update.revision)
    .bind(&update.instance)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}
