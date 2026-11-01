use std::collections::BTreeSet;

use serde::Serialize;
use trakkin_mappings_corpus::Evaluated;
use trakkin_mappings_language::{
    Diagnostic, Digest, EvaluationBudget, Expression, Limits, Meaning, Polarity, Record,
    parse_record, parse_with_limits,
};

use super::{ApplicationError, MAXIMUM_BATCH, MAXIMUM_CONTENT_BYTES, invalid_request};

pub(super) const SUBMISSION_LIMITS: Limits = Limits {
    bytes: MAXIMUM_CONTENT_BYTES,
    records: MAXIMUM_BATCH,
    selections_per_record: 256,
};

#[derive(Clone, Debug, Serialize)]
pub(super) struct Entry {
    pub(super) claim_id: String,
    record_revision: String,
    canonical_statement: String,
    canonical_record: String,
    operator: String,
    metadata: Vec<String>,
    semantic_revision: String,
    rejected: bool,
    blocked: bool,
    displaced_record: Option<String>,
    endpoints: BTreeSet<String>,
}

impl Entry {
    pub(super) fn new(record: &Record, meaning: &Meaning) -> Self {
        Self::with_fingerprint(record, meaning, &meaning.fingerprint())
    }

    pub(super) fn from_assertion(evaluated: &Evaluated) -> Self {
        Self::with_fingerprint(
            &evaluated.assertion.record,
            &evaluated.meaning,
            &evaluated.fingerprint,
        )
    }

    fn with_fingerprint(record: &Record, meaning: &Meaning, fingerprint: &Digest) -> Self {
        Self {
            claim_id: claim_id(&record.assertion_id()),
            record_revision: record.revision().to_string(),
            canonical_statement: record.canonical_statement(),
            canonical_record: record.format(),
            operator: record.statement().operator.as_str().into(),
            metadata: record.metadata().comments.clone(),
            semantic_revision: fingerprint.to_string(),
            rejected: record.statement().operator.polarity == Polarity::Reject,
            blocked: false,
            displaced_record: None,
            endpoints: endpoints(record, meaning),
        }
    }

    pub(super) fn exclusion(record: &Record, meaning: &Meaning, displaced: Option<String>) -> Self {
        Self {
            rejected: true,
            blocked: true,
            displaced_record: displaced,
            ..Self::new(record, meaning)
        }
    }

    pub(super) fn size_hint(&self) -> usize {
        self.canonical_record.len()
            + self.canonical_statement.len()
            + self.displaced_record.as_ref().map_or(0, String::len)
            + self.endpoints.iter().map(String::len).sum::<usize>()
            + 512
    }
}

pub(super) fn endpoints(record: &Record, meaning: &Meaning) -> BTreeSet<String> {
    record
        .statement()
        .selections()
        .map(|selection| selection.root.to_string())
        .chain(
            meaning
                .left
                .iter()
                .chain(&meaning.right)
                .map(|interval| interval.domain.root().to_string()),
        )
        .collect()
}

pub(super) fn claim_id(digest: &Digest) -> String {
    format!("v1:{}", digest.hex())
}

pub(super) fn submission_budget() -> EvaluationBudget {
    EvaluationBudget::bounded(1_000_000, 100_000)
}

pub(super) fn read_submission(text: &str) -> Result<Vec<Record>, ApplicationError> {
    let document = parse_with_limits(text, SUBMISSION_LIMITS)
        .map_err(|error| invalid_request(&line_message(text, &error)))?;
    if document.records().is_empty() {
        return Err(invalid_request("Enter at least one mapping"));
    }
    trakkin_mappings_language::check_unique_assertions(document.records())
        .map_err(|_| invalid_request("The submission contains a duplicate mapping"))?;
    Ok(document.into_records())
}

pub(super) fn evaluate_stored(text: &str) -> Result<(Record, Meaning), ApplicationError> {
    let record = parse_record(text, SUBMISSION_LIMITS).map_err(|_| invalid_stored())?;
    let meaning = trakkin_mappings_language::evaluate(&record, &mut EvaluationBudget::default())
        .map_err(|_| invalid_stored())?;
    Ok((record, meaning))
}

pub(super) fn sides(canonical_statement: &str) -> Result<(String, String), ApplicationError> {
    let record =
        parse_record(canonical_statement, SUBMISSION_LIMITS).map_err(|_| invalid_stored())?;
    let side = |expression: &Expression| canonical_statement[expression.span.clone()].to_owned();
    Ok((
        side(&record.statement().left),
        side(&record.statement().right),
    ))
}

pub(super) fn line_message(text: &str, error: &Diagnostic) -> String {
    let line = text
        .as_bytes()
        .iter()
        .take(error.span.start)
        .filter(|byte| **byte == b'\n')
        .count()
        + 1;
    format!("Line {line}: {}", error.message)
}

fn invalid_stored() -> ApplicationError {
    ApplicationError::internal("Stored mapping record is invalid")
}
