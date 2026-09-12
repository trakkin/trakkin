use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use crate::error::{ApplicationError, ApplicationErrorCode};

const EXECUTABLE_PREFIX: &str = "trakkin-provider-";

pub struct Providers {
    directory: PathBuf,
}

impl Providers {
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    pub fn list(&self) -> io::Result<Vec<String>> {
        let entries = match fs::read_dir(&self.directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut providers = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            if let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_prefix(EXECUTABLE_PREFIX))
                && is_executable(&entry.path())
            {
                providers.push(id.to_owned());
            }
        }
        providers.sort();
        Ok(providers)
    }

    pub(crate) fn executable(&self, id: &str) -> Result<PathBuf, ApplicationError> {
        if !self.list()?.iter().any(|provider| provider == id) {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderNotFound,
                format!("provider `{id}` is not installed"),
            ));
        }
        Ok(self.directory.join(format!("{EXECUTABLE_PREFIX}{id}")))
    }
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}
