use std::{sync::LazyLock, time::Duration};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use sigstore_verify::{
    IdentityMatcher, VerificationPolicy, Verifier,
    crypto::VerificationKey,
    trust_root::{SIGSTORE_PRODUCTION_TRUSTED_ROOT, TrustedRoot},
    types::{Bundle, DerPublicKey, Sha256Hash, SignatureContent},
};
use uuid::Uuid;

use super::{PostgresProviderRegistry, support::internal_error};
use crate::{
    adapters::oci::parse_repository_url,
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{ProviderIdentity, ProviderPublisher, ProviderSourceSnapshot},
};

const OFFICIAL_SOURCE: Uuid = uuid::uuid!("714f3570-8870-4c39-a621-27fb1307b610");
const OFFICIAL_IDENTITY: &str =
    "https://github.com/trakkin/trakkin-providers/.github/workflows/publish.yaml@refs/heads/main";

enum Signer {
    Keyless(Vec<(String, VerificationPolicy)>),
    PublicKey { label: String, key: VerificationKey },
}

#[derive(Deserialize)]
struct Statement {
    #[serde(rename = "_type")]
    kind: String,
    #[serde(rename = "predicateType")]
    predicate_type: String,
    subject: [Subject; 1],
}

#[derive(Deserialize)]
struct Subject {
    name: String,
    digest: SubjectDigest,
}

#[derive(Deserialize)]
struct SubjectDigest {
    sha256: String,
}

pub(super) fn official(id: Uuid) -> Option<ProviderPublisher> {
    (id == OFFICIAL_SOURCE).then(|| ProviderPublisher::Keyless {
        issuer: "https://token.actions.githubusercontent.com".into(),
        identities: vec![OFFICIAL_IDENTITY.into()],
    })
}

fn invalid_publisher(path: &str, message: &str) -> ApplicationError {
    ApplicationError::field(
        ApplicationErrorCode::InvalidField,
        "Invalid source publisher",
        path,
        "invalid_publisher",
        message,
    )
}

fn exact_https_uri(value: &str) -> bool {
    value.len() <= 2048
        && value.starts_with("https://")
        && !value.contains(['*', '?', '#', '{', '}', '\\'])
        && !value.contains(|c: char| c.is_whitespace() || c.is_control())
        && url::Url::parse(value).is_ok_and(|url| {
            url.host_str().is_some() && url.username().is_empty() && url.password().is_none()
        })
}

pub(super) fn validate(publisher: &ProviderPublisher) -> Result<(), ApplicationError> {
    Signer::parse(publisher).map(drop)
}

impl Signer {
    fn parse(publisher: &ProviderPublisher) -> Result<Self, ApplicationError> {
        match publisher {
            ProviderPublisher::Keyless { issuer, identities } => {
                if !exact_https_uri(issuer) {
                    return Err(invalid_publisher(
                        "publisher.issuer",
                        "Enter the exact HTTPS URL of the OIDC issuer.",
                    ));
                }
                if !(1..=4).contains(&identities.len())
                    || identities.iter().enumerate().any(|(i, identity)| {
                        !exact_https_uri(identity) || identities[..i].contains(identity)
                    })
                {
                    return Err(invalid_publisher(
                        "publisher.identities",
                        "Enter one to four distinct, exact HTTPS certificate identities without placeholders or wildcards.",
                    ));
                }
                Ok(Self::Keyless(
                    identities
                        .iter()
                        .map(|identity| {
                            (
                                format!("{identity} (issuer: {issuer})"),
                                VerificationPolicy::new(
                                    IdentityMatcher::Uri(identity.clone()),
                                    issuer,
                                ),
                            )
                        })
                        .collect(),
                ))
            }
            ProviderPublisher::PublicKey { pem } => {
                let invalid =
                    || invalid_publisher("publisher.pem", "Enter one supported PEM public key.");
                if pem.len() > 8192 {
                    return Err(invalid());
                }
                let der = DerPublicKey::from_pem(pem).map_err(|_| invalid())?;
                if !pem.split_whitespace().eq(der.to_pem().split_whitespace()) {
                    return Err(invalid());
                }
                let key = VerificationKey::from_spki(&der).map_err(|_| invalid())?;
                Ok(Self::PublicKey {
                    label: format!(
                        "Public key SHA-256: {}",
                        hex::encode(Sha256::digest(der.as_bytes()))
                    ),
                    key,
                })
            }
        }
    }

