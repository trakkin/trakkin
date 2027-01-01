use std::{collections::BTreeMap, fs, path::Path, sync::Arc};

use anyhow::Result;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{self, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use trakkin_provider_release::{
    PROVIDER_ARTIFACT_TYPE, PROVIDER_BINARY_MEDIA_TYPE, PROVIDER_METADATA_MEDIA_TYPE,
    PROVIDER_SCHEMA, release_tag,
};
use trakkin_provider_sdk::PROTOCOL_VERSION;

use crate::{SERVICES, Service, art};

const INDEX: &str = "application/vnd.oci.image.index.v1+json";
const MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";

#[derive(Default)]
pub struct Registry {
    tags: BTreeMap<String, String>,
    objects: BTreeMap<String, (&'static str, Bytes)>,
}

impl Registry {
    pub fn load(directory: &Path, updates: bool) -> Result<Self> {
        let mut this = Self::default();
        let arch = match std::env::consts::ARCH {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            other => anyhow::bail!("unsupported demo platform: {other}"),
        };
        let config = this.object("application/vnd.oci.empty.v1+json", b"{}".to_vec());
        for service in SERVICES {
            let icon = art::picture(service.color(), 128, 128)?;
            let icon = format!("data:image/png;base64,{}", BASE64_STANDARD.encode(icon));
            for &version in if service == Service::TvTracker && updates {
                &["1.0.0", "1.1.0"][..]
            } else {
                &["1.0.0"][..]
            } {
                let id = service.id();
                let filename = if version == "1.1.0" {
                    "tv-tracker-next"
                } else {
                    service.slug()
                };
                let binary = this.object(
                    PROVIDER_BINARY_MEDIA_TYPE,
                    fs::read(directory.join(filename))?,
                );
                let metadata = json!({
                    "schema": PROVIDER_SCHEMA,
                    "id": id,
                    "name": service.to_string(),
                    "version": version,
                    "description": format!("Local demo provider for {service}."),
                    "platforms": [format!("linux/{arch}")],
                    "protocol": PROTOCOL_VERSION.to_string(),
                    "icon": icon,
                });
                let meta =
                    this.object(PROVIDER_METADATA_MEDIA_TYPE, serde_json::to_vec(&metadata)?);
                let image = json!({
                    "schemaVersion": 2,
                    "mediaType": MANIFEST,
                    "artifactType": PROVIDER_ARTIFACT_TYPE,
                    "config": config,
                    "layers": [meta, binary],
                });
                let mut manifest = this.object(MANIFEST, serde_json::to_vec(&image)?);
                manifest["platform"] = json!({ "architecture": arch, "os": "linux" });
                let release = json!({
                    "schemaVersion": 2,
                    "mediaType": INDEX,
                    "artifactType": PROVIDER_ARTIFACT_TYPE,
                    "manifests": [manifest],
                });
                let index = this.object(INDEX, serde_json::to_vec(&release)?);
                let tag = release_tag(id, &version.parse()?).unwrap();
                this.tags
                    .insert(tag, index["digest"].as_str().unwrap().into());
            }
        }
        Ok(this)
    }

    pub fn digests(&self) -> BTreeMap<&'static str, &str> {
        let version = "1.0.0".parse().unwrap();
        SERVICES
            .into_iter()
            .map(|service| {
                let tag = release_tag(service.id(), &version).unwrap();
                (service.id(), self.tags[&tag].as_str())
            })
            .collect()
    }

    pub fn router(self: &Arc<Self>) -> Router {
        Router::new()
            .route("/v2/", get(async || Json(json!({}))))
            .route("/v2/demo/providers/tags/list", get(tags))
            .route("/v2/demo/providers/manifests/{reference}", get(fetch))
            .route("/v2/demo/providers/blobs/{reference}", get(fetch))
            .with_state(self.clone())
    }

    fn object(&mut self, media: &'static str, data: Vec<u8>) -> Value {
        let digest = format!("sha256:{}", hex::encode(Sha256::digest(&data)));
        let descriptor = json!({ "mediaType": media, "digest": digest, "size": data.len() });
        self.objects.insert(digest, (media, Bytes::from(data)));
        descriptor
    }
}

async fn tags(State(registry): State<Arc<Registry>>) -> Json<Value> {
    let tags: Vec<_> = registry.tags.keys().collect();
    Json(json!({ "name": "demo/providers", "tags": tags }))
}

async fn fetch(
    State(registry): State<Arc<Registry>>,
    extract::Path(reference): extract::Path<String>,
) -> Response {
    let digest = registry.tags.get(&reference).unwrap_or(&reference);
    let Some((kind, bytes)) = registry.objects.get(digest) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE.as_str(), *kind),
            ("docker-content-digest", digest.as_str()),
        ],
        bytes.clone(),
    )
        .into_response()
}
