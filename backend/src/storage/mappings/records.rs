use std::collections::BTreeSet;

use trakkin_mappings_language::{
    Diagnostic, Digest, EvaluationBudget, Limits, Meaning, Record, parse_record, parse_with_limits,
};

use super::{ApplicationError, MAXIMUM_BATCH, MAXIMUM_CONTENT_BYTES, invalid_request};

pub(super) const SUBMISSION_LIMITS: Limits = Limits {
    bytes: MAXIMUM_CONTENT_BYTES,
    records: MAXIMUM_BATCH,
    selections_per_record: 256,
};

pub(super) fn parse(text: &str) -> Result<Record, ApplicationError> {
    parse_record(text, SUBMISSION_LIMITS).map_err(|_| invalid_stored())
}

pub(super) fn endpoints(record: &Record) -> BTreeSet<String> {
    trakkin_mappings_corpus::indexed_references(record)
        .into_iter()
        .map(ToString::to_string)
        .collect()
}

pub(super) fn digest(record: &Record) -> [u8; 32] {
    *record.assertion_id().as_bytes()
}

pub(super) fn decode(id: &str) -> Option<[u8; 32]> {
    let mut bytes = [0; 32];
    hex::decode_to_slice(id.strip_prefix("v1:")?, &mut bytes).ok()?;
    Some(bytes)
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
    let record = parse(text)?;
    let meaning = trakkin_mappings_language::evaluate(&record, &mut EvaluationBudget::default())
        .map_err(|_| invalid_stored())?;
    Ok((record, meaning))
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
