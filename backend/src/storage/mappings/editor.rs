use std::collections::{BTreeMap, BTreeSet};

use sqlx::{FromRow, PgConnection, types::Json};
use trakkin_mappings_language::{
    Location, Record, Severity, StatementForm, Value, apply_form, contradicts, evaluate,
    parse_selection,
};
use uuid::Uuid;

use super::{
    ApplicationError, MappingStore, database_error, invalid_request,
    records::{self, SUBMISSION_LIMITS},
    resolution::Component,
};
use crate::{
    models::{
        catalog::{ContentAddress, IdentifierPrecedence, Item, Profile},
        mappings::{
            CheckMapping, ListMappingPositions, MappingCheck, MappingDiagnostic, MappingEntry,
            MappingField, MappingFieldRole, MappingIdentifier, MappingLibrary, MappingPart,
            MappingPosition, MappingPositions, SearchMappingEntries,
        },
    },
    storage::escape_like,
};

const SEARCH_RESULTS: usize = 20;
const SEARCH_CANDIDATES: i64 = 60;
const POSITIONS_PAGE: usize = 1000;
const POSITIONS_SCANNED: i64 = 10_000;

#[derive(FromRow)]
struct EntryRow {
    reference: String,
    source_id: Uuid,
    source_name: String,
    connection_name: String,
    #[sqlx(json)]
    document: Item,
}

#[derive(FromRow)]
struct CandidateRow {
    source_id: Uuid,
    source_name: String,
    connection_name: String,
    #[sqlx(json)]
    document: Item,
    #[sqlx(json(nullable))]
    profile: Option<Profile>,
    preferred_identifiers: Vec<String>,
    ignored_identifiers: Vec<String>,
}

#[derive(FromRow)]
struct SampleRow {
    reference: String,
    #[sqlx(json)]
    document: Item,
}

struct Position {
    values: Vec<(String, String)>,
    detail: String,
}

