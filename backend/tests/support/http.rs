use std::sync::Arc;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::Value;
use time::OffsetDateTime;
use tower::ServiceExt;
use trakkin::{
    adapters::contract::{
        AdapterAuthenticationMethod, AdapterAuthenticationStep, AdapterBinaryAsset,
    },
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        ChangeProviderUpdatePolicy, InspectProviderRelease, InstallProvider, ProviderApiFuture,
        ProviderRegistryApi, ProviderReleaseInspectionSnapshot, ProviderSnapshot,
        ProviderSourceSnapshot, RefreshProviderSource, RemoveProvider, RemoveProviderSource,
        SharedProviderRegistry, TrustProviderSource, UpdateProvider,
    },
    services::{
        assets::{AssetFuture, BinaryAssetInteraction, ReadItemArtwork},
        connections::{
            CancelConnectionAuthentication, ConnectionFuture, ConnectionInspection,
            ConnectionInteraction, ContinueConnectionAuthentication, InspectConnection,
            StartConnectionAuthentication, StartedConnectionAuthentication,
        },
    },
};
use trakkin_provider_sdk::control::model::{
    AccountSnapshot, AuthenticationPrompt, AuthenticationState, ConfigurationField,
    ConfigurationOption, ConfigurationValueKind, Key, ScalarValue, Term,
};
use uuid::Uuid;

pub const CONNECTION_ID: Uuid = Uuid::from_u128(1);
pub const SOURCE_ID: Uuid = Uuid::from_u128(3);

struct StaticProviderRegistry;

pub struct StaticConnectionInteraction;

pub struct StaticBinaryAssetInteraction;

pub fn static_provider_registry() -> SharedProviderRegistry {
    Arc::new(StaticProviderRegistry)
}

impl ProviderRegistryApi for StaticProviderRegistry {
    fn provider_history(
        &self,
        _provider_id: String,
    ) -> ProviderApiFuture<'_, trakkin::models::providers::ProviderHistorySnapshot> {
        unsupported_provider_operation()
    }

    fn rollback_provider(
        &self,
        _command: trakkin::models::providers::RollbackProvider,
    ) -> ProviderApiFuture<'_, ProviderSnapshot> {
        unsupported_provider_operation()
    }

    fn ensure_provider_installed(&self, _provider_id: &str) -> ProviderApiFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn list_provider_sources(&self) -> ProviderApiFuture<'_, Vec<ProviderSourceSnapshot>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn trust_provider_source(
        &self,
        _command: TrustProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        unsupported_provider_operation()
    }

    fn change_provider_source_trust(
        &self,
        _command: trakkin::models::providers::ChangeProviderSourceTrust,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        unsupported_provider_operation()
    }

    fn change_provider_source_checks(
        &self,
        _command: trakkin::models::providers::ChangeProviderSourceChecks,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        unsupported_provider_operation()
    }

    fn refresh_provider_source(
        &self,
        _command: RefreshProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        unsupported_provider_operation()
    }

    fn remove_provider_source(&self, _command: RemoveProviderSource) -> ProviderApiFuture<'_, ()> {
        unsupported_provider_operation()
    }

    fn inspect_provider_release(
        &self,
        _command: InspectProviderRelease,
    ) -> ProviderApiFuture<'_, ProviderReleaseInspectionSnapshot> {
        unsupported_provider_operation()
    }

    fn list_providers(&self) -> ProviderApiFuture<'_, Vec<ProviderSnapshot>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn install_provider(
        &self,
        _command: InstallProvider,
    ) -> ProviderApiFuture<'_, ProviderSnapshot> {
        unsupported_provider_operation()
    }

    fn update_provider(&self, _command: UpdateProvider) -> ProviderApiFuture<'_, ProviderSnapshot> {
        unsupported_provider_operation()
    }

    fn change_provider_update_policy(
        &self,
        _command: ChangeProviderUpdatePolicy,
    ) -> ProviderApiFuture<'_, ProviderSnapshot> {
        unsupported_provider_operation()
    }

    fn remove_provider(&self, _command: RemoveProvider) -> ProviderApiFuture<'_, ()> {
        unsupported_provider_operation()
    }
}

fn unsupported_provider_operation<T>() -> ProviderApiFuture<'static, T> {
    Box::pin(async {
        Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "provider operation is unavailable in this test",
        ))
    })
}

