#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
};

use tempfile::{NamedTempFile, TempDir};
use thiserror::Error;
use trakkin_web::PublicUrl;

use crate::{
    models::auth::OidcSettings,
    runtime::backup::RESTORE_MARKER,
    services::auth::{AuthConfig, AuthPolicy, InitialAdmin},
    storage::connections::ConnectionMasterKey,
};

pub(super) struct Configuration {
    pub(super) auth: AuthConfig,
    pub(super) public_url: PublicUrl,
    pub(super) restore: bool,
    pub(super) bind_address: Option<SocketAddr>,
    pub(super) data_directory: PathBuf,
    pub(super) database_url: Option<String>,
    pub(super) provider_runtime_directory: RuntimeDirectory,
    pub(super) connection_master_key: ConnectionMasterKey,
}

pub(super) enum RuntimeDirectory {
    Configured(PathBuf),
    Temporary(TempDir),
}

#[derive(Debug, Error)]
pub(super) enum ConfigurationError {
    #[error(
        "usage: trakkin [restore | backup DESTINATION | restore-backup ARCHIVE NEW_DATA_DIRECTORY]"
    )]
    Usage,
    #[error("TRAKKIN_APP_PUBLIC_URL must be an HTTP or HTTPS URL with an optional path prefix")]
    PublicUrl,
    #[error(
        "OpenID Connect requires a valid TRAKKIN_APP_OIDC_ISSUER and TRAKKIN_APP_OIDC_CLIENT_ID"
    )]
    Authentication,
    #[error("TRAKKIN_APP_AUTH_ENABLED must be true or false")]
    AuthEnabled,
    #[error(
        "Set either TRAKKIN_APP_INITIAL_ADMIN_PASSWORD or TRAKKIN_APP_INITIAL_ADMIN_OIDC_SUBJECT (at most 255 bytes), not both"
    )]
    InitialAdmin,
    #[error("{0} must be set to a valid nonempty value or unset")]
    InvalidSetting(&'static str),
    #[error(
        "this operation requires managed PostgreSQL without database/master-key overrides; unset TRAKKIN_APP_DATABASE_URL and TRAKKIN_APP_MASTER_KEY"
    )]
    ManagedInstanceRequired,
    #[error("TRAKKIN_APP_BIND is not a valid socket address: {0}")]
    BindAddress(#[source] std::net::AddrParseError),
    #[error("configuration I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("TRAKKIN_APP_MASTER_KEY must be hexadecimal: {0}")]
    MasterKeyEncoding(#[source] hex::FromHexError),
    #[error("TRAKKIN_APP_MASTER_KEY must decode to exactly 32 bytes")]
    MasterKeyLength,
    #[error("connection master-key generation failed: {0}")]
    Random(#[from] getrandom::Error),
}

impl RuntimeDirectory {
    fn temporary() -> io::Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix("trakkin-provider-");
        #[cfg(unix)]
        {
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        builder.tempdir().map(Self::Temporary)
    }

    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Configured(path) => path,
            Self::Temporary(directory) => directory.path(),
        }
    }
}

fn optional_setting(name: &'static str) -> Result<Option<String>, ConfigurationError> {
    match env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        _ => Err(ConfigurationError::InvalidSetting(name)),
    }
}

pub(super) fn bind_address() -> Result<Option<SocketAddr>, ConfigurationError> {
    optional_setting("TRAKKIN_APP_BIND")?
        .map(|address| address.parse().map_err(ConfigurationError::BindAddress))
        .transpose()
}

fn authentication() -> Result<AuthConfig, ConfigurationError> {
    let enabled = optional_setting("TRAKKIN_APP_AUTH_ENABLED")?
        .map(|value| {
            value
                .parse::<bool>()
                .map_err(|_| ConfigurationError::AuthEnabled)
        })
        .transpose()?;
    if enabled == Some(false) {
        return Ok(AuthConfig {
            policy: AuthPolicy::Disabled,
            ..Default::default()
        });
    }
    let provider = match (
        optional_setting("TRAKKIN_APP_OIDC_ISSUER")?,
        optional_setting("TRAKKIN_APP_OIDC_CLIENT_ID")?,
        optional_setting("TRAKKIN_APP_OIDC_CLIENT_SECRET")?,
    ) {
        (None, None, None) => None,
        (Some(issuer), Some(client_id), secret) => Some(
            OidcSettings::new(None, issuer, client_id, secret)
                .ok_or(ConfigurationError::Authentication)?,
        ),
        _ => return Err(ConfigurationError::Authentication),
    };
    let admin = match (
        optional_setting("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD")?,
        optional_setting("TRAKKIN_APP_INITIAL_ADMIN_OIDC_SUBJECT")?,
    ) {
        (None, None) => None,
        (Some(password), None) => Some(InitialAdmin::Password {
            username: optional_setting("TRAKKIN_APP_INITIAL_ADMIN_USERNAME")?
                .unwrap_or_else(|| "admin".into()),
            password,
        }),
        (None, Some(subject)) if subject.len() <= 255 => Some(InitialAdmin::Oidc {
            issuer: provider
                .as_ref()
                .ok_or(ConfigurationError::Authentication)?
                .issuer
                .clone(),
            subject,
        }),
        _ => return Err(ConfigurationError::InitialAdmin),
    };
    let policy = if enabled == Some(true) || admin.is_some() || provider.is_some() {
        AuthPolicy::Required
    } else {
        AuthPolicy::Guided
    };
    Ok(AuthConfig {
        policy,
        provider,
        admin,
    })
}

