use sift_query::{
    ParamParser, PgBindValue, PgRenderer, QueryPlan, QueryTarget, RawParams, RenderedPgQuery,
    ScalarValue, ServerScope, ValueType,
};
use sqlx::{Arguments, FromRow, PgConnection, Postgres, QueryBuilder, postgres::PgArguments};
use uuid::Uuid;

use super::{
    Browse, Error,
    filters::{self, CatalogItem, CatalogItemFields, POLICY},
};
use crate::models::catalog::Item;

const CATALOG_SCOPE: &str = r#"
WITH catalog_scope AS (
    SELECT media.source_id, media.item_key, media.parent_key, media.sort_order,
           media.title, media.item_references, media.document,
           EXISTS (
               SELECT 1 FROM catalog_items child
               WHERE child.source_id = media.source_id
                 AND child.parent_key = media.item_key
                 AND child.tracked AND child.removed_at IS NULL
           ) AS has_children,
           media.attributes, media.status, media.completed, media.completions,
           media.rating, media.started, media.finished
    FROM catalog_items media
    WHERE media.tracked AND media.removed_at IS NULL
"#;

#[derive(FromRow)]
pub(super) struct Row {
    #[sqlx(json)]
    pub document: Item,
    pub has_children: bool,
}

fn invalid(error: impl ToString) -> Error {
    Error::Invalid(error.to_string())
}

fn parameters(filter: &str, limit: u32) -> Result<RawParams, Error> {
    if filter.len() > 4096 {
        return Err(invalid("filter is too long"));
    }
    let raw = RawParams::parse_with_limits(filter, POLICY.limits()).map_err(invalid)?;
    let names = POLICY.names();
    for (key, value) in raw.entries() {
        if key != &names.group_expr && names.all().contains(&key.as_str()) {
            return Err(invalid("only filters are allowed"));
        }
        if value.contains('\0') {
            return Err(invalid("invalid filter value"));
        }
    }
    let entries = raw
        .entries()
        .iter()
        .cloned()
        .chain([(names.size.clone(), (limit + 1).to_string())]);
    RawParams::from_entries(entries, POLICY.limits()).map_err(invalid)
}

fn render(source: Uuid, title: &str, filter: &str, limit: u32) -> Result<RenderedPgQuery, Error> {
    if title.len() > 2048 || title.contains('\0') {
        return Err(invalid("invalid or oversized title search"));
    }
    let params = parameters(filter, limit)?;
    let query = ParamParser::new(&POLICY)
        .and_then(|parser| parser.parse::<CatalogItem>(&params))
        .map_err(invalid)?;
    filters::validate(&query)?;

    let mut scope = ServerScope::new().eq(CatalogItemFields::SOURCE_ID, source);
    let title = title.trim();
    if !title.is_empty() {
        scope = scope.contains_ignore_case(CatalogItemFields::TITLE, title);
    }
    let scope = scope.build().map_err(invalid)?;
    let plan = QueryPlan::new(&query, &scope, QueryTarget::TypedList).map_err(invalid)?;
    PgRenderer.render_list(&plan).map_err(invalid)
}

fn filter_arguments(binds: Vec<PgBindValue>) -> Result<PgArguments, Error> {
    let mut arguments = PgArguments::default();
    for bind in binds {
        match bind {
            PgBindValue::Scalar(ScalarValue::Uuid(value)) => arguments.add(value),
            PgBindValue::Scalar(ScalarValue::Text(value)) => arguments.add(value),
            PgBindValue::Scalar(ScalarValue::I64(value)) => arguments.add(value),
            PgBindValue::Scalar(ScalarValue::Bool(value)) => arguments.add(value),
            PgBindValue::Scalar(ScalarValue::Decimal(value)) => arguments.add(value),
            PgBindValue::Scalar(ScalarValue::ArrayText(values)) => arguments.add(values),
            PgBindValue::Array(list) => match list.element_type {
                ValueType::Text => arguments.add(list_values(list.values, |v| match v {
                    ScalarValue::Text(v) => Some(v),
                    _ => None,
                })?),
                ValueType::I64 => arguments.add(list_values(list.values, |v| match v {
                    ScalarValue::I64(v) => Some(v),
                    _ => None,
                })?),
                ValueType::Decimal => arguments.add(list_values(list.values, |v| match v {
                    ScalarValue::Decimal(v) => Some(v),
                    _ => None,
                })?),
                _ => return Err(invalid("unsupported list type")),
            },
            _ => return Err(invalid("unsupported filter type")),
        }
        .map_err(sqlx::Error::Encode)?;
    }
    Ok(arguments)
}

fn list_values<T>(
    values: Vec<ScalarValue>,
    extract: impl Fn(ScalarValue) -> Option<T>,
) -> Result<Vec<T>, Error> {
    values
        .into_iter()
        .map(extract)
        .collect::<Option<_>>()
        .ok_or_else(|| invalid("inconsistent list values"))
}

fn restrict_parent(sql: &mut QueryBuilder<Postgres>, source: Uuid, browse: &Browse) {
    match (browse.parent.as_deref(), browse.descendants) {
        (None, true) => (),
        (None, false) => {
            sql.push(" AND media.parent_key IS NULL");
        }
        (Some(parent), false) => {
            sql.push(" AND media.parent_key = ").push_bind(parent);
        }
        (Some(parent), true) => {
            sql.push(
                r#" AND media.item_key IN (
                WITH RECURSIVE branch(source_id, item_key) AS (
                    SELECT source_id, item_key FROM catalog_items
                    WHERE tracked AND removed_at IS NULL AND source_id = "#,
            )
            .push_bind(source)
            .push(" AND parent_key = ")
            .push_bind(parent)
            .push(
                r#"
                    UNION
                    SELECT child.source_id, child.item_key
                    FROM branch JOIN catalog_items child
                      ON child.source_id = branch.source_id AND child.parent_key = branch.item_key
                    WHERE child.tracked AND child.removed_at IS NULL
                )
                SELECT item_key FROM branch
            )"#,
            );
        }
    }
}

