use std::collections::{BTreeMap, BTreeSet};

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Deserializer, de};
use trakkin_mappings_language::{Identifier, Namespace, Selection, Selector, Value};
use url::Url;

use crate::{
    Error, Result,
    layout::{MANIFEST_PATH, safe_component},
};

const MAX_SHARDS_PATH_BYTES: usize = 256;
const MAX_PATTERN_BYTES: usize = 1024;
const MAX_COMPILED_PATTERN_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub instance: String,
    pub description: Option<String>,
    pub licenses: Vec<String>,
    pub agreement: Option<Agreement>,
    #[serde(default = "default_shards")]
    pub shards: String,
    #[serde(default)]
    pub classes: BTreeSet<Identifier>,
    pub namespaces: BTreeMap<Namespace, NamespaceDefinition>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
pub struct Agreement {
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize)]
pub struct NamespaceDefinition {
    pub description: Option<String>,
    #[serde(default, deserialize_with = "references")]
    pub references: Vec<ReferenceRule>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReferenceRule {
    pub pattern: Pattern,
    pub selectors: Selectors,
}

pub type Selectors = BTreeMap<Identifier, BTreeSet<Identifier>>;

#[derive(Clone, Debug)]
pub struct Pattern {
    source: String,
    regex: Regex,
}

impl Manifest {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self> {
        let mut unknown = Vec::new();
        let manifest = Self::read(bytes, |key| unknown.push(key))?;
        if !unknown.is_empty() {
            return Err(Error::Invalid(format!(
                "manifest: unknown keys: {}",
                unknown.join(", ")
            )));
        }
        Ok(manifest)
    }

    pub(crate) fn parse_lenient(bytes: &[u8]) -> Result<Self> {
        Self::read(bytes, |_| {})
    }

    fn read(bytes: &[u8], mut unknown: impl FnMut(String)) -> Result<Self> {
        let invalid = |problem: String| Error::Invalid(format!("manifest: {problem}"));
        let text = std::str::from_utf8(bytes)
            .map_err(|_| Error::Invalid("manifest is not UTF-8".into()))?;
        let document =
            toml::Deserializer::parse(text).map_err(|error| invalid(error.to_string()))?;
        let manifest: Self = serde_ignored::deserialize(document, |path| unknown(path.to_string()))
            .map_err(|error| invalid(error.to_string()))?;
        manifest.validate().map_err(invalid)?;
        Ok(manifest)
    }

    fn validate(&self) -> std::result::Result<(), String> {
        if self.version != 1 {
            return Err(format!("unsupported version {}", self.version));
        }
        if self.instance.is_empty()
            || !self
                .instance
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err("instance must be ASCII letters, digits, '.', '_' or '-'".into());
        }
        nonblank("description", &self.description)?;
        if self.licenses.is_empty()
            || self
                .licenses
                .iter()
                .any(|license| license.trim().is_empty())
        {
            return Err("licenses must name at least one license".into());
        }
        if self.shards != "."
            && (self.shards.len() > MAX_SHARDS_PATH_BYTES
                || self.shards.split('/').next() == Some(MANIFEST_PATH)
                || !self.shards.split('/').all(safe_component))
        {
            return Err(format!(
                "shards must be \".\" or a relative folder, not {:?}",
                self.shards
            ));
        }
        if self.namespaces.is_empty() {
            return Err("namespaces must register at least one namespace".into());
        }
        for (namespace, definition) in &self.namespaces {
            nonblank(&format!("{namespace} description"), &definition.description)?;
            for rule in &definition.references {
                if let Some((target, _)) =
                    rule.selectors.iter().find(|(_, fields)| fields.is_empty())
                {
                    return Err(format!(
                        "{namespace} reference {:?} lists no fields for {target}",
                        rule.pattern.as_str()
                    ));
                }
            }
        }
        if let Some(agreement) = &self.agreement {
            if agreement.title.trim().is_empty() {
                return Err("agreement title must not be blank".into());
            }
            if agreement.title.chars().any(char::is_control) {
                return Err("agreement title must be a single line of text".into());
            }
            if !valid_agreement_url(&agreement.url) {
                return Err(
                    "agreement url must be an absolute HTTPS URL without credentials".into(),
                );
            }
        }
        Ok(())
    }

    pub(crate) fn shards_root(&self) -> &str {
        if self.shards == "." { "" } else { &self.shards }
    }

