use std::{fs, os::unix::fs::PermissionsExt, path::Path};

pub fn install_provider(directory: &Path, id: &str, command: &str) {
    let executable = directory.join(format!("trakkin-provider-{id}"));
    let script = format!(
        "#!/bin/sh\ncd '{}' && exec {command}\n",
        directory.display()
    );
    fs::write(&executable, script).unwrap();
    fs::set_permissions(executable, fs::Permissions::from_mode(0o755)).unwrap();
}
