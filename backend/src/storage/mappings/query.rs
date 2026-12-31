use futures_util::TryStreamExt;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Postgres, QueryBuilder};
use trakkin_mappings_language::StatementForm;

use super::{
    MAXIMUM_BATCH, database_error, invalid_request, json_error, projection, records, sha256,
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::mappings::{
        MappingCatalogItem, MappingOperator, MappingPage, MappingResult, MappingStateSnapshot,
        QueryMappings,
    },
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    fingerprint: String,
    query: String,
    after: String,
    catalog_revision: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    digest: Vec<u8>,
    source_id: String,
    sources: Vec<String>,
    rejected: bool,
    roots: Vec<String>,
    canonical_record: String,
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
    let mut cursor = resume(connection, &query, &state).await?;
    let roots: Vec<String> = if query.catalog_only {
        sqlx::query_scalar(
            "SELECT DISTINCT unnest(i.address_roots) FROM catalog_items i
             JOIN sources s ON s.id = i.source_id AND s.removed_at IS NULL
             JOIN connections c ON c.id = s.connection_id
             WHERE i.tracked AND i.removed_at IS NULL AND c.user_id = $1",
        )
        .bind(user_id)
        .fetch_all(&mut *connection)
        .await
        .map_err(database_error)?
    } else {
        Vec::new()
    };
    let search = query.search.as_deref().filter(|search| !search.is_empty());
    let shards = if let Some(search) = search {
        sqlx::query_scalar::<_, i32>(
            r#"
SELECT id FROM mapping_shards
WHERE strpos(lower(convert_from(content, 'UTF8')), lower($1)) > 0
"#,
        )
        .bind(search)
        .fetch_all(&mut *connection)
        .await
        .map_err(database_error)?
    } else {
        Vec::new()
    };
    let filtered = query.source.is_some()
        || query.endpoint.is_some()
        || query.catalog_only
        || query.operator.is_some()
        || query.claim_id.is_some()
        || query.canonical_statement.is_some()
        || search.is_some();
    let (records, rejected) = if filtered {
        let mut count = matching(&query, &roots, &shards, None);
        count.push(") SELECT count(*), count(*) FILTER (WHERE rejected) FROM matched");
        count
            .build_query_as::<(i64, i64)>()
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?
    } else {
        (state.records as i64, state.rejected as i64)
    };
    let mut sql = matching(&query, &roots, &shards, records::decode(&cursor.after));
    sql.push(" LIMIT ").push_bind(i64::from(query.limit) + 1);
    sql.push(
        r#")
SELECT m.digest, m.source_id, m.rejected, m.roots,
    convert_from(substr(b.content, m.start_byte + 1, m.bytes), 'UTF8') AS canonical_record,
    ARRAY(
        SELECT source_id FROM mapping_candidates other
        WHERE other.bucket = m.bucket AND other.digest = m.digest ORDER BY source_id
    ) AS sources
FROM matched m JOIN mapping_shards b ON b.id = m.shard_id
ORDER BY m.bucket, m.digest"#,
    );
    let mut rows = sql.build_query_as::<Row>().fetch(&mut *connection);
    let mut page = MappingPage {
        fingerprint: state.fingerprint,
        records: records as u64,
        rejected: rejected as u64,
        items: Vec::new(),
        next_cursor: None,
    };
    let mut references = Vec::new();
    let mut bytes = 0;
    while let Some(row) = rows.try_next().await.map_err(database_error)? {
        let record = records::parse(&row.canonical_record)?;
        let statement = record.canonical_statement();
        let metadata = record.metadata().comments.clone();
        bytes += row.canonical_record.len()
            + statement.len()
            + metadata.iter().map(String::len).sum::<usize>()
            + 2048;
        if page.items.len() == query.limit as usize
            || (!page.items.is_empty() && bytes > 8 * 1024 * 1024)
        {
            cursor.after = page.items.last().expect("one record fits").claim_id.clone();
            page.next_cursor = Some(hex::encode(
                serde_json::to_vec(&cursor).map_err(json_error)?,
            ));
            break;
        }
        references.push(row.roots);
        page.items.push(MappingResult {
            claim_id: format!("v1:{}", hex::encode(row.digest)),
            canonical_record: row.canonical_record,
            form: StatementForm::from(record.statement()),
            canonical_statement: statement,
            metadata,
            rejected: row.rejected,
            sources: row.sources,
            selected_source: row.source_id,
            catalog_items: Vec::new(),
        });
    }
    drop(rows);
    let indices = references
        .iter()
        .enumerate()
        .flat_map(|(i, roots)| std::iter::repeat_n(i as i32, roots.len()))
        .collect::<Vec<_>>();
    if !indices.is_empty() {
        let matches: Vec<(i32, sqlx::types::Json<Vec<MappingCatalogItem>>)> = sqlx::query_as(
            r#"
        SELECT
            idx,
            JSONB_AGG(matches ORDER BY matches.direct DESC, matches.reference)
                AS catalog_items
        FROM (
            SELECT
                endpoint.idx, endpoint.reference, matched.*,
                ROW_NUMBER()
                    OVER (PARTITION BY endpoint.idx ORDER BY endpoint.reference)
                    AS position
            FROM UNNEST($1::integer[], $3::text[]) AS endpoint (idx, reference)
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
        ) matches WHERE position <= 4 GROUP BY idx
        "#,
        )
        .bind(indices)
        .bind(user_id)
        .bind(references.into_iter().flatten().collect::<Vec<_>>())
        .fetch_all(connection)
        .await
        .map_err(database_error)?;
        for (idx, items) in matches {
            page.items[idx as usize].catalog_items = items.0;
        }
    }
    Ok(page)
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

fn matching(
    query: &QueryMappings,
    roots: &[String],
    shards: &[i32],
    after: Option<[u8; 32]>,
) -> QueryBuilder<Postgres> {
    // A catalog matches few mappings, so looking them all up is faster than walking every mapping
    // in order until a page is full.
    let mut sql = QueryBuilder::new(if query.catalog_only {
        "WITH found AS MATERIALIZED ("
    } else {
        "WITH found AS NOT MATERIALIZED ("
    });
    sql.push(
        "SELECT c.bucket, c.digest, c.source_id, c.rejected, c.roots, c.shard_id, c.start_byte,
             c.bytes, c.blocked, c.priority
         FROM mapping_candidates c",
    );
    if query.catalog_only {
        sql.push(" JOIN unnest(").push_bind(roots).push(
            "::text[]) AS refs(root)
            ON mapping_has_root(c.roots, root)",
        );
    }
    sql.push(" WHERE c.enabled");
    if let Some(after) = after {
        sql.push(" AND (c.bucket,c.digest) > (mapping_bucket(")
            .push_bind(after.to_vec())
            .push("),")
            .push_bind(after.to_vec())
            .push(")");
    }
    if let Some(source) = &query.source {
        sql.push(
            " AND EXISTS (
                SELECT 1 FROM mapping_candidates member
                WHERE member.bucket = c.bucket AND member.digest = c.digest
                    AND member.source_id = ",
        )
        .push_bind(source)
        .push(")");
    }
    if let Some(token) = operator_token(query.operator) {
        sql.push(" AND c.operator IN (")
            .push_bind(token)
            .push(",")
            .push_bind(format!("!{token}"))
            .push(")");
    }
    let claim = query.claim_id.as_ref().map(|id| records::decode(id));
    let statement = query.canonical_statement.as_ref().map(|statement| {
        records::parse(statement)
            .ok()
            .filter(|record| record.canonical_statement() == *statement)
            .map(|record| *record.assertion_id().as_bytes())
    });
    for digest in [claim, statement].into_iter().flatten() {
        let digest = digest.map(|id| id.to_vec());
        sql.push(" AND c.bucket = mapping_bucket(")
            .push_bind(digest.clone())
            .push(") AND c.digest = ")
            .push_bind(digest);
    }
    if let Some(endpoint) = &query.endpoint {
        sql.push(" AND mapping_has_root(c.roots, ")
            .push_bind(endpoint)
            .push(")");
    }
    if let Some(search) = query.search.as_ref().filter(|search| !search.is_empty()) {
        sql.push(" AND c.shard_id = ANY(")
            .push_bind(shards)
            .push(")");
        sql.push(
            " AND EXISTS (
                SELECT 1 FROM mapping_shards b
                WHERE b.id = c.shard_id AND strpos(
                    lower(convert_from(substr(b.content, c.start_byte + 1, c.bytes), 'UTF8')),
                    lower(",
        )
        .push_bind(search)
        .push(")) > 0)");
        // A lower-priority source may have a matching note hidden by the selected record.
        sql.push(
            " AND NOT EXISTS (
                SELECT 1 FROM mapping_candidates other
                WHERE other.bucket = c.bucket AND other.digest = c.digest AND other.enabled
                    AND (NOT other.blocked, other.priority) < (NOT c.blocked, c.priority)
             )",
        );
    }
    sql.push(
        "), matched AS (
             SELECT DISTINCT ON (bucket, digest) * FROM found
             ORDER BY bucket, digest, blocked DESC, priority",
    );
    sql
}