    pub(crate) fn check_selection(&self, selection: &Selection) -> std::result::Result<(), String> {
        let namespace = selection.root.namespace();
        self.namespaces
            .get(namespace)
            .ok_or_else(|| format!("unregistered namespace {namespace}"))?
            .check_selection(selection)
    }
}

impl NamespaceDefinition {
    fn check_selection(&self, selection: &Selection) -> std::result::Result<(), String> {
        if self.references.is_empty() {
            return Ok(());
        }
        let root = &selection.root;
        let mut matching = self
            .references
            .iter()
            .filter(|rule| rule.pattern.matches(root.opaque()))
            .peekable();
        if matching.peek().is_none() {
            return Err(format!(
                "{} does not match any {} reference pattern",
                root.as_str(),
                root.namespace()
            ));
        }
        match &selection.selector {
            Some(selector) if !matching.any(|rule| rule.allows(selector)) => Err(format!(
                "{} does not allow the selector {}",
                root.as_str(),
                signature(selector)
            )),
            _ => Ok(()),
        }
    }
}

impl ReferenceRule {
    pub fn allows(&self, selector: &Selector) -> bool {
        self.selectors.get(&selector.target).is_some_and(|fields| {
            let concrete = selector
                .predicates
                .values()
                .all(|p| matches!(p.value, Value::Scalar(_)));
            (!concrete || fields.len() == selector.predicates.len())
                && selector
                    .predicates
                    .keys()
                    .all(|field| fields.contains(field))
        })
    }
}

