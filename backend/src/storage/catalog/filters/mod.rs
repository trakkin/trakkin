mod field;
mod operator;
mod predicate;

pub use field::CatalogFilter;

use std::collections::BTreeSet;

use serde::Deserialize;
use sqlx::{Postgres, QueryBuilder};
use uuid::Uuid;

use super::{CatalogError, CatalogStore};
use operator::Operator;
use predicate::Predicate;

const MAX_BYTES: usize = 4096;
const MAX_FILTERS: usize = 32;
const MAX_VALUES: usize = 100;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Match {
    #[default]
    All,
    Any,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    #[serde(rename = "match")]
    mode: Match,
    filters: Vec<Chip>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chip {
    field: String,
    op: Operator,
    values: Vec<String>,
}

#[derive(Default)]
pub(super) struct Filters {
    mode: Match,
    predicates: Vec<Predicate>,
}

impl CatalogStore {
    pub async fn filters(
        &self,
        user_id: Uuid,
        library_id: Uuid,
    ) -> Result<Vec<CatalogFilter>, CatalogError> {
        self.require_ownership(user_id, library_id).await?;
        let attributes: Vec<(String, String)> = sqlx::query_as(
            r#"
SELECT field.selector, min(field.label) AS label
FROM catalog_items
CROSS JOIN LATERAL unnest(attributes) field
WHERE library_id = $1 AND tracked AND removed_at IS NULL
GROUP BY field.selector
ORDER BY field.selector
LIMIT 512
"#,
        )
        .bind(library_id)
        .fetch_all(&self.pool)
        .await?;
        let mut fields = CatalogFilter::builtins();
        fields.extend(
            attributes
                .iter()
                .filter_map(|(selector, label)| CatalogFilter::attribute(selector, label)),
        );
        Ok(fields)
    }
}

impl Filters {
    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        if raw.is_empty() {
            return Ok(Self::default());
        }
        if raw.len() > MAX_BYTES {
            return Err(CatalogError::Invalid("filter is too long".into()));
        }
        let selection: Selection = serde_json::from_str(raw)
            .map_err(|_| CatalogError::Invalid("malformed filter".into()))?;
        let count = selection.filters.len();
        if !(1..=MAX_FILTERS).contains(&count) {
            return Err(CatalogError::Invalid(format!(
                "expected between 1 and {MAX_FILTERS} filters"
            )));
        }
        let values: usize = selection.filters.iter().map(|chip| chip.values.len()).sum();
        if values > MAX_VALUES {
            return Err(CatalogError::Invalid(format!(
                "expected up to {MAX_VALUES} filter values"
            )));
        }
        let mut seen = BTreeSet::new();
        let mut predicates = Vec::with_capacity(count);
        for Chip { field, op, values } in selection.filters {
            let field = CatalogFilter::find(&field)
                .ok_or_else(|| CatalogError::Invalid(format!("unknown filter field: {field}")))?;
            if !field.supports(op) {
                return Err(CatalogError::Invalid(format!(
                    "unsupported operator for {}",
                    field.name
                )));
            }
            if !op.takes(values.len()) || values.iter().any(|value| !field.accepts(value)) {
                return Err(CatalogError::Invalid(format!(
                    "invalid values for {}",
                    field.name
                )));
            }
            predicates.push(Predicate {
                target: field.target,
                value_type: field.value_type,
                operator: op,
                values,
            });
            if !seen.insert(field.name) {
                return Err(CatalogError::Invalid("duplicate filter field".into()));
            }
        }
        Ok(Self {
            mode: selection.mode,
            predicates,
        })
    }

    pub fn push(&self, sql: &mut QueryBuilder<Postgres>) {
        let separator = match self.mode {
            Match::All => " AND ",
            Match::Any => " OR ",
        };
        for (index, predicate) in self.predicates.iter().enumerate() {
            sql.push(if index == 0 { " AND (" } else { separator });
            predicate.push(sql);
        }
        if !self.predicates.is_empty() {
            sql.push(")");
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn filters_only_accept_the_advertised_fields_types_and_arity() {
        let oversized = vec!["id"; MAX_VALUES + 1];
        for (field, op, values) in [
            ("library_id", "eq", vec!["other"]),
            ("document", "ct", vec!["secret"]),
            ("year", "eq", vec!["2001"]),
            ("unknown:year", "eq", vec!["2001"]),
            ("integer:", "nn", vec![]),
            ("completed", "eq", vec!["maybe"]),
            ("completed", "ct", vec!["true"]),
            ("status", "eq", vec!["watching"]),
            ("status", "ol", vec!["a*"]),
            ("title", "like", vec!["a"]),
            ("title", "nl", vec![]),
            ("title", "ol", vec!["a", "b"]),
            ("title", "il", vec![]),
            ("title", "il", vec!["ok", " "]),
            ("title", "eq", vec!["a\0"]),
            ("reference", "il", oversized),
            ("rating", "eq", vec!["high"]),
            ("finished", "eq", vec!["2024-02-30"]),
            ("finished", "ni", vec!["1999-01-01", "2024-02-30"]),
            ("decimal:price", "eq", vec!["1_000"]),
            ("integer:year", "ge", vec!["20.5"]),
            ("integer:year", "bt", vec!["2001"]),
            ("integer:year", "nn", vec!["2001"]),
            ("text:title", "le", vec!["42"]),
            ("boolean:original", "eq", vec!["maybe"]),
            ("bytes:hash", "eq", vec!["xyz"]),
        ] {
            let filter = json!({ "field": field, "op": op, "values": values });
            let input = json!({ "match": "all", "filters": [filter] }).to_string();
            assert!(
                matches!(Filters::parse(&input), Err(CatalogError::Invalid(_))),
                "{input}"
            );
        }
        let title = json!({ "field": "title", "op": "eq", "values": ["a"] });
        for input in [
            json!({ "match": "any", "filters": [title, title] }),
            json!({ "match": "some", "filters": [title] }),
            json!({ "match": "all", "filters": [title], "limit": 5 }),
            json!({ "match": "all", "filters": [] }),
            json!({ "filters": [title] }),
        ] {
            assert!(Filters::parse(&input.to_string()).is_err(), "{input}");
        }
        assert!(Filters::parse(&"x".repeat(MAX_BYTES + 1)).is_err());
    }
}
