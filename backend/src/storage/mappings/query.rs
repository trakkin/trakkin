use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection, Postgres, QueryBuilder};

use super::{
    MAXIMUM_BATCH, database_error, invalid_request, json_error, projection, records, sha256,
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::mappings::{
        MappingCatalogItem, MappingOperator, MappingPage, MappingResult, MappingStateSnapshot,
        QueryMappings,
    },
    storage::contains_pattern,
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    fingerprint: String,
    query: String,
    after: String,
    catalog_revision: Option<String>,
}

#[derive(FromRow)]
struct PageHeader {
    claim_id: String,
    estimated_bytes: i64,
    records: i64,
    rejected: i64,
}

#[derive(FromRow)]
struct ResultRow {
    claim_id: String,
    source_id: String,
    rejected: bool,
    canonical_statement: String,
    canonical_record: String,
    metadata: Vec<String>,
    sources: Vec<String>,
    #[sqlx(json)]
    catalog_items: Vec<MappingCatalogItem>,
}

fn query_error(error: sqlx::Error) -> ApplicationError {
    if error
        .as_database_error()
        .and_then(|error| error.code())
        .is_some_and(|code| code == "57014")
    {
        invalid_request("Mapping query exceeded its work budget; narrow the search or filters")
    } else {
        database_error(error)
    }
}

impl TryFrom<ResultRow> for MappingResult {
    type Error = ApplicationError;

    fn try_from(row: ResultRow) -> Result<Self, Self::Error> {
        Ok(Self {
            claim_id: row.claim_id,
            form: records::form(&row.canonical_statement)?,
            canonical_statement: row.canonical_statement,
            canonical_record: row.canonical_record,
            metadata: row.metadata,
            rejected: row.rejected,
            sources: row.sources,
            selected_source: row.source_id,
            catalog_items: row.catalog_items,
        })
    }
}

pub(super) async fn page(
    connection: &mut PgConnection,
    query: QueryMappings,
) -> Result<MappingPage, ApplicationError> {
    let state = projection::state(connection).await?;
    state.check_fingerprint(query.expected_fingerprint.as_deref())?;
    if query.limit == 0 || query.limit as usize > MAXIMUM_BATCH {
        return Err(invalid_request(
            "mapping query limit must be between 1 and 1000",
        ));
    }
    let user_id = query.user_id;
    let limit = query.limit as usize;
    let mut cursor = resume(connection, &query, &state).await?;
    sqlx::query("SET LOCAL statement_timeout = '5s'")
        .execute(&mut *connection)
        .await
        .map_err(database_error)?;
    let headers = matching_claims(query, std::mem::take(&mut cursor.after))
        .build_query_as::<PageHeader>()
        .fetch_all(&mut *connection)
        .await
        .map_err(query_error)?;
    let mut ids = Vec::new();
    let mut bytes = 0_i64;
    for header in headers.iter().take(limit) {
        bytes = bytes.saturating_add(header.estimated_bytes);
        if !ids.is_empty() && bytes > 8 * 1024 * 1024 {
            break;
        }
        ids.push(header.claim_id.clone());
    }
    let next_cursor = if ids.len() < headers.len() {
        cursor.after = ids.last().expect("at least one claim fits").clone();
        Some(hex::encode(
            serde_json::to_vec(&cursor).map_err(json_error)?,
        ))
    } else {
        None
    };
    Ok(MappingPage {
        fingerprint: state.fingerprint,
        records: headers.first().map_or(0, |row| row.records as u64),
        rejected: headers.first().map_or(0, |row| row.rejected as u64),
        items: load_records(connection, user_id, ids).await?,
        next_cursor,
    })
}

