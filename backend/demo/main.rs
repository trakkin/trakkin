#[path = "../tests/support/isolated.rs"]
mod isolated;

use std::{fs, net::Ipv4Addr, path::Path, sync::Arc};

use anyhow::{Context, Result, ensure};
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use tokio::{
    net::TcpListener,
    process::Command,
    signal::unix::{SignalKind, signal},
};
use trakkin::{
    runtime::host::Host,
    services::auth::{AuthConfig, AuthPolicy, InitialAdmin},
    storage::connections::ConnectionMasterKey,
};
use trakkin_fixtures::{
    corpus,
    git::GitService,
    registry::Registry,
    sandbox::{Sandbox, read, save},
    upstream::Library,
};
use trakkin_web::PublicUrl;
use uuid::Uuid;

#[derive(Parser)]
struct Args {
    #[arg(long, default_value_t = 18725)]
    port: u16,
    #[arg(long, default_value_t = 18726)]
    services_port: u16,
    #[arg(long, help = "Discard only the local demo sandbox before starting")]
    reset: bool,
}

#[derive(Deserialize, Serialize)]
struct Credentials {
    key: [u8; 32],
    token: Uuid,
    services: u16,
}

impl Credentials {
    fn open(root: &Path, port: u16) -> Result<Self> {
        let path = root.join("credentials.json");
        if path.try_exists()? {
            let saved: Self = read(&path)?;
            ensure!(saved.services == port, "Services port changed; use --reset");
            return Ok(saved);
        }
        let mut key = [0; 32];
        getrandom::fill(&mut key).map_err(|e| anyhow::anyhow!("{e}"))?;
        let credentials = Self {
            key,
            token: Uuid::new_v4(),
            services: port,
        };
        save(&path, &credentials)?;
        Ok(credentials)
    }
}

async fn seed(session: &Path) -> Result<()> {
    let status = Command::new("node")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../frontend"))
        .args(["--import", "tsx", "tests/demo.ts"])
        .arg(session)
        .kill_on_drop(true)
        .status()
        .await?;
    ensure!(status.success(), "Demo libraries could not be added");
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let parent = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../target"));
    let sandbox = Sandbox::open(parent, args.reset)?;
    let root = &sandbox.root;
    let world = &sandbox.world;
    let ui = TcpListener::bind((Ipv4Addr::LOCALHOST, args.port)).await?;
    let address = ui.local_addr()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, args.services_port)).await?;
    let port = listener.local_addr()?.port();
    let Credentials { key, token, .. } = Credentials::open(root, port)?;
    let library = Library::open(root.join("upstream"), world.clone(), token.to_string())?;
    corpus::generate(&root.join("corpus.git"), world)?;
    let binaries = std::env::var_os("TRAKKIN_FIXTURE_BINARIES")
        .context("Use mise run demo to build the fixture providers")?;
    let registry = Arc::new(Registry::load(Path::new(&binaries))?);
    let services = library
        .router()
        .merge(registry.router())
        .merge(GitService::new(root.clone()).router("/corpus.git/{*path}"));
    let mut term = signal(SignalKind::terminate())?;
    let data = root.join("app");
    let auth = AuthConfig {
        policy: AuthPolicy::Required,
        admin: Some(InitialAdmin::Password {
            username: "demo".into(),
            password: "trakkin-demo".into(),
        }),
        ..Default::default()
    };
    let host =
        Host::from_database(isolated::start(&data).await?, OffsetDateTime::now_utc()).await?;
    let instance = host
        .instance(&data, PublicUrl::default(), Some(address), &auth)
        .await?;
    let root_path = instance.root_path();
    let host = host
        .into_runtime(
            &data,
            root.join("runtime"),
            ConnectionMasterKey::new(key),
            auth,
            instance,
        )
        .await?;
    let router = trakkin::http::router(host.application(), data);
    let session = root.join("session.json");
    let launch = async {
        save(
            &session,
            &json!({
                "port": address.port(), "root": root_path, "services": port, "token": token,
                "digests": registry.digests(),
            }),
        )?;
        if !root.join("ready").try_exists()? {
            seed(&session).await?;
            fs::write(root.join("ready"), [])?;
        }
        eprintln!(
            "Demo ready: http://{address}{root_path} (sign in with demo / trakkin-demo)\nRegistry: http://127.0.0.1:{port}/demo/providers\nMappings: http://127.0.0.1:{port}/corpus.git\nState: {}",
            root.display()
        );
        std::future::pending::<Result<()>>().await
    };
    let result = tokio::select! {
        result = axum::serve(ui, router) => result.map_err(Into::into),
        result = axum::serve(listener, services) => result.map_err(Into::into),
        result = launch => result,
        result = tokio::signal::ctrl_c() => result.map_err(Into::into),
        _ = term.recv() => Ok(()),
    };
    let cleared = fs::remove_file(session);
    host.shutdown().await?;
    result?;
    cleared?;
    Ok(())
}
