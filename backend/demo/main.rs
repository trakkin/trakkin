use std::{fs, fs::TryLockError, net::Ipv4Addr, path::Path, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    extract::{Path as Route, State},
    http::{StatusCode, header},
    routing::get,
};
use clap::{Parser, Subcommand};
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
    storage::{connections::ConnectionMasterKey, database::DatabaseRuntime},
};
use trakkin_fixtures::{
    Options, SECOND_PART, SERVICES, Scenario, Service, Size, Universe, corpus,
    git::GitService,
    registry::Registry,
    sandbox::{Sandbox, read, save},
    upstream::{Fault, Library},
};
use trakkin_provider_sdk::control::MAX_IMAGE_BYTES;
use trakkin_web::PublicUrl;
use uuid::Uuid;

#[derive(Parser)]
#[command(args_conflicts_with_subcommands = true)]
struct Args {
    #[command(flatten)]
    options: Options,
    #[arg(long, default_value_t = 18725)]
    port: u16,
    #[arg(long, default_value_t = 18726)]
    services_port: u16,
    #[arg(long, help = "Verify the selected scenario in a disposable sandbox")]
    check: bool,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    Advance {
        #[arg(long, default_value = "simkl")]
        provider: Service,
        #[arg(long, default_value_t = 8)]
        item: u32,
    },
    Fail {
        #[arg(long, default_value = "anilist")]
        provider: Service,
        #[arg(long, default_value = "write")]
        operation: Fault,
    },
    Restore {
        #[arg(long)]
        provider: Option<Service>,
    },
    Change,
    Reset,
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

async fn client(root: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new("node")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../frontend"))
        .args(["--import", "tsx", "tests/demo.ts"])
        .arg(root.join("session.json"))
        .args(args)
        .kill_on_drop(true)
        .status()
        .await?;
    ensure!(status.success(), "Demo client failed during {}", args[0]);
    Ok(())
}

async fn command(parent: &Path, action: Action) -> Result<()> {
    let root = parent.join("demo");
    if matches!(action, Action::Reset) {
        return Sandbox::remove(parent);
    }
    const STOPPED: &str = "The demo isn't running. Start it with `mise run demo`.";
    let world = Sandbox::load(&root).context(STOPPED)?;
    let session = fs::File::open(root.join("session.json")).context(STOPPED)?;
    match session.try_lock_shared() {
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(error)) => return Err(error.into()),
        Ok(()) => anyhow::bail!(STOPPED),
    }
    let credentials: Credentials = read(&root.join("credentials.json"))?;
    let library = Library::open(root.join("upstream"), world, credentials.token.to_string())?;
    match action {
        Action::Advance { provider, item } => {
            let entry = library.advance(provider, item)?;
            client(
                &root,
                &["advance", provider.provider_id(), &item.to_string()],
            )
            .await?;
            println!(
                "{provider}: {} \u{2192} {} ticks",
                entry.title, entry.progress
            );
        }
        Action::Fail {
            provider,
            operation,
        } => library.fault(provider, Some(operation))?,
        Action::Restore { provider } => {
            for service in SERVICES
                .into_iter()
                .filter(|s| provider.is_none_or(|p| p == *s))
            {
                library.fault(service, None)?;
                client(&root, &["restore", service.provider_id()]).await?;
            }
        }
        Action::Change => {
            {
                let _lock = library.lock()?;
                corpus::correct(&root.join("video.git"))?;
            }
            client(&root, &["change"]).await?;
        }
        Action::Reset => unreachable!(),
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = Args::parse();
    let parent = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../target/app"));
    if let Some(action) = args.action {
        return command(parent, action).await;
    }
    if args.check {
        args.options.size.get_or_insert(Size::Tiny);
    }
    let temp = args.check.then(tempfile::tempdir).transpose()?;
    let sandbox = Sandbox::open(temp.as_ref().map_or(parent, |t| t.path()), &args.options)?;
    let root = &sandbox.root;
    let world = &sandbox.world;
    let listen = async |port| {
        TcpListener::bind((Ipv4Addr::LOCALHOST, if args.check { 0 } else { port })).await
    };
    let ui = listen(args.port).await?;
    let address = ui.local_addr()?;
    let listener = listen(args.services_port).await?;
    let port = listener.local_addr()?.port();
    let Credentials { key, token, .. } = Credentials::open(root, port)?;
    let library = Library::open(root.join("upstream"), world.clone(), token.to_string())?;
    corpus::publish(root, world)?;
    let binaries = std::env::var_os("TRAKKIN_FIXTURE_BINARIES")
        .context("Use mise run demo to build the fixture providers")?;
    let registry = Arc::new(Registry::load(
        Path::new(&binaries),
        world.has(Scenario::Updates),
    )?);
    let services = library
        .router()
        .merge(registry.router())
        .merge(artwork(world.clone())?)
        .merge(GitService::new(root.clone()).router("/video.git/{*path}"))
        .merge(GitService::new(root.clone()).router("/print.git/{*path}"));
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
    let local = format!("http://127.0.0.1:{port}");
    let database = open_database(&data).await?;
    let pool = database.pool();
    let host = Host::from_database(database, OffsetDateTime::now_utc())
        .await?
        .with_repository_mirrors(
            [
                (
                    "https://ghcr.io/trakkin/trakkin-providers".into(),
                    format!("{local}/demo/providers"),
                ),
                (
                    "https://github.com/trakkin/trakkin-mappings-video.git".into(),
                    format!("{local}/video.git"),
                ),
                (
                    "https://github.com/trakkin/trakkin-mappings-print.git".into(),
                    format!("{local}/print.git"),
                ),
            ]
            .into(),
        );
    let instance = host
        .instance(PublicUrl::default(), Some(address), &auth)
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
    sqlx::query("UPDATE app_users SET name = $1 WHERE admin AND name = 'demo'")
        .bind(trakkin_fixtures::MAINTAINER)
        .execute(&pool)
        .await?;
    let router = trakkin::http::router(host.application(), data);
    let session = root.join("session.json");
    let launch = async {
        save(
            &session,
            &json!({
                "port": address.port(), "root": root_path, "services": port, "token": token,
                "digests": registry.digests(), "secondPart": world.split().then_some(SECOND_PART),
                "empty": world.has(Scenario::Empty), "stale": world.has(Scenario::Stale),
            }),
        )?;
        if !root.join("ready").try_exists()? && !world.has(Scenario::Empty) {
            client(root, &["seed"]).await?;
            library.apply_scenario()?;
            fs::write(root.join("ready"), [])?;
        }
        if args.check {
            return client(root, &["check"]).await;
        }
        let active = fs::File::open(&session)?;
        active.try_lock()?;
        eprintln!(
            "Demo ready: http://{address}{root_path} (sign in with demo / trakkin-demo)\nProviders and mappings use local fixtures at {local}.\nState: {}",
            root.display()
        );
        std::future::pending().await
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

// The fixture providers only speak HTTP to the loopback services. Keep TLS and the
// list of permitted artwork URLs on this side of the connection.
fn artwork(world: Universe) -> Result<Router> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .build()?;
    Ok(Router::new()
        .route("/artwork/{service}/{id}", get(fetch_artwork))
        .with_state((world, client)))
}

async fn fetch_artwork(
    State((world, client)): State<(Universe, reqwest::Client)>,
    Route((service, id)): Route<(Service, u32)>,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    let url = world.artwork(service, id).ok_or(StatusCode::NOT_FOUND)?;
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    let kind = response
        .headers()
        .get(header::CONTENT_TYPE)
        .filter(|value| {
            matches!(
                value.as_bytes(),
                b"image/jpeg" | b"image/png" | b"image/webp"
            )
        })
        .cloned()
        .ok_or(StatusCode::BAD_GATEWAY)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?
    {
        if (bytes.len() + chunk.len()) as u64 > MAX_IMAGE_BYTES {
            return Err(StatusCode::BAD_GATEWAY);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(([(header::CONTENT_TYPE, kind)], bytes))
}

async fn open_database(path: &Path) -> Result<DatabaseRuntime> {
    let database = DatabaseRuntime::start(path).await?;
    // Unsigned simulators must never inherit the production registry's signing identity.
    sqlx::query("UPDATE provider_sources SET id = gen_random_uuid() WHERE id = $1")
        .bind(uuid::uuid!("714f3570-8870-4c39-a621-27fb1307b610"))
        .execute(&database.pool())
        .await?;
    Ok(database)
}

#[tokio::test]
async fn only_a_live_session_accepts_changes() -> Result<()> {
    let parent = tempfile::tempdir()?;
    let sandbox = Sandbox::open(parent.path(), &Options::default())?;
    Credentials::open(&sandbox.root, 18726)?;
    let path = sandbox.root.join("session.json");
    save(&path, &json!({}))?;
    let fail = || {
        command(
            parent.path(),
            Action::Fail {
                provider: Service::TvTracker,
                operation: Fault::Read,
            },
        )
    };
    assert!(fail().await.is_err());
    let session = fs::File::open(&path)?;
    session.try_lock()?;
    fail().await?;
    drop(session);
    let stopped = command(parent.path(), Action::Restore { provider: None }).await;
    assert!(stopped.is_err());
    let fault: Option<Fault> = read(&sandbox.root.join("upstream/tv-tracker"))?;
    assert_eq!(fault, Some(Fault::Read));
    Ok(())
}
