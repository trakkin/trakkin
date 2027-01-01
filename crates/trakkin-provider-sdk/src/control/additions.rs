use super::wire::{
    AuthenticationProgress, AuthenticationStatus, ConfigurationField, ConfigurationValueKind,
    DescribeConnectionResult, DiscoverLibrariesResult, Image, LibraryAvailability,
    ListAuthenticationMethodsResult, OpenConnectionResult, ValidateConnectionResult,
};
use crate::client::Additions;

impl Additions for DescribeConnectionResult {
    fn drop_unknown(&mut self) {
        self.fields.retain(known);
    }
}

impl Additions for ListAuthenticationMethodsResult {
    fn drop_unknown(&mut self) {
        self.methods
            .retain(|method| method.fields.iter().all(known));
    }
}

/// A sign-in step that can't be shown ends the sign-in instead of failing it.
impl Additions for AuthenticationProgress {
    fn drop_unknown(&mut self) {
        let fields = self.prompt.iter().flat_map(|prompt| &prompt.fields);
        if AuthenticationStatus::try_from(self.status).is_err() || !fields.into_iter().all(known) {
            *self = Self {
                authentication_id: std::mem::take(&mut self.authentication_id),
                status: AuthenticationStatus::Unsupported as i32,
                ..Self::default()
            };
        }
    }
}

impl Additions for DiscoverLibrariesResult {
    fn drop_unknown(&mut self) {
        for library in &mut self.libraries {
            if LibraryAvailability::try_from(library.availability).is_err() {
                library.availability = LibraryAvailability::Unavailable as i32;
            }
        }
    }
}

impl Additions for ValidateConnectionResult {}

impl Additions for OpenConnectionResult {}

impl Additions for Image {}

fn known(field: &ConfigurationField) -> bool {
    ConfigurationValueKind::try_from(field.value_kind).is_ok()
}
