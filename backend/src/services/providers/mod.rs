mod sources;
mod support;

use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use crate::models::providers::ProviderLaunchError;

pub use sources::ProviderSources;

const EXECUTABLE_PREFIX: &str = "trakkin-provider-";

#[derive(Clone)]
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

    pub(crate) fn executable(&self, id: &str) -> Result<PathBuf, ProviderLaunchError> {
        if !self.list()?.iter().any(|provider| provider == id) {
            return Err(ProviderLaunchError::NotInstalled(id.to_owned()));
        }
        Ok(self.directory.join(format!("{EXECUTABLE_PREFIX}{id}")))
    }
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executables_with_the_provider_prefix_are_installed() {
        let directory = tempfile::tempdir().unwrap();
        let providers = Providers::new(directory.path().join("missing"));
        assert!(providers.list().unwrap().is_empty());
        for (name, mode) in [
            ("trakkin-provider-shelf", 0o755),
            ("trakkin-provider-catalog", 0o755),
            ("trakkin-provider-catalog.d", 0o644),
            ("another-program", 0o755),
        ] {
            let path = directory.path().join(name);
            fs::write(&path, "").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
        let providers = Providers::new(directory.path().to_owned());
        assert_eq!(providers.list().unwrap(), ["catalog", "shelf"]);
        assert_eq!(
            providers.executable("shelf").unwrap(),
            directory.path().join("trakkin-provider-shelf")
        );
        assert!(matches!(
            providers.executable("../shelf"),
            Err(ProviderLaunchError::NotInstalled(_))
        ));
    }
}