impl MappingStore {
    pub async fn check(&self, command: CheckMapping) -> Result<MappingCheck, ApplicationError> {
        let mut checked = check(&command.text, command.form.as_ref());
        let Some(form) = checked.form.as_ref().or(command.form.as_ref()) else {
            return Ok(checked);
        };
        let references = form.references().collect::<Vec<_>>();
        let mut transaction = self.begin_read().await?;
        let rows = sqlx::query_as::<_, EntryRow>(
            r#"
            SELECT DISTINCT ON (reference)
                reference, i.source_id, s.display_name AS source_name,
                c.display_name AS connection_name, i.document
            FROM catalog_items i
            JOIN sources s ON s.id = i.source_id AND s.removed_at IS NULL
            JOIN connections c ON c.id = s.connection_id AND c.user_id = $1
            CROSS JOIN LATERAL UNNEST(i.address_roots) AS reference
            WHERE
                i.tracked AND i.removed_at IS NULL
                AND i.address_roots && $2 AND reference = ANY($2)
            ORDER BY
                reference,
                i.item_references @> ARRAY[reference] DESC,
                i.parent_key IS NOT NULL,
                i.source_id,
                i.item_key
            "#,
        )
        .bind(command.user_id)
        .bind(references)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database_error)?;
        checked.entries = entries(&mut transaction, command.user_id, rows)
            .await?
            .into_iter()
            .map(|entry| (entry.reference.clone(), entry))
            .collect();
        if let Some(record) = &checked.record
            && checked.diagnostics.is_empty()
            && is_denied(&mut transaction, record).await?
        {
            checked.diagnostics.push(diagnostic(
                Severity::Warning,
                "Your mapping sources say these don't match. Save this only if you're sure they do."
                    .into(),
                None,
            ));
        }
        transaction.commit().await.map_err(database_error)?;
        Ok(checked)
    }

    pub async fn search_entries(
        &self,
        command: SearchMappingEntries,
    ) -> Result<Vec<MappingEntry>, ApplicationError> {
        let query = command.query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut transaction = self.begin_read().await?;
        let rows = sqlx::query_as::<_, CandidateRow>(
            r#"
            SELECT
                i.source_id, s.display_name AS source_name,
                c.display_name AS connection_name, i.document, u.profile,
                s.preferred_identifiers, s.ignored_identifiers
            FROM catalog_items i
            JOIN sources s ON s.id = i.source_id AND s.removed_at IS NULL
            JOIN connections c ON c.id = s.connection_id AND c.user_id = $1
            LEFT JOIN catalog_source_updates u ON u.source_id = i.source_id
            WHERE
                i.tracked AND i.removed_at IS NULL
                AND ($5::UUID IS NULL OR i.source_id = $5)
                AND (
                    i.parent_key IS NULL
                    AND (i.title ILIKE '%' || $3 || '%' OR i.address_roots @> ARRAY[$2])
                    OR i.item_references @> ARRAY[$2]
                )
            ORDER BY
                i.address_roots @> ARRAY[$2] DESC,
                LOWER(i.title) = LOWER($2) DESC,
                i.title ILIKE $3 || '%' DESC,
                i.parent_key IS NULL DESC,
                LOWER(i.title),
                i.source_id,
                i.item_key
            LIMIT $4
            "#,
        )
        .bind(command.user_id)
        .bind(query)
        .bind(escape_like(query))
        .bind(SEARCH_CANDIDATES)
        .bind(command.source_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database_error)?;
        let mut groups = Vec::<(String, Vec<CandidateRow>)>::new();
        for row in rows {
            let item = &row.document;
            let key = item
                .references()
                .next()
                .map_or_else(|| format!("{}/{}", row.source_id, item.key), str::to_owned);
            if let Some(index) = groups.iter().position(|(group, _)| *group == key) {
                groups[index].1.push(row);
            } else if groups.len() < SEARCH_RESULTS {
                groups.push((key, vec![row]));
            }
        }
        let groups = groups
            .into_iter()
            .map(|(_, rows)| {
                let identifiers = identifiers(&rows[0]);
                (rows, identifiers)
            })
            .collect::<Vec<_>>();
        let references = groups
            .iter()
            .flat_map(|(_, identifiers)| identifiers.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let mapped = self.mapped_in(&mut transaction, &references).await?;
        let samples = samples(&mut transaction, command.user_id, references).await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(groups
            .into_iter()
            .map(|(rows, identifiers)| {
                let parts = |reference: &str| {
                    parts(reference, samples.get(reference).map_or(&[], Vec::as_slice))
                };
                let reference = preferred(&rows[0], &identifiers, &mapped);
                let libraries = rows
                    .iter()
                    .map(|row| MappingLibrary {
                        source_name: row.source_name.clone(),
                        connection_name: row.connection_name.clone(),
                    })
                    .collect();
                let CandidateRow {
                    source_id,
                    document: item,
                    ..
                } = rows.into_iter().next().expect("groups are not empty");
                MappingEntry {
                    parts: parts(&reference),
                    identifiers: identifiers
                        .into_iter()
                        .map(|reference| MappingIdentifier {
                            parts: parts(&reference),
                            reference,
                        })
                        .collect(),
                    reference,
                    title: item.title,
                    source_id,
                    item_key: item.key,
                    libraries,
                    artwork: item.artwork,
                }
            })
            .collect())
    }

    async fn mapped_in(
        &self,
        connection: &mut PgConnection,
        references: &[String],
    ) -> Result<BTreeSet<String>, ApplicationError> {
        let roots: Vec<String> = sqlx::query_scalar(
            r#"
SELECT DISTINCT root
FROM unnest($1::text[]) AS refs (root)
JOIN mapping_candidates c ON mapping_has_root(c.roots, root)
WHERE c.enabled
"#,
        )
        .bind(references)
        .fetch_all(connection)
        .await
        .map_err(database_error)?;
        Ok(roots.into_iter().collect())
    }

    pub async fn mapped(
        &self,
        references: &[String],
    ) -> Result<BTreeSet<String>, ApplicationError> {
        let mut transaction = self.begin_read().await?;
        let mapped = self.mapped_in(&mut transaction, references).await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(mapped)
    }

    pub async fn positions(
        &self,
        command: ListMappingPositions,
    ) -> Result<MappingPositions, ApplicationError> {
        let offset = command
            .cursor
            .as_deref()
            .map(str::parse::<usize>)
            .transpose()
            .map_err(|_| invalid_request("invalid position cursor"))?
            .unwrap_or_default();
        let mut transaction = self.begin_read().await?;
        let items = sqlx::query_scalar::<_, Json<Item>>(
            r#"
            SELECT i.document
            FROM catalog_items i
            JOIN sources s ON s.id = i.source_id AND s.removed_at IS NULL
            JOIN connections c ON c.id = s.connection_id AND c.user_id = $1
            WHERE i.tracked AND i.removed_at IS NULL AND i.address_roots @> ARRAY[$2]
            ORDER BY i.sort_order, i.source_id, i.item_key
            LIMIT $3
            "#,
        )
        .bind(command.user_id)
        .bind(&command.reference)
        .bind(POSITIONS_SCANNED)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)?;
        let items = items.into_iter().map(|item| item.0).collect::<Vec<_>>();
        Ok(positions(
            &command.reference,
            &command.target,
            &items,
            offset,
        ))
    }
}

