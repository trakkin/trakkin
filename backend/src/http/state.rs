use std::{path::PathBuf, sync::Arc};

use trakkin_web::PublicUrl;

use crate::Application;

#[derive(Clone)]
pub(in crate::http) struct HttpState {
    pub(super) application: Arc<Application>,
    pub(super) data_directory: PathBuf,
}

impl HttpState {
    pub(super) fn public_url(&self) -> &PublicUrl {
        &self.application.instance.public_url
    }
}

pub(in crate::http) fn state(application: Arc<Application>, data_directory: PathBuf) -> HttpState {
    HttpState {
        application,
        data_directory,
    }
}
