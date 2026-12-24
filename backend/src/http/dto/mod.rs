pub(super) mod activity;
pub(super) mod auth;
pub(super) mod catalog;
pub(super) mod connections;
pub(super) mod images;
pub(super) mod logs;
pub(super) mod mappings;
pub(super) mod providers;
pub(super) mod scalars;
pub(super) mod sources;
pub(super) mod sync;
pub(super) mod value;

use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::error::{ApplicationError, ApplicationErrorCode};

pub(super) fn timestamp(value: OffsetDateTime) -> Result<String, ApplicationError> {
    value.format(&Rfc3339).map_err(|_| {
        ApplicationError::new(
            ApplicationErrorCode::Internal,
            "timestamp could not be represented",
        )
    })
}
