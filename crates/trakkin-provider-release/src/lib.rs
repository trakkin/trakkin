use semver::Version;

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

pub fn release_tag(id: &str, version: &Version) -> Option<String> {
    if !valid_provider_key(id) || !version.build.is_empty() {
        return None;
    }
    let tag = format!("{id}_v{version}");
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
    use super::*;

    #[test]
    fn a_release_tag_names_its_provider_and_version() {
        let version = Version::new(1, 0, 0);
        let tag = release_tag("books.example", &version).unwrap();
        assert_eq!(tag, "books.example_v1.0.0");
        assert_eq!(
            parse_release_tag(&tag),
            Some(("books.example".into(), version.clone()))
        );
        assert!(release_tag("Books..example", &version).is_none());
        assert!(release_tag(&"a".repeat(128), &version).is_none());
        for tag in ["latest", "books_example_v1.0.0", "books.example_v1.0"] {
            assert!(parse_release_tag(tag).is_none(), "{tag}");
        }
    }

    #[test]
    fn prerelease_and_version_like_id_are_distinct() {
        let left = release_tag("books.example", &"1.0.0-v2.0.0".parse().unwrap()).unwrap();
        let right = release_tag("books.example-v1.0.0", &Version::new(2, 0, 0)).unwrap();
        assert_ne!(left, right);
        assert_eq!(parse_release_tag(&left).unwrap().0, "books.example");
        assert_eq!(parse_release_tag(&right).unwrap().0, "books.example-v1.0.0");
        assert!(parse_release_tag("books.example-v1.0.0-v2.0.0").is_none());
    }
}
