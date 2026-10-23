use std::sync::Arc;

use trakkin_web::PublicUrl;

use crate::Application;

#[derive(Clone)]
pub(in crate::http) struct HttpState {
    pub(super) application: Arc<Application>,
}

impl HttpState {
    pub(super) fn public_url(&self) -> &PublicUrl {
        &self.application.instance.public_url
    }
}