impl From<Position> for MappingPosition {
    fn from(position: Position) -> Self {
        let label = position
            .values
            .iter()
            .map(|(name, value)| format!("{name} {value}"))
            .collect::<Vec<_>>()
            .join(" \u{00b7} ");
        let mut context = position.values;
        let coordinates = context.pop();
        Self {
            coordinates: coordinates.into_iter().collect(),
            context: context.into_iter().collect(),
            label,
            detail: position.detail,
        }
    }
}

fn check(text: &str, form: Option<&StatementForm>) -> MappingCheck {
    let text = match form.map(|form| apply_form(text, form, SUBMISSION_LIMITS)) {
        Some(Ok(applied)) => applied,
        Some(Err(error)) => return failed(error.message, error.location),
        None => text.to_owned(),
    };
    let records = match records::read_submission(&text) {
        Ok(records) => records,
        Err(error) => return failed(error.message, None),
    };
    let mut budget = records::submission_budget();
    let diagnostics = records
        .iter()
        .filter_map(|record| {
            let error = evaluate(record, &mut budget).err()?;
            let location = (records.len() == 1)
                .then(|| record.locate(&error.span))
                .flatten();
            let message = match location {
                Some(_) => error.message,
                None => records::line_message(&text, &error),
            };
            Some(diagnostic(Severity::Error, message, location))
        })
        .collect();
    MappingCheck {
        record: Some(
            records
                .iter()
                .map(Record::format)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        form: match records.as_slice() {
            [record] => Some(StatementForm::from(record.statement())),
            _ => None,
        },
        entries: BTreeMap::new(),
        diagnostics,
    }
}

fn failed(message: String, location: Option<Location>) -> MappingCheck {
    MappingCheck {
        record: None,
        form: None,
        entries: BTreeMap::new(),
        diagnostics: vec![diagnostic(Severity::Error, message, location)],
    }
}

fn diagnostic(
    severity: Severity,
    message: String,
    location: Option<Location>,
) -> MappingDiagnostic {
    MappingDiagnostic {
        severity,
        message,
        location,
    }
}

async fn is_denied(connection: &mut PgConnection, record: &str) -> Result<bool, ApplicationError> {
    let record = records::parse(record)?;
    let Ok(meaning) = evaluate(&record, &mut records::submission_budget()) else {
        return Ok(false);
    };
    let references = records::endpoints(&record).into_iter().collect::<Vec<_>>();
    let current = Component::content(connection, &references, None).await?;
    Ok(current
        .denials
        .iter()
        .any(|denial| contradicts(&meaning, denial)))
}

async fn entries(
    connection: &mut PgConnection,
    user_id: Uuid,
    rows: Vec<EntryRow>,
) -> Result<Vec<MappingEntry>, ApplicationError> {
    let references = rows
        .iter()
        .map(|row| row.reference.clone())
        .collect::<Vec<_>>();
    let samples = samples(connection, user_id, references).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let item = row.document;
            let samples = samples.get(&row.reference).map_or(&[][..], Vec::as_slice);
            MappingEntry {
                parts: parts(&row.reference, samples),
                reference: row.reference,
                title: item.title,
                source_id: row.source_id,
                item_key: item.key,
                libraries: vec![MappingLibrary {
                    source_name: row.source_name,
                    connection_name: row.connection_name,
                }],
                artwork: item.artwork,
                identifiers: Vec::new(),
            }
        })
        .collect())
}