async fn resume(
    connection: &mut PgConnection,
    query: &QueryMappings,
    state: &MappingStateSnapshot,
) -> Result<Cursor, ApplicationError> {
    let hash = sha256(
        &serde_json::to_vec(&serde_json::json!([
            query.source,
            query.search,
            query.canonical_statement,
            query.claim_id,
            operator_token(query.operator),
            query.endpoint,
            query.catalog_only
        ]))
        .map_err(json_error)?,
    );
    let catalog_revision = if query.catalog_only {
        let versions: Vec<(uuid::Uuid, i64)> = sqlx::query_as(
            "SELECT u.source_id, u.addresses
             FROM catalog_source_updates AS u
             JOIN sources AS s ON s.id = u.source_id
             JOIN connections AS c ON c.id = s.connection_id
             WHERE c.user_id = $1 AND s.removed_at IS NULL
             ORDER BY u.source_id",
        )
        .bind(query.user_id)
        .fetch_all(&mut *connection)
        .await
        .map_err(database_error)?;
        Some(sha256(
            &serde_json::to_vec(&(query.user_id, versions)).map_err(json_error)?,
        ))
    } else {
        None
    };
    let after = if let Some(cursor) = &query.cursor {
        if cursor.len() > 4096 {
            return Err(invalid_request("mapping cursor is too large"));
        }
        let cursor: Cursor = serde_json::from_slice(
            &hex::decode(cursor).map_err(|_| invalid_request("invalid mapping cursor"))?,
        )
        .map_err(|_| invalid_request("invalid mapping cursor"))?;
        state.check_fingerprint(Some(&cursor.fingerprint))?;
        if cursor.query != hash {
            return Err(invalid_request("mapping cursor belongs to another query"));
        }
        if cursor.catalog_revision != catalog_revision {
            return Err(ApplicationError::new(
                ApplicationErrorCode::MappingsChanged,
                "Catalog changed; refresh the filtered mappings",
            ));
        }
        cursor.after
    } else {
        String::new()
    };

    Ok(Cursor {
        fingerprint: state.fingerprint.clone(),
        query: hash,
        after,
        catalog_revision,
    })
}

fn operator_token(operator: Option<MappingOperator>) -> Option<&'static str> {
    operator.map(|value| match value {
        MappingOperator::Equivalence => "<=>",
        MappingOperator::Implication => "=>",
    })
}

fn matching_claims(query: QueryMappings, after: String) -> QueryBuilder<Postgres> {
    let search = query.search.filter(|value| !value.is_empty());
    let needs_origin =
        search.is_some() || query.canonical_statement.is_some() || query.operator.is_some();
    let filtered = needs_origin
        || query.source.is_some()
        || query.claim_id.is_some()
        || query.endpoint.is_some()
        || query.catalog_only;
    let mut sql = QueryBuilder::new("WITH matches AS ");
    // Reuse expensive catalog and text matches. For broad filters, let PostgreSQL
    // count in parallel and seek directly to the page instead of spooling every row.
    if !query.catalog_only && search.is_none() {
        sql.push("NOT MATERIALIZED ");
    }
    sql.push("(SELECT claim.claim_id, claim.source_id, claim.rejected FROM mapping_claims claim");
    if needs_origin {
        sql.push(" JOIN mapping_origins origin USING (source_id, claim_id)");
    }
    sql.push(" WHERE TRUE");
    if let Some(source) = query.source {
        sql.push(" AND EXISTS (SELECT 1 FROM mapping_origins member WHERE member.source_id = ")
            .push_bind(source)
            .push(" AND member.claim_id = claim.claim_id)");
    }
    if let Some(search) = search {
        sql.push(" AND origin.canonical_record ILIKE ")
            .push_bind(contains_pattern(&search));
    }
    if let Some(id) = query.claim_id {
        sql.push(" AND claim.claim_id = ").push_bind(id);
    }
    if let Some(statement) = query.canonical_statement {
        sql.push(
            " AND mapping_reference_hash(origin.canonical_statement) = mapping_reference_hash(",
        )
        .push_bind(statement.clone())
        .push(") AND origin.canonical_statement = ")
        .push_bind(statement);
    }
    if let Some(operator) = operator_token(query.operator) {
        sql.push(" AND origin.operator IN (")
            .push_bind(operator)
            .push(", ")
            .push_bind(format!("!{operator}"))
            .push(")");
    }
    if let Some(reference) = query.endpoint {
        sql.push(
            " AND claim.claim_id IN (
            SELECT endpoint.claim_id FROM mapping_endpoints endpoint
            JOIN mapping_sources source ON source.id = endpoint.source_id AND source.enabled
            WHERE endpoint.reference_hash = mapping_reference_hash(",
        )
        .push_bind(reference.clone())
        .push(") AND endpoint.reference = ")
        .push_bind(reference)
        .push(")");
    }
    if query.catalog_only {
        // Visit the endpoint indexes in key order and hash each distinct root only once.
        sql.push(
            " AND claim.claim_id IN (
            SELECT endpoint.claim_id FROM (
                SELECT reference, mapping_reference_hash(reference) AS reference_hash
                FROM (
                    SELECT DISTINCT unnest(i.address_roots) AS reference
                    FROM catalog_items i
                    JOIN sources s ON s.id = i.source_id AND s.removed_at IS NULL
                    JOIN connections c ON c.id = s.connection_id
                    WHERE i.tracked AND i.removed_at IS NULL AND c.user_id = ",
        )
        .push_bind(query.user_id)
        .push(
            "
                ) roots ORDER BY reference_hash
            ) catalog
            JOIN mapping_endpoints endpoint USING (reference_hash, reference)
            JOIN mapping_sources source ON source.id = endpoint.source_id AND source.enabled
        )",
        );
    }
    sql.push("), totals AS (");
    if filtered {
        sql.push(
            "SELECT count(*) AS records, count(*) FILTER (WHERE rejected) AS rejected FROM matches",
        );
    } else {
        sql.push("SELECT records, rejected FROM mapping_statistics WHERE singleton");
    }
    sql.push(
        ") SELECT page.claim_id, totals.records, totals.rejected, (
        octet_length(origin.canonical_record)
        + octet_length(origin.canonical_statement)
        + octet_length(origin.metadata::text)
        + 2048
    )::bigint AS estimated_bytes
    FROM (SELECT * FROM matches WHERE claim_id > ",
    )
    .push_bind(after)
    .push(" ORDER BY claim_id LIMIT ")
    .push_bind(i64::from(query.limit) + 1)
    .push(
        ") page JOIN mapping_origins origin USING (source_id, claim_id)
        CROSS JOIN totals ORDER BY page.claim_id",
    );
    sql
}

