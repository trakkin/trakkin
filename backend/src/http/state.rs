use std::sync::Arc;

use crate::Application;

#[derive(Clone)]
pub(in crate::http) struct HttpState {
    pub(super) application: Arc<Application>,
}
