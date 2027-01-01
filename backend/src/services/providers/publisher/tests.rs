use std::sync::Arc;

use serde_json::json;
use sigstore_verify::{
    crypto::KeyPair,
    types::{PayloadBytes, pae},
};
use time::OffsetDateTime;
use uuid::Uuid;

use super::*;
use crate::{
    adapters::provider_oci::{Attestations, ProviderArtifactSource, ProviderReleasesFuture},
    models::providers::{RemoveProviderSource, TrustProviderSource},
    services::providers::tests::fixtures,
    testing::TestDatabase,
};

const ISSUER: &str = "https://token.actions.githubusercontent.com";
const IDENTITY: &str =
    "https://github.com/example/books/.github/workflows/release.yaml@refs/heads/main";
const REPOSITORY: &str = "registry.example.org/books";

struct AttestedReleases(Vec<Vec<u8>>);

impl ProviderArtifactSource for AttestedReleases {
    fn list_releases<'a>(&'a self, _: &'a ProviderSource) -> ProviderReleasesFuture<'a> {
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

pub(in crate::services::providers) fn public_key(signer: &KeyPair) -> ProviderPublisher {
    ProviderPublisher::PublicKey {
        pem: signer.public_key_der().unwrap().to_pem(),
    }
}

pub(in crate::services::providers) fn signed_bundle(
    signer: &KeyPair,
    repository: &str,
    digest: &str,
) -> Vec<u8> {
    let media = "application/vnd.in-toto+json";
    let digest = digest.strip_prefix("sha256:").unwrap();
    let payload = json!({
        "_type": "https://in-toto.io/Statement/v1",
        "predicateType": "https://slsa.dev/provenance/v1",
        "subject": [{ "name": repository, "digest": { "sha256": digest } }],
        "predicate": {}
    });
    let payload = serde_json::to_vec(&payload).unwrap();
    let signature = signer.sign(&pae(media, &payload)).unwrap();
    let bundle = json!({
        "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
        "verificationMaterial": { "publicKey": { "hint": "fixture" } },
        "dsseEnvelope": {
            "payloadType": media,
            "payload": PayloadBytes::from_bytes(&payload),
            "signatures": [{ "sig": signature }]
        }
    });
    serde_json::to_vec(&bundle).unwrap()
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
    let current = ProviderPublisher::official(ProviderPublisher::OFFICIAL_SOURCE).unwrap();
    validate(&current).unwrap();
    assert!(ProviderPublisher::official(Uuid::nil()).is_none());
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
    assert!(signer.verify(REPOSITORY, &digest, &bundle).is_some());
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

#[tokio::test]
async fn one_publisher_covers_every_provider_in_its_source_only() {
    let database = TestDatabase::create().await;
    let mut registry = fixtures::registry(&database);
    let key = KeyPair::generate_ecdsa_p256().unwrap();
    let [books, music, unsigned] =
        ["a", "b", "c"].map(|digit| format!("sha256:{}", digit.repeat(64)));
    registry.artifact_source = Arc::new(AttestedReleases(vec![
        b"not a bundle".to_vec(),
        signed_bundle(&key, REPOSITORY, &books),
        signed_bundle(&key, REPOSITORY, &music),
    ]));
    let service = ProviderService::new(registry.clone());
    let add = async |repository: &str, publisher: ProviderPublisher| {
        let command = TrustProviderSource {
            source_id: Uuid::new_v4(),
            repository_url: format!("https://{repository}"),
            publisher: Some(publisher),
            interval_minutes: None,
            trust_execution: true,
            trusted_at: OffsetDateTime::now_utc(),
        };
        service.trust_source(command).await.unwrap()
    };
    let other = add("registry.example.org/other", workflow(ISSUER, IDENTITY)).await;
    let source = add(REPOSITORY, public_key(&key)).await;
    assert_eq!(source.publisher, Some(public_key(&key)));
    let verify = async |source: &ProviderSource, owner: Uuid, name: &str, digest: &str| {
        let provider = format!("{owner}/{name}");
        service.verify_publisher(source, &provider, digest).await
    };
    let fingerprint = Sha256::digest(key.public_key_der().unwrap().as_bytes());
    let expected = format!("Public key SHA-256: {}", hex::encode(fingerprint));
    for (name, digest) in [("books", &books), ("music", &music)] {
        let publisher = verify(&source, source.id, name, digest).await.unwrap();
        assert_eq!(publisher.as_ref(), Some(&expected));
        for source in [&source, &other] {
            assert!(verify(source, other.id, name, digest).await.is_err());
        }
    }
    assert!(verify(&source, source.id, "new", &unsigned).await.is_err());
    let manual = ProviderSource {
        publisher: None,
        ..source.clone()
    };
    let unverified = verify(&manual, source.id, "new", &unsigned).await;
    assert_eq!(unverified.unwrap(), None);
    assert!(verify(&manual, other.id, "new", &unsigned).await.is_err());
    let command = RemoveProviderSource {
        source_id: other.id,
    };
    registry.delete_source(command).await.unwrap();
    assert_eq!(registry.sources().await.unwrap(), [source]);
}

#[test]
fn a_workflow_signature_does_not_cover_another_issuer_or_workflow() {
    const WORKFLOW: &str =
        "https://github.com/cargo-bins/cargo-binstall/.github/workflows/release-cli.yml";

    // The public attestation of a cargo-binstall 1.24.0 download.
    let bundle = include_str!("../../../../tests/fixtures/cargo-binstall-provenance.json");
    let bundle = Bundle::from_json(bundle).unwrap();
    let digest = "ab139b59b86ce14baf9a8da0592dd4c73fdc8b8a7d74a9746881bd68d411f4d8";
    let digest = Sha256Hash::from_hex(digest).unwrap();
    let identity = format!("{WORKFLOW}@refs/heads/main");
    for (issuer, identity, covered) in [
        (ISSUER, &identity, true),
        ("https://example.org", &identity, false),
        (ISSUER, &identity.replace("main", "other"), false),
        (ISSUER, &format!("{WORKFLOW}@refs/tags/v1.24.0"), false),
    ] {
        let signer = Signer::parse(&workflow(issuer, identity)).unwrap();
        let Signer::Keyless(policies) = signer else {
            unreachable!()
        };
        let verified = verify_keyless(&policies[0].1, digest, &bundle);
        assert_eq!(verified.is_some(), covered, "{issuer} {identity}");
    }
}