impl Pattern {
    pub fn new(source: &str) -> Result<Self> {
        if source.is_empty() || source.len() > MAX_PATTERN_BYTES {
            return Err(Error::Invalid(format!(
                "reference patterns must be 1 to {MAX_PATTERN_BYTES} bytes"
            )));
        }
        let compile = |pattern: &str| {
            RegexBuilder::new(pattern)
                .size_limit(MAX_COMPILED_PATTERN_BYTES)
                .dfa_size_limit(MAX_COMPILED_PATTERN_BYTES)
                .build()
                .map_err(|error| Error::Invalid(format!("reference pattern {source:?}: {error}")))
        };
        compile(source)?;
        Ok(Self {
            source: source.into(),
            regex: compile(&format!("^(?:{source})$"))?,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.source
    }

    pub fn matches(&self, value: &str) -> bool {
        self.regex.is_match(value)
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl Eq for Pattern {}

fn default_shards() -> String {
    "mappings".into()
}

fn references<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<ReferenceRule>, D::Error> {
    BTreeMap::<String, Selectors>::deserialize(deserializer)?
        .into_iter()
        .map(|(source, selectors)| {
            Ok(ReferenceRule {
                pattern: Pattern::new(&source).map_err(de::Error::custom)?,
                selectors,
            })
        })
        .collect()
}

fn valid_agreement_url(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    scheme.eq_ignore_ascii_case("https")
        && !rest.starts_with('/')
        && !rest.contains(['\\', '<', '>'])
        && !rest.chars().any(|c| c.is_whitespace() || c.is_control())
        && Url::parse(value).is_ok_and(|url| {
            url.has_host() && url.username().is_empty() && url.password().is_none()
        })
}

fn nonblank(field: &str, value: &Option<String>) -> std::result::Result<(), String> {
    match value {
        Some(value) if value.trim().is_empty() => Err(format!("{field} must not be blank")),
        _ => Ok(()),
    }
}

fn signature(selector: &Selector) -> String {
    let fields = selector
        .predicates
        .keys()
        .map(Identifier::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    format!("{}({fields})", selector.target)
}

#[cfg(test)]
mod tests {
    use trakkin_mappings_language::parse_selection;

    use super::*;

    fn manifest(namespaces: &str) -> Result<Manifest> {
        Manifest::parse(
            format!(
                "version = 1\ninstance = 'test'\nlicenses = ['CC0-1.0']\n[namespaces]\n{namespaces}"
            )
            .as_bytes(),
        )
    }

    fn check(manifest: &Manifest, selection: &str) -> std::result::Result<(), String> {
        manifest.check_selection(&parse_selection(selection).unwrap())
    }

    #[test]
    fn references_constrain_identifiers_and_selectors() {
        let manifest = manifest(concat!(
            "opaque = {}\n",
            "[namespaces.tv]\n",
            "description = 'Television'\n",
            "[namespaces.tv.references]\n",
            "'movie/[0-9]+|a|ab' = {}\n",
            "'show/[0-9]+' = { season = ['season'], episode = ['season', 'episode'] }\n",
            "'show/1' = { episode = ['group', 'episode'] }\n",
        ))
        .unwrap();
        for accepted in [
            "tv://movie/12",
            "tv://ab",
            "tv://show/2",
            "tv://show/2 :: season(season=1..3)",
            "tv://show/2 :: episode(season=\"1\", episode=1..12)",
            "tv://show/2 :: episode(episode=1..)",
            "tv://show/1 :: episode(group=\"a\", episode=1)",
            "opaque://any/shape/at-all :: whatever(field=1)",
        ] {
            assert_eq!(check(&manifest, accepted), Ok(()), "{accepted}");
        }
        for rejected in [
            "tv://movie/12x",
            "tv://xmovie/1",
            "tv://movie/1/2",
            "tv://movie/1 :: episode(episode=1)",
            "tv://show/2 :: chapter(chapter=1)",
            "tv://show/2 :: episode(seasn=1)",
            "tv://show/2 :: season(episode=1)",
            "tv://show/2 :: episode(group=\"a\")",
            "tv://show/2 :: episode(episode=1)",
            "other://1",
        ] {
            assert!(check(&manifest, rejected).is_err(), "{rejected}");
        }
    }

    #[test]
    fn misspelled_reference_rules_cannot_leave_a_namespace_unrestricted() {
        let error = manifest("tv = { reference = { 'show/[0-9]+' = {} } }").unwrap_err();
        assert!(error.to_string().contains("reference"));
    }

    #[test]
    fn rejects_invalid_namespace_rules() {
        for definition in [
            "a = { references = { 'a)|(b' = {} } }",
            "a = { references = { '(' = {} } }",
            "a = { references = { '' = {} } }",
            "a = { references = { '(?:[0-9]{1000}){1000}' = {} } }",
            "a = { references = { 'x' = { episode = [] } } }",
            "a = { references = { 'x' = { '1episode' = ['episode'] } } }",
            "a = { references = { 'x' = { episode = ['epi sode'] } } }",
            "a = { description = ' ' }",
        ] {
            assert!(manifest(definition).is_err(), "{definition}");
        }
        let pattern = "a".repeat(MAX_PATTERN_BYTES + 1);
        let definition = format!("a = {{ references = {{ '{pattern}' = {{}} }} }}");
        assert!(manifest(&definition).is_err());
    }

    #[test]
    fn rejects_unusable_folders_descriptions_and_agreements() {
        for header in [
            "shards = ''",
            "shards = '/data'",
            "shards = '../data'",
            "shards = 'data/../x'",
            "shards = '.git'",
            "shards = 'manifest.toml/x'",
            "description = ''",
            "agreement = { title = ' ', url = 'https://example.invalid/CLA.md' }",
            "agreement = { title = 'Terms' }",
            "agreement = { title = 'Terms', url = 'CLA.md' }",
            "agreement = { title = 'Terms', url = 'http://example.invalid/CLA.md' }",
            "agreement = { title = 'Terms', url = 'https://author@example.invalid/CLA.md' }",
            "agreement = { title = 'Terms', url = 'https://example.invalid/CLA.md ' }",
            "agreement = { title = \"First\\nSecond\", url = 'https://example.invalid/CLA.md' }",
        ] {
            let text = format!(
                "version = 1\ninstance = 'test'\nlicenses = ['CC0-1.0']\n{header}\n[namespaces]\na = {{}}\n"
            );
            assert!(Manifest::parse(text.as_bytes()).is_err(), "{header}");
        }
    }

    #[test]
    fn reads_the_agreement() {
        let manifest = Manifest::parse(
            concat!(
                "version = 1\ninstance = 'test'\nlicenses = ['CC0-1.0']\n",
                "agreement = { title = 'Terms', url = 'https://example.invalid/CLA.md' }\n",
                "[namespaces]\na = {}\n",
            )
            .as_bytes(),
        )
        .unwrap();
        assert_eq!(
            manifest.agreement,
            Some(Agreement {
                title: "Terms".into(),
                url: "https://example.invalid/CLA.md".into(),
            })
        );
    }
}
