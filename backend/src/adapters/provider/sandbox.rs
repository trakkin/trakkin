use std::{ffi::OsString, io, path::Path};

use tokio::process::Command;

const READ: &str = "read-file";
const RUN: &str = "read-file,execute";

pub(super) fn command(executable: &Path) -> io::Result<Command> {
    let executable = std::path::absolute(executable)?;
    let mut command = Command::new("/usr/bin/prlimit");
    command.env_clear().args([
        "--as=4294967296:4294967296",
        "--core=0:0",
        "--nofile=512:512",
        "--",
        "/usr/bin/setpriv",
        "--no-new-privs",
        "--pdeathsig",
        "KILL",
        "--landlock-access",
        "fs",
    ]);
    allow(&mut command, RUN, &executable);
    let (loader, libraries) = match std::env::consts::ARCH {
        "x86_64" => ("/lib64/ld-linux-x86-64.so.2", "/lib/x86_64-linux-gnu"),
        "aarch64" => ("/lib/ld-linux-aarch64.so.1", "/lib/aarch64-linux-gnu"),
        _ => return Err(io::Error::other("unsupported provider platform")),
    };
    allow(&mut command, RUN, Path::new(loader));
    allow(&mut command, READ, Path::new(libraries));
    for path in [
        "/dev/urandom",
        "/etc/hosts",
        "/etc/ld.so.cache",
        "/etc/localtime",
        "/etc/nsswitch.conf",
        "/etc/resolv.conf",
        "/etc/ssl/certs/ca-certificates.crt",
    ] {
        let path = Path::new(path);
        if path.try_exists()? {
            allow(&mut command, READ, path);
        }
    }
    #[cfg(test)]
    for path in ["/bin/bash".into(), std::env::current_exe()?] {
        allow(&mut command, RUN, &path);
    }
    command.arg("--").arg(executable);
    Ok(command)
}

fn allow(command: &mut Command, rights: &str, path: &Path) {
    let mut rule = OsString::from(format!("path-beneath:{rights}:"));
    rule.push(path);
    command.arg("--landlock-rule").arg(rule);
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[tokio::test]
    async fn provider_cannot_read_or_modify_application_files() {
        let temp = tempfile::tempdir().unwrap();
        let key = temp.path().join("master.key");
        fs::write(&key, "sensitive\n").unwrap();
        let result = command(Path::new("/bin/bash"))
            .unwrap()
            .current_dir(temp.path())
            .args([
                "-c",
                r#"
                [[ -z $HOME ]] || exit 1
                if read -r key < master.key; then exit 2; fi
                if echo changed > master.key; then exit 3; fi
                if echo data > new-file; then exit 4; fi
                if /usr/bin/true; then exit 5; fi
                ulimit -n
            "#,
            ])
            .output()
            .await
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(result.stdout, b"512\n");
        assert_eq!(fs::read_to_string(key).unwrap(), "sensitive\n");
        assert!(!temp.path().join("new-file").exists());
    }
}