impl Configuration {
    pub(super) fn load(restore: bool) -> Result<Self, ConfigurationError> {
        let auth = authentication()?;
        let public_url = optional_setting("TRAKKIN_APP_PUBLIC_URL")?
            .map(|value| PublicUrl::parse(&value).ok_or(ConfigurationError::PublicUrl))
            .transpose()?
            .unwrap_or_default();
        let bind_address = bind_address()?;
        let data_directory = data_directory()?;
        let database_url = optional_setting("TRAKKIN_APP_DATABASE_URL")?;
        let master_key = optional_setting("TRAKKIN_APP_MASTER_KEY")?;
        if (database_url.is_some() || master_key.is_some())
            && data_directory.join(RESTORE_MARKER).try_exists()?
        {
            return Err(ConfigurationError::ManagedInstanceRequired);
        }
        let provider_runtime_directory = match env::var_os("TRAKKIN_APP_PROVIDER_RUNTIME_DIR") {
            Some(path) if path.is_empty() => {
                return Err(ConfigurationError::InvalidSetting(
                    "TRAKKIN_APP_PROVIDER_RUNTIME_DIR",
                ));
            }
            Some(path) => RuntimeDirectory::Configured(absolute_path(path.into())?),
            None => RuntimeDirectory::temporary()?,
        };
        let connection_master_key = match master_key {
            Some(value) => decode_master_key(&value)?,
            None => load_or_create_master_key(&data_directory.join("master.key"))?,
        };
        Ok(Self {
            auth,
            public_url,
            restore,
            bind_address,
            data_directory,
            database_url,
            provider_runtime_directory,
            connection_master_key,
        })
    }
}

pub(super) fn data_directory() -> Result<PathBuf, ConfigurationError> {
    let path = env::var_os("TRAKKIN_APP_DATA_DIR").unwrap_or_else(|| ".trakkin".into());
    if path.is_empty() {
        return Err(ConfigurationError::InvalidSetting("TRAKKIN_APP_DATA_DIR"));
    }
    absolute_path(path.into())
}

pub(super) fn absolute_path(path: PathBuf) -> Result<PathBuf, ConfigurationError> {
    Ok(std::path::absolute(path)?)
}

fn decode_master_key(value: &str) -> Result<ConnectionMasterKey, ConfigurationError> {
    let bytes = hex::decode(value).map_err(ConfigurationError::MasterKeyEncoding)?;
    let bytes = <[u8; 32]>::try_from(bytes).map_err(|_| ConfigurationError::MasterKeyLength)?;
    Ok(ConnectionMasterKey::new(bytes))
}

fn read_key(path: &Path) -> io::Result<[u8; 32]> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        use rustix::fs::OFlags;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let mut file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() != 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "master-key files must contain exactly 32 bytes",
        ));
    }
    let mut bytes = [0_u8; 32];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn load_or_create_master_key(path: &Path) -> Result<ConnectionMasterKey, ConfigurationError> {
    match read_key(path) {
        Ok(bytes) => return Ok(ConnectionMasterKey::new(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let directory = path.parent().expect("master key has a data directory");
    fs::create_dir_all(directory)?;
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    let mut pending = NamedTempFile::new_in(directory)?;
    pending.write_all(&bytes)?;
    pending.as_file().sync_all()?;
    match pending.persist_noclobber(path) {
        Ok(_) => {
            #[cfg(unix)]
            File::open(directory)?.sync_all()?;
        }
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => bytes = read_key(path)?,
        Err(error) => return Err(error.error.into()),
    }
    Ok(ConnectionMasterKey::new(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_temporary_runtime_directories_are_removed_on_drop() {
        let configured = tempfile::tempdir().unwrap();
        let temporary = RuntimeDirectory::temporary().unwrap();
        let path = temporary.path().to_owned();
        #[cfg(unix)]
        {
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        }
        fs::write(path.join("provider"), b"binary").unwrap();
        drop(temporary);
        drop(RuntimeDirectory::Configured(configured.path().to_owned()));
        assert!(!path.exists());
        assert!(configured.path().is_dir());
    }

    #[test]
    fn concurrent_first_start_publishes_one_complete_key() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("master.key");
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    load_or_create_master_key(&path).unwrap();
                    read_key(&path).unwrap();
                });
            }
        });
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
        for length in [0, 31, 33, 4096] {
            fs::write(&path, vec![42; length]).unwrap();
            assert!(load_or_create_master_key(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), vec![42; length]);
        }
        #[cfg(unix)]
        {
            let link = directory.path().join("linked");
            fs::write(&path, [42; 32]).unwrap();
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(load_or_create_master_key(&link).is_err());
        }
    }
}