async fn load_records(
    connection: &mut PgConnection,
    user_id: uuid::Uuid,
    ids: Vec<String>,
) -> Result<Vec<MappingResult>, ApplicationError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let records = sqlx::query_as::<_, ResultRow>(
        r#"
        SELECT
            claim.claim_id, claim.source_id, claim.rejected,
            origin.canonical_statement,
            origin.canonical_record,
            origin.metadata,
            ARRAY(
                SELECT other.source_id FROM mapping_origins other
                WHERE other.claim_id = claim.claim_id ORDER BY other.source_id
            ) AS sources,
            COALESCE((
                SELECT
                    JSONB_AGG(matches ORDER BY matches.direct DESC, matches.reference)
                FROM (
                    SELECT endpoint.reference, matched.*
                    FROM (
                        SELECT DISTINCT e.reference
                        FROM mapping_endpoints e
                        JOIN mapping_sources s ON s.id = e.source_id AND s.enabled
                        WHERE e.claim_id = claim.claim_id
                    ) endpoint
                    CROSS JOIN
                        LATERAL (
                            SELECT
                                i.source_id AS "sourceId",
                                s.display_name AS "sourceName",
                                s.connection_id AS "connectionId",
                                c.display_name AS "connectionName",
                                i.item_key AS "itemKey", i.title,
                                endpoint.reference = ANY(i.item_references) AS direct,
                                TO_JSONB(i.artwork) AS artwork
                            FROM catalog_items i
                            JOIN
                                sources s
                                ON s.id = i.source_id AND s.removed_at IS NULL
                            JOIN
                                connections c
                                ON c.id = s.connection_id AND c.user_id = $2
                            WHERE
                                i.removed_at IS NULL AND i.tracked
                                AND i.address_roots @> ARRAY[endpoint.reference]
                            ORDER BY
                                direct DESC,
                                i.parent_key IS NOT NULL,
                                i.source_id,
                                i.item_key
                            LIMIT 1
                        ) matched
                    ORDER BY endpoint.reference
                    LIMIT 4
                ) matches
            ), '[]'::jsonb) AS catalog_items
        FROM mapping_claims claim
        JOIN mapping_origins origin USING (source_id, claim_id)
        WHERE claim.claim_id = ANY($1)
        ORDER BY claim.claim_id
        "#,
    )
    .bind(ids)
    .bind(user_id)
    .fetch_all(connection)
    .await
    .map_err(query_error)?;
    records.into_iter().map(MappingResult::try_from).collect()
}