impl ConnectionInteraction for StaticConnectionInteraction {
    fn inspect_connection(
        &self,
        _user_id: uuid::Uuid,
        _command: InspectConnection,
    ) -> ConnectionFuture<'_, ConnectionInspection, ApplicationError> {
        Box::pin(async {
            Ok(ConnectionInspection {
                description: vec![secret_configuration_field()],
                validation: Vec::new(),
                authentication_methods: vec![AdapterAuthenticationMethod {
                    key: "fixture/device".to_owned(),
                    display_name: "Device".to_owned(),
                    interactions: vec![Term {
                        namespace: "fixture".to_owned(),
                        name: "browser".to_owned(),
                    }],
                    fields: Vec::new(),
                }],
                settings: Vec::new(),
                configured_secret_keys: Vec::new(),
            })
        })
    }

    fn start_connection_authentication(
        &self,
        _user_id: uuid::Uuid,
        command: StartConnectionAuthentication,
    ) -> ConnectionFuture<'_, StartedConnectionAuthentication, ApplicationError> {
        Box::pin(async move {
            let cancellable = command.method == "fixture/cancel";
            Ok(StartedConnectionAuthentication {
                authentication_id: command.authentication_id,
                step: AdapterAuthenticationStep {
                    authentication_id: if cancellable {
                        "provider-cancel-auth"
                    } else {
                        "provider-device-auth"
                    }
                    .to_owned(),
                    state: if cancellable {
                        AuthenticationState::Waiting {
                            prompt: None,
                            retry_after: None,
                        }
                    } else {
                        AuthenticationState::InputRequired {
                            prompt: AuthenticationPrompt {
                                message: "Enter the fixture authentication code".to_owned(),
                                verification_url: "https://example.invalid/fixture".to_owned(),
                                user_code: "FIXTURE".to_owned(),
                                fields: Vec::new(),
                            },
                            retry_after: None,
                        }
                    },
                },
            })
        })
    }

    fn continue_connection_authentication(
        &self,
        _user_id: uuid::Uuid,
        _command: ContinueConnectionAuthentication,
    ) -> ConnectionFuture<'_, AdapterAuthenticationStep, ApplicationError> {
        Box::pin(async {
            Ok(AdapterAuthenticationStep {
                authentication_id: "provider-device-auth".to_owned(),
                state: AuthenticationState::Completed {
                    accounts: vec![AccountSnapshot {
                        key: Key::new("fixture", "authenticated"),
                        display_name: "Authenticated".to_owned(),
                    }],
                },
            })
        })
    }

    fn cancel_connection_authentication(
        &self,
        _user_id: uuid::Uuid,
        _command: CancelConnectionAuthentication,
    ) -> ConnectionFuture<'_, (), ApplicationError> {
        Box::pin(async { Ok(()) })
    }
}

impl BinaryAssetInteraction for StaticBinaryAssetInteraction {
    fn read_directory_artwork(
        &self,
        _command: trakkin::services::assets::ReadDirectoryArtwork,
    ) -> AssetFuture<'_, AdapterBinaryAsset, ApplicationError> {
        Box::pin(async {
            Err(ApplicationError::internal(
                "unexpected directory artwork read",
            ))
        })
    }

    fn read_item_artwork(
        &self,
        command: ReadItemArtwork,
    ) -> AssetFuture<'_, AdapterBinaryAsset, ApplicationError> {
        Box::pin(async move {
            assert_eq!(command.source_id, SOURCE_ID);
            assert_eq!(command.provider_item_key.namespace(), "fixture");
            assert_eq!(command.provider_item_key.value(), b"item.0");
            assert_eq!(command.asset_key.namespace(), "fixture.asset");
            assert_eq!(command.asset_key.value(), b"poster");
            Ok(AdapterBinaryAsset {
                content: b"poster-bytes".to_vec(),
                content_type: "image/jpeg".to_owned(),
                full_length: 12,
                sha256_digest: vec![0xab; 32],
                cache_control: "public, max-age=300".to_owned(),
            })
        })
    }
}

fn secret_configuration_field() -> ConfigurationField {
    ConfigurationField {
        key: "token".to_owned(),
        display_name: "Token".to_owned(),
        value_kind: ConfigurationValueKind::Text,
        required: true,
        secret: true,
        options: vec![ConfigurationOption {
            value: ScalarValue::Text("secret-option".into()),
            display_name: "Secret option".to_owned(),
        }],
        default_value: Some(ScalarValue::Text("secret-default".into())),
        placeholder: "Token".to_owned(),
        options_only: false,
    }
}

pub async fn request(router: &axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router
        .clone()
        .oneshot(request)
        .await
        .expect("HTTP request completes");
    let status = response.status();
    let body = response
        .into_body()
        .collect()
        .await
        .expect("response body is collected")
        .to_bytes();
    let value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).expect("response body is JSON")
    };
    (status, value)
}

pub fn timestamp(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_900_000_000 + second).expect("test timestamp is valid")
}
