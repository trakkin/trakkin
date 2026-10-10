use std::collections::BTreeMap;

use semver::{Version, VersionReq};
use serde::{Deserialize, Deserializer};
use url::Url;

pub const PROVIDER_ARTIFACT_TYPE: &str = "application/vnd.trakkin.provider.v1";
pub const PROVIDER_BINARY_MEDIA_TYPE: &str = "application/vnd.trakkin.provider.binary.v1";
pub const PROVIDER_METADATA_MEDIA_TYPE: &str = "application/vnd.trakkin.provider.metadata.v1+json";
pub const PROVIDER_SCHEMA: &str = "trakkin.provider/v1";
pub const SCHEMA: &str = include_str!("../schemas/provider-v1.schema.json");
pub const PARITY: &str = include_str!("../metadata-parity.json");

#[derive(Clone, Debug, Deserialize)]
pub struct ProviderMetadata {
    pub schema: String,
    pub id: String,
    pub version: Version,
    pub platforms: Vec<String>,
    pub protocol: VersionReq,
    #[serde(default, deserialize_with = "present")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub repo: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub homepage: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub documentation: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub release_notes: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub license: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub maintainer: Option<ProviderMaintainer>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ProviderMaintainer {
    pub name: String,
    #[serde(default, deserialize_with = "present")]
    pub email: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub url: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("invalid provider metadata: {0}")]
pub struct MetadataError(&'static str);

impl ProviderMetadata {
    pub fn validate_document(&self) -> Result<(), MetadataError> {
        if self.schema != PROVIDER_SCHEMA {
            return Err(MetadataError("unsupported schema"));
        }
        if release_tag(&self.id, &self.version).is_none() {
            return Err(MetadataError("invalid or oversized release tag"));
        }
        if self.platforms.is_empty() {
            return Err(MetadataError("missing platforms"));
        }
        for (i, platform) in self.platforms.iter().enumerate() {
            if self.platforms[..i].contains(platform)
                || platform_tag(&self.id, &self.version, platform).is_none()
            {
                return Err(MetadataError(
                    "duplicate, invalid or oversized platform tag",
                ));
            }
        }
        let maintainer = self.maintainer.as_ref();
        for value in [
            self.name.as_ref(),
            self.description.as_ref(),
            self.license.as_ref(),
            maintainer.map(|m| &m.name),
        ]
        .into_iter()
        .flatten()
        {
            if value.is_empty() || value.contains(['\r', '\n']) {
                return Err(MetadataError("invalid display text"));
            }
        }
        for value in [
            self.repo.as_ref(),
            self.homepage.as_ref(),
            self.documentation.as_ref(),
            self.release_notes.as_ref(),
            maintainer.and_then(|m| m.url.as_ref()),
        ]
        .into_iter()
        .flatten()
        {
            if !value.starts_with("https://")
                || value.chars().any(char::is_whitespace)
                || Url::parse(value).is_err()
            {
                return Err(MetadataError("invalid public HTTPS URL"));
            }
        }
        if let Some(email) = maintainer.and_then(|m| m.email.as_deref())
            && (!email.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty() && !domain.is_empty() && !domain.contains('@')
            }) || email.chars().any(|c| c.is_whitespace() || c.is_control()))
        {
            return Err(MetadataError("invalid maintainer email"));
        }
        Ok(())
    }

    pub fn tags(&self) -> Result<BTreeMap<String, String>, MetadataError> {
        self.validate_document()?;
        let mut tags = BTreeMap::from([
            (
                "release".into(),
                release_tag(&self.id, &self.version).expect("validated release"),
            ),
            ("artifact".into(), PROVIDER_ARTIFACT_TYPE.into()),
            ("metadata".into(), PROVIDER_METADATA_MEDIA_TYPE.into()),
            ("binary".into(), PROVIDER_BINARY_MEDIA_TYPE.into()),
        ]);
        for platform in &self.platforms {
            let tag = platform_tag(&self.id, &self.version, platform).expect("validated platform");
            tags.insert(platform.clone(), tag);
        }
        Ok(tags)
    }
}

fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

pub fn valid_provider_key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-')
        })
        && value
            .split(['.', '-'])
            .all(|component| !component.is_empty())
}

fn valid_platform(value: &str) -> bool {
    value.contains('/')
        && value.split('/').all(|component| {
            !component.is_empty()
                && component
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

pub fn release_tag(id: &str, version: &Version) -> Option<String> {
    if !valid_provider_key(id) || !version.build.is_empty() {
        return None;
    }
    let tag = format!("{id}_v{version}");
    (tag.len() <= 128).then_some(tag)
}

pub fn platform_tag(id: &str, version: &Version, platform: &str) -> Option<String> {
    if !valid_platform(platform) {
        return None;
    }
    release_tag(id, version)?;
    let platform = platform.replace('/', "-");
    let tag = format!("{id}_platform_{platform}_v{version}");
    (tag.len() <= 128).then_some(tag)
}

pub fn parse_release_tag(tag: &str) -> Option<(String, Version)> {
    if tag.len() > 128 {
        return None;
    }
    let (id, version) = tag.split_once("_v")?;
    let version = Version::parse(version).ok()?;
    (tag == release_tag(id, &version)?).then(|| (id.to_owned(), version))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn documents_stay_readable_when_only_their_publisher_would_reject_them() {
        let suite: Value = serde_json::from_str(PARITY).unwrap();
        for case in suite["cases"].as_array().unwrap() {
            let mut doc = suite["base"].clone();
            doc.as_object_mut()
                .unwrap()
                .extend(case["patch"].as_object().unwrap().clone());
            let valid =
                serde_json::from_value::<ProviderMetadata>(doc).is_ok_and(|m| m.tags().is_ok());
            let readable = case.get("readable").unwrap_or(&case["valid"]);
            assert_eq!(Some(valid), readable.as_bool(), "{}", case["name"]);
        }
    }

    #[test]
    fn document_fields_reject_explicit_nulls() {
        let suite: Value = serde_json::from_str(PARITY).unwrap();
        for key in ["protocol", "maintainer", "name", "homepage"] {
            let mut doc = suite["base"].clone();
            doc[key] = Value::Null;
            assert!(
                serde_json::from_value::<ProviderMetadata>(doc).is_err(),
                "{key}"
            );
        }
    }
}
