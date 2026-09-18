#[path = "process_conformance/connections.rs"]
mod connections;

use std::{io, time::Duration};

use trakkin_provider_sdk::{
    control::{self, ControlResult, ProviderControl, model},
    library, read_launch_request, serve_provider,
};

const PROVIDER: &str = "dev.trakkin.process-test";

struct Fixture {
    validation_disabled: bool,
    secrets: std::sync::OnceLock<Vec<model::SecretValue>>,
}

#[tonic::async_trait]
impl library::LibraryProvider for Fixture {
    async fn list_items(
        &self,
        source: library::Key,
        cursor: Option<String>,
        _: u32,
    ) -> library::Result<library::ItemPage> {
        if source != library::Key::new("fixture", "library") {
            return Err(library::Failure::invalid("unexpected source"));
        }
        if cursor.as_deref() == Some("verify") {
            assert_eq!(self.secrets.get().unwrap()[0].value, b"original");
        }
        Ok(library::ItemPage {
            items: vec![library::Item {
                key: "book/1".into(),
                capability_profile: "book".into(),
                title: "Fixture book".into(),
                addresses: vec![trakkin_provider_sdk::library::ContentAddress::reference(
                    "bindery.example://Shelf / Opaque edition",
                )],
                ..Default::default()
            }],
            cursor: None,
            complete: true,
        })
    }
}

#[control::async_trait]
impl ProviderControl for Fixture {
    async fn validate_connection(
        &self,
        _: model::ConnectionConfiguration,
    ) -> ControlResult<Vec<model::FieldProblem>> {
        if self.validation_disabled {
            return Err(library::Failure::invalid("fresh validation is unavailable"));
        }
        Ok(Vec::new())
    }

    async fn open_connection(
        &self,
        config: model::ConnectionConfiguration,
    ) -> ControlResult<model::OpenConnectionResult> {
        self.secrets.set(config.secrets).unwrap();
        Ok(model::OpenConnectionResult {
            accounts: vec![model::AccountSnapshot {
                key: model::Key::new("fixture", "account"),
                display_name: "Account".into(),
            }],
        })
    }

    async fn discover_sources(&self) -> ControlResult<model::DiscoverSourcesResult> {
        Ok(model::DiscoverSourcesResult {
            sources: vec![model::SourceSnapshot {
                key: model::Key::new("fixture", "library"),
                account_key: model::Key::new("fixture", "account"),
                display_name: "Library".into(),
                kind: model::Term {
                    namespace: "fixture".into(),
                    name: "library".into(),
                },
                availability: model::SourceAvailability::Available,
            }],
        })
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if std::env::args_os().nth(1).as_deref() == Some("--provider".as_ref()) {
        let launch = read_launch_request(io::stdin().lock()).expect("host bootstrap");
        let fixture = Fixture {
            secrets: Default::default(),
            validation_disabled: launch.process_instance_id == "inspect-ready",
        };
        serve_provider(&launch, fixture, io::stdout())
            .await
            .expect("fixture server");
    } else {
        tokio::time::timeout(Duration::from_secs(30), connections::exercise_connection())
            .await
            .expect("connection conformance timed out");
    }
}