    fn verify(&self, repository: &str, digest: &str, bytes: &[u8]) -> Option<String> {
        let hex_digest = digest.strip_prefix("sha256:")?;
        let artifact = Sha256Hash::from_hex(hex_digest).ok()?;
        let bundle = Bundle::from_json(std::str::from_utf8(bytes).ok()?).ok()?;
        let SignatureContent::DsseEnvelope(envelope) = &bundle.content else {
            return None;
        };
        if envelope.payload_type != "application/vnd.in-toto+json" {
            return None;
        }
        let statement: Statement = serde_json::from_slice(envelope.payload.as_bytes()).ok()?;
        let [subject] = statement.subject;
        if statement.kind != "https://in-toto.io/Statement/v1"
            || statement.predicate_type != "https://slsa.dev/provenance/v1"
            || subject.name != repository
            || subject.digest.sha256 != hex_digest
        {
            return None;
        }
        let publisher = match self {
            Self::Keyless(policies) => policies.iter().find_map(|(label, policy)| {
                verify_keyless(policy, artifact, &bundle).map(|()| label)
            })?,
            Self::PublicKey { label, key } => {
                key.verify(envelope.pae(), &envelope.signature.sig).ok()?;
                label
            }
        };
        Some(publisher.clone())
    }
}

fn verify_keyless(
    policy: &VerificationPolicy,
    artifact: Sha256Hash,
    bundle: &Bundle,
) -> Option<()> {
    static VERIFIER: LazyLock<Option<Verifier>> = LazyLock::new(|| {
        let root = TrustedRoot::from_json(SIGSTORE_PRODUCTION_TRUSTED_ROOT).ok()?;
        Verifier::new(&root).ok()
    });
    let proof = VERIFIER.as_ref()?.verify(artifact, bundle, policy).ok()?;
    (proof.tlog_verified() && proof.certificate_verified() && proof.identity_policy_checked())
        .then_some(())
}

fn unverified() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderConflict,
        "No valid release attestation from the expected publisher. This release cannot run.",
    )
}

fn attestations_unavailable() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderUnavailable,
        "Could not retrieve release attestations. Retry verification before installing this release.",
    )
}

impl PostgresProviderRegistry {
    pub(super) async fn verify_publisher(
        &self,
        source: &ProviderSourceSnapshot,
        provider_id: &str,
        digest: &str,
    ) -> Result<Option<String>, ApplicationError> {
        ProviderIdentity::parse_for_source(provider_id, source.id).map_err(|_| unverified())?;
        let Some(publisher) = &source.publisher else {
            return Ok(None);
        };
        let signer = Signer::parse(publisher)?;
        let repository = parse_repository_url(&source.repository_url).map_err(internal_error)?;
        let bundles = tokio::time::timeout(
            Duration::from_secs(15),
            self.artifact_source
                .attestations(&source.repository_url, digest),
        )
        .await
        .map_err(|_| attestations_unavailable())?
        .map_err(|_| attestations_unavailable())?;
        let digest = digest.to_owned();
        tokio::task::spawn_blocking(move || {
            bundles
                .iter()
                .find_map(|bytes| signer.verify(&repository.reference, &digest, bytes))
        })
        .await
        .map_err(internal_error)?
        .ok_or_else(unverified)
        .map(Some)
    }
}

#[cfg(all(test, unix, feature = "embedded-database"))]
pub(super) mod tests;