async fn samples(
    connection: &mut PgConnection,
    user_id: Uuid,
    references: Vec<String>,
) -> Result<BTreeMap<String, Vec<Item>>, ApplicationError> {
    let samples = sqlx::query_as::<_, SampleRow>(
        r#"
        SELECT DISTINCT ON (reference, i.source_id, i.parent_key) reference, i.document
        FROM UNNEST($2::TEXT[]) AS reference
        JOIN
            catalog_items i
            ON
                i.address_roots @> ARRAY[reference]
                AND i.tracked
                AND i.removed_at IS NULL
        JOIN sources s ON s.id = i.source_id AND s.removed_at IS NULL
        JOIN connections c ON c.id = s.connection_id AND c.user_id = $1
        ORDER BY reference, i.source_id, i.parent_key, i.sort_order, i.item_key
        "#,
    )
    .bind(user_id)
    .bind(references)
    .fetch_all(connection)
    .await
    .map_err(database_error)?;
    let mut sampled = BTreeMap::<String, Vec<Item>>::new();
    for sample in samples {
        sampled
            .entry(sample.reference)
            .or_default()
            .push(sample.document);
    }
    Ok(sampled)
}

fn identifiers(row: &CandidateRow) -> Vec<String> {
    let item = &row.document;
    let precedence = IdentifierPrecedence {
        preferred: row.preferred_identifiers.clone(),
        ignored: row.ignored_identifiers.iter().cloned().collect(),
    };
    let mut identifiers = item.references().map(str::to_owned).collect::<Vec<_>>();
    for alternate in precedence.rank(&item.alternates) {
        if let ContentAddress::Reference { reference } = alternate
            && !identifiers.contains(reference)
        {
            identifiers.push(reference.clone());
        }
    }
    identifiers
}

fn preferred(row: &CandidateRow, identifiers: &[String], mapped: &BTreeSet<String>) -> String {
    let item = &row.document;
    let own = item.references().count();
    let global = row.profile.as_ref().is_some_and(|profile| {
        item.references()
            .filter_map(|reference| reference.split_once("://"))
            .any(|(namespace, _)| profile.acquires(namespace))
    });
    identifiers
        .iter()
        .find(|reference| mapped.contains(*reference))
        .or_else(|| identifiers.get(if global { 0 } else { own }))
        .or_else(|| identifiers.first())
        .cloned()
        .unwrap_or_default()
}

