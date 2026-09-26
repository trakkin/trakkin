use std::collections::BTreeSet;

use serde::Serialize;
use trakkin_mappings_corpus::Evaluated;
use trakkin_mappings_language::{
    Diagnostic, Digest, EvaluationBudget, Expression, Limits, Meaning, Record, parse_record,
    parse_with_limits,
};

use super::{ApplicationError, MAXIMUM_BATCH, MAXIMUM_CONTENT_BYTES, invalid_request};

const LIMITS: Limits = Limits {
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
            endpoints: endpoints(record, meaning),
        }
    }

    pub(super) fn size_hint(&self) -> usize {
        self.canonical_record.len()
            + self.canonical_statement.len()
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

pub(super) fn read_document(text: &str) -> Result<Vec<(Record, Meaning)>, ApplicationError> {
    let invalid = |error: Diagnostic| invalid_request(&line_message(text, &error));
    let document = parse_with_limits(text, LIMITS).map_err(invalid)?;
    trakkin_mappings_language::check_unique_assertions(document.records())
        .map_err(|_| invalid_request("The document contains a duplicate mapping"))?;
    let mut budget = EvaluationBudget::default();
    document
        .into_records()
        .into_iter()
        .map(|record| {
            let meaning =
                trakkin_mappings_language::evaluate(&record, &mut budget).map_err(invalid)?;
            Ok((record, meaning))
        })
        .collect()
}

pub(super) fn evaluate_stored(text: &str) -> Result<(Record, Meaning), ApplicationError> {
    let record = parse_record(text, LIMITS).map_err(|_| invalid_stored())?;
    let meaning = trakkin_mappings_language::evaluate(&record, &mut EvaluationBudget::default())
        .map_err(|_| invalid_stored())?;
    Ok((record, meaning))
}

pub(super) fn sides(canonical_statement: &str) -> Result<(String, String), ApplicationError> {
    let record = parse_record(canonical_statement, LIMITS).map_err(|_| invalid_stored())?;
    let side = |expression: &Expression| canonical_statement[expression.span.clone()].to_owned();
    Ok((
        side(&record.statement().left),
        side(&record.statement().right),
    ))
}

fn line_message(text: &str, error: &Diagnostic) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_with_an_invalid_mapping_are_rejected_as_a_whole() {
        for (text, message) in [
            ("a://1 <=> b://1\n\nthis is not a mapping", "Line 3: "),
            ("a://1 <=> b://1\na://2 @2 <=> b://2", "Line 2: "),
            (
                "a://1 <=> b://1\na://1 <=> b://1",
                "The document contains a duplicate mapping",
            ),
        ] {
            let error = read_document(text).unwrap_err();
            assert!(error.message.starts_with(message), "{}", error.message);
        }
    }
}
