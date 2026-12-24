use std::{
    env,
    ffi::OsString,
    fs::File,
    io::{self, IsTerminal},
    path::PathBuf,
    process::Stdio,
};

use super::{
    MainError,
    configuration::{Configuration, ConfigurationError, data_directory},
    healthcheck::run_healthcheck,
};
use crate::{
    runtime::{
        dump::{self, DumpError, RemovedCredentials},
        key_rotation,
    },
    storage::database::DatabaseRuntime,
};

pub(super) enum Command {
    Serve,
    Healthcheck,
    Dump,
    Restore(Option<PathBuf>),
    RotateMasterKey,
}

impl Command {
    pub(super) fn parse(args: &[OsString]) -> Result<Self, ConfigurationError> {
        match args {
            [] => Ok(Self::Serve),
            [command] if command == "healthcheck" => Ok(Self::Healthcheck),
            [command] if command == "dump" => Ok(Self::Dump),
            [command] if command == "restore" => Ok(Self::Restore(None)),
            [command, file] if command == "restore" && !file.is_empty() => {
                Ok(Self::Restore(Some(file.into())))
            }
            [command] if command == "rotate-master-key" => Ok(Self::RotateMasterKey),
            _ => Err(ConfigurationError::Usage),
        }
    }

    pub(super) async fn execute(self) -> Result<(), MainError> {
        match self {
            Self::Serve => super::run().await,
            Self::Healthcheck => run_healthcheck().map_err(MainError::Healthcheck),
            Self::Dump => {
                require_embedded_database()?;
                if io::stdout().is_terminal() {
                    return Err(ConfigurationError::TerminalOutput.into());
                }
                dump::create(&data_directory()?, Stdio::inherit())
                    .await
                    .map_err(MainError::Dump)
            }
            Self::Restore(file) => {
                let removed = match file {
                    Some(file) => restore_dump(file).await?,
                    None => secure_database(Configuration::load()?)
                        .await
                        .map_err(MainError::Restore)?,
                };
                report_restore(&removed);
                Ok(())
            }
            Self::RotateMasterKey => {
                require_managed_instance()?;
                key_rotation::rotate(&data_directory()?).await?;
                println!(
                    "Master key rotated. Copy the new master.key to a safe place. Older dumps still need the old key."
                );
                Ok(())
            }
        }
    }
}

async fn restore_dump(file: PathBuf) -> Result<RemovedCredentials, MainError> {
    require_embedded_database()?;
    let input = if file.as_os_str() == "-" {
        Stdio::inherit()
    } else {
        File::open(file)
            .map_err(|error| MainError::Restore(error.into()))?
            .into()
    };
    let configuration = Configuration::load()?;
    dump::restore(
        &configuration.data_directory,
        input,
        &configuration.connection_master_key,
    )
    .await
    .map_err(MainError::Restore)
}

async fn secure_database(configuration: Configuration) -> Result<RemovedCredentials, DumpError> {
    let database = match &configuration.database_url {
        Some(database_url) => DatabaseRuntime::connect(database_url).await?,
        None => DatabaseRuntime::start(&configuration.data_directory).await?,
    };
    let removed = dump::secure(&database.pool(), &configuration.connection_master_key).await;
    database.shutdown().await?;
    removed
}

fn report_restore(removed: &RemovedCredentials) {
    println!(
        "Restore complete. Automatic runs are off until you enable them again.\n\
         Start Trakkin, refresh your provider sources, then check for uncertain changes."
    );
    if !removed.connections.is_empty() || removed.openid_connect {
        println!("\nThis instance has a different master key, so these credentials were removed:");
        for connection in &removed.connections {
            println!("- {connection}");
        }
        if removed.openid_connect {
            println!("- OpenID Connect sign-in");
        }
        println!(
            "Enter them again in Trakkin. To keep them instead, put the original master key in \
             place and repeat the restore."
        );
    }
}

fn require_embedded_database() -> Result<(), ConfigurationError> {
    if env::var_os("TRAKKIN_APP_DATABASE_URL").is_some() {
        return Err(ConfigurationError::ExternalDatabase);
    }
    Ok(())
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
