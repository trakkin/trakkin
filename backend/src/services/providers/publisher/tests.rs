#[cfg(feature = "embedded-database")]
use std::sync::Arc;

use sigstore_verify::{
    crypto::KeyPair,
    types::{PayloadBytes, pae},
};
#[cfg(feature = "embedded-database")]
use time::OffsetDateTime;

use super::*;
#[cfg(feature = "embedded-database")]
use crate::{
    adapters::provider_oci::{Attestations, ProviderArtifactSource, ProviderReleasesFuture},
    models::providers::{RemoveProviderSource, TrustProviderSource},
    services::providers::tests::fixtures,
};

const ISSUER: &str = "https://token.actions.githubusercontent.com";
const IDENTITY: &str =
    "https://github.com/example/books/.github/workflows/release.yaml@refs/heads/main";
const REPOSITORY: &str = "registry.example.org/books";

#[cfg(feature = "embedded-database")]
struct AttestedReleases(Vec<Vec<u8>>);

#[cfg(feature = "embedded-database")]
impl ProviderArtifactSource for AttestedReleases {
    fn list_releases<'a>(&'a self, _: &'a ProviderSourceSnapshot) -> ProviderReleasesFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn attestations<'a>(&'a self, _: &'a str, _: &'a str) -> Attestations<'a> {
        Box::pin(async { Ok(self.0.clone()) })
    }
}

fn workflow(issuer: &str, identity: &str) -> ProviderPublisher {
    ProviderPublisher::Keyless {
        issuer: issuer.into(),
        identities: vec![identity.into()],
    }
}

fn public_key(signer: &KeyPair) -> ProviderPublisher {
    ProviderPublisher::PublicKey {
        pem: signer.public_key_der().unwrap().to_pem(),
    }
}

fn signed_bundle(signer: &KeyPair, repository: &str, digest: &str) -> Vec<u8> {
    let media = "application/vnd.in-toto+json";
    let payload = serde_json::to_vec(&serde_json::json!({
        "_type": "https://in-toto.io/Statement/v1",
        "predicateType": "https://slsa.dev/provenance/v1",
        "subject": [{"name": repository, "digest": {"sha256": digest.strip_prefix("sha256:").unwrap()}}],
        "predicate": {}
    })).unwrap();
    let signature = signer.sign(&pae(media, &payload)).unwrap();
    serde_json::to_vec(&serde_json::json!({
        "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
        "verificationMaterial": {"publicKey": {"hint": "fixture"}},
        "dsseEnvelope": {
            "payloadType": media,
            "payload": PayloadBytes::from_bytes(&payload),
            "signatures": [{"sig": signature}]
        }
    }))
    .unwrap()
}

#[test]
fn enrollment_requires_exact_issuer_and_identity() {
    validate(&workflow(ISSUER, IDENTITY)).unwrap();
    for invalid in [
        "",
        "http://example.org/workflow",
        "https://example.org/*",
        "https://{version}.example.org/workflow",
        "https://example.org/{repo}",
        "https://user@example.org/workflow",
        "https://example.org/v{version}",
    ] {
        for (publisher, path) in [
            (workflow(ISSUER, invalid), "publisher.identities"),
            (workflow(invalid, IDENTITY), "publisher.issuer"),
        ] {
            let error = validate(&publisher).unwrap_err();
            assert_eq!(error.field_problems[0].path, path, "{invalid}");
        }
    }
}

#[test]
fn rotation_requires_a_bounded_set_of_distinct_exact_identities() {
    let keyless = |identities| ProviderPublisher::Keyless {
        issuer: ISSUER.into(),
        identities,
    };
    let current = official(OFFICIAL_SOURCE).unwrap();
    validate(&current).unwrap();
    assert!(official(Uuid::nil()).is_none());
    validate(&keyless(vec![IDENTITY.into(), format!("{IDENTITY}-next")])).unwrap();
    for invalid in [
        vec![],
        vec![IDENTITY.into(), IDENTITY.into()],
        vec![IDENTITY.into(), "*".into()],
        (0..5).map(|n| format!("{IDENTITY}-{n}")).collect(),
    ] {
        assert!(validate(&keyless(invalid)).is_err());
    }
}

#[test]
fn enrollment_requires_one_supported_public_key() {
    let key = KeyPair::generate_ecdsa_p256().unwrap();
    let pem = key.public_key_der().unwrap().to_pem();
    validate(&public_key(&key)).unwrap();
    for pem in [
        String::new(),
        format!("{pem}unexpected"),
        format!("{pem}{pem}"),
    ] {
        let error = validate(&ProviderPublisher::PublicKey { pem }).unwrap_err();
        assert_eq!(error.field_problems[0].path, "publisher.pem");
    }
}

#[test]
fn signed_index_requires_exact_subject_and_authorized_key() {
    let key = KeyPair::generate_ecdsa_p256().unwrap();
    let digest = format!("sha256:{}", "a".repeat(64));
    let bundle = signed_bundle(&key, REPOSITORY, &digest);
    let signer = Signer::parse(&public_key(&key)).unwrap();
    let proof = signer.verify(REPOSITORY, &digest, &bundle).unwrap();
    assert_eq!(
        proof.bundle_digest,
        format!("sha256:{}", hex::encode(Sha256::digest(&bundle)))
    );
    assert!(
        signer
            .verify("registry.example.org/other", &digest, &bundle)
            .is_none()
    );
    let other_digest = format!("sha256:{}", "b".repeat(64));
    assert!(signer.verify(REPOSITORY, &other_digest, &bundle).is_none());
    let wrong = KeyPair::generate_ecdsa_p256().unwrap();
    for publisher in [public_key(&wrong), workflow(ISSUER, IDENTITY)] {
        let signer = Signer::parse(&publisher).unwrap();
        assert!(signer.verify(REPOSITORY, &digest, &bundle).is_none());
    }
}

#[cfg(feature = "embedded-database")]
#[tokio::test]
async fn one_publisher_covers_every_provider_in_its_source_only() {
    let dir = tempfile::tempdir().unwrap();
    let (db, mut registry) = fixtures::registry(dir.path()).await;
    let key = KeyPair::generate_ecdsa_p256().unwrap();
    let books = format!("sha256:{}", "a".repeat(64));
    let music = format!("sha256:{}", "b".repeat(64));
    registry.artifact_source = Arc::new(AttestedReleases(vec![
        b"not a bundle".to_vec(),
        signed_bundle(&key, REPOSITORY, &books),
        signed_bundle(&key, REPOSITORY, &music),
    ]));
    let default = registry.sources().await.unwrap().pop().unwrap();
    let id = Uuid::new_v4();
    let source = registry
        .trust_source(TrustProviderSource {
            checks: Default::default(),
            trust_execution: true,
            publisher: Some(public_key(&key)),
            source_id: id,
            repository_url: format!("https://{REPOSITORY}"),
            trusted_at: OffsetDateTime::now_utc(),
        })
        .await
        .unwrap();
    assert_eq!(source.publisher, Some(public_key(&key)));
    let expected = format!(
        "Public key SHA-256: {}",
        hex::encode(Sha256::digest(key.public_key_der().unwrap().as_bytes()))
    );
    for (name, digest) in [("org.example.books", &books), ("org.example.music", &music)] {
        let provider = format!("{id}/{name}");
        let proof = registry
            .verify_publisher(&source, &provider, digest)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(proof.publisher, expected);
        let foreign = format!("{}/{name}", default.id);
        assert!(
            registry
                .verify_publisher(&source, &foreign, digest)
                .await
                .is_err()
        );
        assert!(
            registry
                .verify_publisher(&default, &foreign, digest)
                .await
                .is_err()
        );
    }
    let unsigned = format!("sha256:{}", "c".repeat(64));
    let provider = format!("{id}/org.example.new");
    assert!(
        registry
            .verify_publisher(&source, &provider, &unsigned)
            .await
            .is_err()
    );
    let manual = ProviderSourceSnapshot {
        publisher: None,
        ..source.clone()
    };
    assert!(
        registry
            .verify_publisher(&manual, &provider, &unsigned)
            .await
            .unwrap()
            .is_none()
    );
    let foreign = format!("{}/org.example.new", default.id);
    assert!(
        registry
            .verify_publisher(&manual, &foreign, &unsigned)
            .await
            .is_err()
    );

    registry
        .remove_source(RemoveProviderSource {
            source_id: default.id,
        })
        .await
        .unwrap();
    db.shutdown().await.unwrap();
    let (restarted, registry) = fixtures::registry(dir.path()).await;
    assert_eq!(registry.sources().await.unwrap(), vec![source]);
    restarted.shutdown().await.unwrap();
}

#[test]
#[ignore = "requires the public cargo-binstall 1.24.0 Actions provenance bundle"]
fn authenticated_workflow_rejects_another_issuer_or_workflow_identity() {
    let bytes =
        std::fs::read_to_string(std::env::var("TRAKKIN_APP_TEST_ACTIONS_BUNDLE").unwrap()).unwrap();
    let bundle = Bundle::from_json(&bytes).unwrap();
    let digest =
        Sha256Hash::from_hex("ab139b59b86ce14baf9a8da0592dd4c73fdc8b8a7d74a9746881bd68d411f4d8")
            .unwrap();
    let identity = "https://github.com/cargo-bins/cargo-binstall/.github/workflows/release-cli.yml@refs/heads/main";
    let valid = |issuer: &str, identity: &str| {
        let signer = Signer::parse(&workflow(issuer, identity)).unwrap();
        let Signer::Keyless(policies) = signer else {
            panic!()
        };
        verify_keyless(&policies[0].1, digest, &bundle).is_some()
    };
    assert!(valid(ISSUER, identity));
    assert!(!valid("https://example.org", identity));
    assert!(!valid(ISSUER, &identity.replace("main", "other")));
    assert!(!valid(
        ISSUER,
        &identity.replace("refs/heads/main", "refs/tags/v1.24.0")
    ));
}
