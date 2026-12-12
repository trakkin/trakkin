use std::{env, ffi::OsString, path::PathBuf};

use super::{
    MainError,
    configuration::{ConfigurationError, absolute_path, data_directory},
    healthcheck::run_healthcheck,
};
use crate::runtime::{backup, key_rotation};

pub(super) enum Command {
    Serve,
    Healthcheck,
    Restore,
    RotateMasterKey,
    Backup(PathBuf),
    RestoreBackup(PathBuf, PathBuf),
}

impl Command {
    pub(super) fn parse(args: &[OsString]) -> Result<Self, ConfigurationError> {
        match args {
            [] => Ok(Self::Serve),
            [command] if command == "healthcheck" => Ok(Self::Healthcheck),
            [command] if command == "restore" => Ok(Self::Restore),
            [command] if command == "rotate-master-key" => Ok(Self::RotateMasterKey),
            [command, path] if command == "backup" && !path.is_empty() => {
                Ok(Self::Backup(path.into()))
            }
            [command, archive, destination]
                if command == "restore-backup"
                    && !archive.is_empty()
                    && !destination.is_empty() =>
            {
                Ok(Self::RestoreBackup(archive.into(), destination.into()))
            }
            _ => Err(ConfigurationError::Usage),
        }
    }

    pub(super) async fn execute(self) -> Result<(), MainError> {
        match self {
            Self::Serve => super::run(false).await,
            Self::Restore => super::run(true).await,
            Self::Healthcheck => run_healthcheck().map_err(MainError::Healthcheck),
            Self::RotateMasterKey => {
                require_managed_instance()?;
                key_rotation::rotate(&data_directory()?).await?;
                println!(
                    "Master key rotated. Existing backups still use the old key. Create a new backup now."
                );
                Ok(())
            }
            Self::Backup(destination) => {
                require_managed_instance()?;
                backup::create(&data_directory()?, &absolute_path(destination)?)?;
                eprintln!("Backup created. Keep it private: it contains keys and credentials.");
                Ok(())
            }
            Self::RestoreBackup(archive, destination) => {
                require_managed_instance()?;
                backup::restore(&archive, &absolute_path(destination)?)?;
                eprintln!(
                    "Backup restored. Set TRAKKIN_APP_DATA_DIR to the restored directory and start Trakkin. \
                     Refresh your provider sources and check for unconfirmed changes before resuming sync."
                );
                Ok(())
            }
        }
    }
}

fn require_managed_instance() -> Result<(), ConfigurationError> {
    if ["TRAKKIN_APP_DATABASE_URL", "TRAKKIN_APP_MASTER_KEY"]
        .iter()
        .any(|key| env::var_os(key).is_some())
    {
        return Err(ConfigurationError::ManagedInstanceRequired);
    }
    Ok(())
}
