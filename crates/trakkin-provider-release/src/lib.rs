use std::collections::BTreeMap;

use base64::{Engine, prelude::BASE64_STANDARD};
use semver::{Version, VersionReq};
use serde::{Deserialize, Deserializer, de::IgnoredAny};
use url::Url;

pub const PROVIDER_ARTIFACT_TYPE: &str = "application/vnd.trakkin.provider.v1";
pub const PROVIDER_BINARY_MEDIA_TYPE: &str = "application/vnd.trakkin.provider.binary.v1";
pub const PROVIDER_METADATA_MEDIA_TYPE: &str = "application/vnd.trakkin.provider.metadata.v1+json";
pub const PROVIDER_SCHEMA: &str = "trakkin.provider/v1";
pub const SCHEMA: &str = include_str!("../schemas/provider-v1.schema.json");
pub const PARITY: &str = include_str!("../metadata-parity.json");

/// 128 KiB as a data URL.
const MAXIMUM_ICON_LENGTH: usize = 174_787;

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
    #[serde(default, deserialize_with = "usable_icon")]
    pub icon: Option<String>,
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

/// Skips icons that this version can't show, so that their release stays installable.
fn usable_icon<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Icon {
        Text(String),
        Other(IgnoredAny),
    }

    Ok(match Icon::deserialize(deserializer)? {
        Icon::Text(icon) => decode_icon(&icon).is_some().then_some(icon),
        Icon::Other(_) => None,
    })
}

/// Returns the content type and the content of an embedded icon.
pub fn decode_icon(icon: &str) -> Option<(&'static str, Vec<u8>)> {
    if icon.len() > MAXIMUM_ICON_LENGTH {
        return None;
    }
    let (content_type, content) = icon.strip_prefix("data:")?.split_once(";base64,")?;
    let content_type = match content_type {
        "image/png" => "image/png",
        "image/webp" => "image/webp",
        _ => return None,
    };
    let content = BASE64_STANDARD.decode(content).ok()?;
    (!content.is_empty()).then_some((content_type, content))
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
    fn provider_ids_reject_empty_components() {
        assert!(valid_provider_key("dev.trakkin.fixture"));
        assert!(!valid_provider_key("dev..fixture"));
        assert!(!valid_provider_key("Dev.trakkin.fixture"));
    }

    #[test]
    fn release_tags_fit_the_registry_limit_and_exclude_platform_tags() {
        let version = Version::new(1, 0, 0);
        let longest = "a".repeat(121);
        let tag = release_tag(&longest, &version).unwrap();
        assert_eq!(tag.len(), 128);
        assert_eq!(
            parse_release_tag(&tag),
            Some((longest.clone(), version.clone()))
        );
        assert!(release_tag(&format!("{longest}a"), &version).is_none());
        let platform = platform_tag("books.example", &version, "linux/amd64").unwrap();
        assert!(parse_release_tag(&platform).is_none());
    }

    #[test]
    fn prerelease_and_version_like_id_are_distinct() {
        let left = release_tag("books.example", &Version::parse("1.0.0-v2.0.0").unwrap()).unwrap();
        let right = release_tag("books.example-v1.0.0", &Version::new(2, 0, 0)).unwrap();
        assert_ne!(left, right);
        assert_eq!(parse_release_tag(&left).unwrap().0, "books.example");
        assert_eq!(parse_release_tag(&right).unwrap().0, "books.example-v1.0.0");
        assert!(parse_release_tag("books.example-v1.0.0-v2.0.0").is_none());
    }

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
    fn unusable_icons_are_skipped() {
        let suite: Value = serde_json::from_str(PARITY).unwrap();
        let icon = |icon: Value| {
            let mut doc = suite["base"].clone();
            doc["icon"] = icon;
            serde_json::from_value::<ProviderMetadata>(doc)
                .unwrap()
                .icon
        };
        let largest = |bytes| {
            format!(
                "data:image/webp;base64,{}",
                BASE64_STANDARD.encode(vec![0; bytes])
            )
        };
        for usable in ["data:image/png;base64,iVBORw0KGgo=", &largest(128 * 1024)] {
            assert_eq!(icon(usable.into()).as_deref(), Some(usable));
        }
        for unusable in [
            Value::Null,
            serde_json::json!({ "light": "data:image/png;base64,iVBORw0KGgo=" }),
            "https://example.invalid/icon.png".into(),
            "data:image/svg+xml;base64,iVBORw0KGgo=".into(),
            "data:image/png;base64,".into(),
            "data:image/png;base64,iVBORw0KGgo".into(),
            largest(128 * 1024 + 2).into(),
        ] {
            assert_eq!(icon(unusable), None);
        }
        assert_eq!(
            decode_icon("data:image/png;base64,iVBORw0KGgo="),
            Some(("image/png", b"\x89PNG\r\n\x1a\n".to_vec()))
        );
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