pub(super) async fn list(
    db: &mut PgConnection,
    source: Uuid,
    browse: &Browse,
    after: Option<(Vec<i64>, String)>,
    limit: u32,
) -> Result<Vec<Row>, Error> {
    let rendered = render(
        source,
        browse.search.as_deref().unwrap_or_default(),
        browse.filter.as_deref().unwrap_or_default(),
        limit,
    )?;
    let mut sql = QueryBuilder::with_arguments(CATALOG_SCOPE, filter_arguments(rendered.binds)?);
    restrict_parent(&mut sql, source, browse);
    if let Some((order, key)) = after {
        sql.push(" AND (media.sort_order, media.item_key) > (")
            .push_bind(order)
            .push(", ")
            .push_bind(key)
            .push(")");
    }
    sql.push(") ").push(rendered.sql);
    if browse.filter.is_some() || browse.search.is_some() {
        sqlx::query("SET LOCAL statement_timeout = '5s'")
            .execute(&mut *db)
            .await?;
    }
    sql.build_query_as()
        .fetch_all(db)
        .await
        .map_err(search_error)
}

fn search_error(error: sqlx::Error) -> Error {
    if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("57014") {
        invalid("Search took too long. Narrow the search or filters.")
    } else {
        Error::Database(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_cannot_set_scope_projection_order_or_paging() {
        for filter in [
            "document=secret",
            "source_id=other",
            "A.source_id=other",
            "tracked=false",
            "sort_order=1",
            "sort=title",
            "orderBy=key:desc",
            "onlySelect=document",
            "selectExclude=document",
            "page=2",
            "size=100",
            "cursor=token",
            "%6Fffset=1",
        ] {
            assert!(
                matches!(render(Uuid::nil(), "", filter, 10), Err(Error::Invalid(_))),
                "{filter}"
            );
        }
    }

    #[test]
    fn filters_reject_invalid_types_operators_groups_and_budgets() {
        for filter in [
            "completed=maybe",
            "kind=movie",
            "year=2001",
            "capabilityProfile=secret",
            "attribute-op=nn",
            "attribute=integer:year&attribute=invalid&attribute-op=minimum",
            "attribute=text:title&attribute=42&attribute-op=maximum",
            "attribute=integer:year&attribute=2001&attribute-op=range",
            "rating=high",
            "finished=2024-02-30",
            "attribute=decimal:price&attribute=1_000&attribute-op=equals",
            "attribute=boolean:original&attribute=maybe&attribute-op=exact",
            "attribute=boolean:original&attribute=true&attribute-op=matches",
            "attribute=progress:page&attribute=-1&attribute-op=minimum",
            "title=abc&title-op=sw",
            "key=abc&key-op=ew",
            "reference=abc&reference-op=refStartsWith",
            "attribute=text:studio&attribute=abc&attribute-op=endsWith",
            "reference=abc&reference-op=includes",
            "reference-op=refIn",
            "reference=&reference-op=refNotIn",
            "attribute=text:genre&attribute-op=oneOf",
            "attribute=integer:year&attribute=bad&attribute-op=numbers",
            "attribute=boolean:original&attribute=true&attribute-op=oneOf",
            "title=abc&title=def&title-op=ol",
            "title-0=abc&title-op=ol",
            "title=ok&title=&title-op=il",
            "finished=1999-01-01&finished=2024-02-30&finished-op=ni",
            &format!("{}reference-op=refIn", "reference=id&".repeat(101)),
            "A.title=sun&gexpr=A%7CB",
            "A.key=1&B.key=2&gexpr=A",
            "title=%00",
            &"x".repeat(4097),
        ] {
            assert!(
                matches!(render(Uuid::nil(), "", filter, 10), Err(Error::Invalid(_))),
                "{filter}"
            );
        }
        assert!(render(Uuid::nil(), &"x".repeat(2049), "", 10).is_err());
    }

    #[test]
    fn search_values_are_bound_and_not_interpolated() {
        let query = render(
            Uuid::nil(),
            "needle%_",
            "attribute=text:studio&attribute=secret&attribute-op=matches",
            filters::MAX_PAGE_SIZE,
        )
        .unwrap();
        assert!(!query.sql.contains("needle"));
        assert!(!query.sql.contains("secret"));
        assert!(query.binds.contains(&PgBindValue::Scalar(ScalarValue::Text(
            r"%needle\%\_%".into()
        ))));
    }
}