fn parts(reference: &str, items: &[Item]) -> Vec<MappingPart> {
    let mut parts = Vec::<MappingPart>::new();
    for address in items
        .iter()
        .flat_map(|item| item.addresses.iter().chain(&item.alternates))
    {
        let (target, names) = match address {
            ContentAddress::Counter(counter) if counter.reference == reference => {
                (counter.axis.clone(), vec![counter.axis.clone()])
            }
            ContentAddress::Selection { selection } => {
                let Some((target, predicates)) = refinement(reference, selection) else {
                    continue;
                };
                (
                    target,
                    predicates.into_iter().map(|(name, _)| name).collect(),
                )
            }
            _ => continue,
        };
        let index = parts
            .iter()
            .position(|part| part.target == target)
            .unwrap_or_else(|| {
                parts.push(MappingPart {
                    target,
                    fields: Vec::new(),
                });
                parts.len() - 1
            });
        let fields = &mut parts[index].fields;
        for (position, name) in names.iter().enumerate() {
            let role = if position + 1 == names.len() {
                MappingFieldRole::Ordinal
            } else {
                MappingFieldRole::Segment
            };
            match fields.iter_mut().find(|field| field.name == *name) {
                Some(field) if role == MappingFieldRole::Ordinal => field.role = role,
                Some(_) => {}
                None => fields.push(MappingField {
                    name: name.clone(),
                    role,
                }),
            }
        }
    }
    for part in &mut parts {
        part.fields.sort_by_key(|field| field.role);
    }
    parts
}

fn positions(reference: &str, target: &str, items: &[Item], offset: usize) -> MappingPositions {
    let mut positions = items
        .iter()
        .flat_map(|item| {
            item.addresses
                .iter()
                .chain(&item.alternates)
                .filter_map(move |address| {
                    let ContentAddress::Selection { selection } = address else {
                        return None;
                    };
                    let (found, predicates) = refinement(reference, selection)?;
                    let values = predicates
                        .into_iter()
                        .map(|(name, value)| match value {
                            Value::Scalar(value) => Some((name, value)),
                            _ => None,
                        })
                        .collect::<Option<Vec<_>>>()?;
                    (found == target && !values.is_empty()).then(|| Position {
                        values,
                        detail: item.title.clone(),
                    })
                })
        })
        .chain(items.iter().flat_map(|item| {
            item.counters()
                .filter(|counter| counter.reference == reference && counter.axis == target)
                .filter_map(|counter| {
                    let extent = item
                        .extents
                        .iter()
                        .find(|extent| extent.axis == counter.field)?;
                    Some((counter, extent.count / counter.ticks_per_unit))
                })
                .flat_map(|(counter, count)| {
                    (1..=count).map(|ordinal| Position {
                        values: vec![(counter.axis.clone(), ordinal.to_string())],
                        detail: String::new(),
                    })
                })
        }))
        .collect::<Vec<_>>();
    positions.sort_by_cached_key(|position| {
        position
            .values
            .iter()
            .map(|(_, value)| {
                (
                    value.parse::<u64>().map_err(|_| value.clone()),
                    value.clone(),
                )
            })
            .collect::<Vec<_>>()
    });
    positions.dedup_by(|next, previous| next.values == previous.values);
    let complete = items.iter().any(|item| {
        item.counters().any(|counter| {
            counter.reference == reference
                && counter.axis == target
                && item.extents.iter().any(|extent| {
                    extent.axis == counter.field
                        && extent.complete
                        && extent.count as usize <= positions.len()
                })
        })
    });
    let end = offset.saturating_add(POSITIONS_PAGE);
    MappingPositions {
        next: (positions.len() > end).then(|| end.to_string()),
        rows: positions
            .into_iter()
            .skip(offset)
            .take(POSITIONS_PAGE)
            .map(MappingPosition::from)
            .collect(),
        complete,
    }
}

fn refinement(reference: &str, selection: &str) -> Option<(String, Vec<(String, Value)>)> {
    let selection = parse_selection(selection).ok()?;
    let selector = selection
        .selector
        .filter(|_| selection.root.as_str() == reference)?;
    let mut predicates = selector.predicates.into_iter().collect::<Vec<_>>();
    predicates.sort_by_key(|(_, predicate)| predicate.span.start);
    Some((
        selector.target.to_string(),
        predicates
            .into_iter()
            .map(|(name, predicate)| (name.to_string(), predicate.value))
            .collect(),
    ))
}

#[cfg(test)]
mod tests;
