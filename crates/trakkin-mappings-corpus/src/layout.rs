use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::{Digest, Limits, Namespace, Record};

use crate::{Error, Manifest, NamespaceDefinition, Result};

pub(crate) const MAX_SHARD: usize = 768 * 1024;
pub const SHARD_LIMITS: Limits = Limits {
    bytes: MAX_SHARD,
    records: 16_384,
    selections_per_record: 256,
};

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum PathKind {
    Manifest,
    Shard,
    Other,
}

pub(crate) struct Layout<'m> {
    root: &'m str,
    namespaces: &'m BTreeMap<Namespace, NamespaceDefinition>,
}

pub(crate) fn check_path(path: &str) -> Result<()> {
    if path.len() > 1024 || path.split('/').any(|part| !safe_component(part)) {
        return Err(Error::Invalid(format!("invalid corpus path {path:?}")));
    }
    Ok(())
}

pub(crate) fn safe_component(part: &str) -> bool {
    !(part.is_empty()
        || matches!(part, "." | "..")
        || part.eq_ignore_ascii_case(".git")
        || part.contains('\\')
        || part.chars().any(char::is_control))
}

impl Manifest {
    pub(crate) fn layout(&self) -> Layout<'_> {
        Layout {
            root: self.shards_root(),
            namespaces: &self.namespaces,
        }
    }
}

impl Layout<'_> {
    pub(crate) fn classify(&self, path: &str) -> Result<PathKind> {
        check_path(path)?;
        if path == "manifest.toml" {
            return Ok(PathKind::Manifest);
        }
        let outside = || {
            if path.ends_with(".trk") {
                Err(Error::Invalid(format!(
                    "{path} is a .trk file outside a folder of declared namespaces"
                )))
            } else {
                Ok(PathKind::Other)
            }
        };
        let Some((directory, leaf)) = self.within(path).and_then(|rest| rest.split_once('/'))
        else {
            return outside();
        };
        let Some(declared) = self.declared(directory) else {
            return outside();
        };
        if declared.iter().any(|(_, known)| !known) {
            return if path.ends_with(".trk") {
                Err(Error::Invalid(format!(
                    "unregistered shard namespace: {path}"
                )))
            } else {
                Ok(PathKind::Other)
            };
        }
        let namespaces = declared
            .into_iter()
            .map(|(namespace, _)| namespace)
            .collect::<Vec<_>>();
        let invalid = || Error::Invalid(format!("invalid assertion shard path {path:?}"));
        if !namespaces.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err(invalid());
        }
        let leaf = leaf.strip_suffix(".trk").ok_or_else(invalid)?;
        let parts: Vec<_> = leaf.split('/').collect();
        if parts.len() != 2
            || parts[0].len() != 2
            || parts[1].len() != 1
            || !parts.iter().all(|part| lower_hex(part))
        {
            return Err(invalid());
        }
        Ok(PathKind::Shard)
    }

    fn within<'p>(&self, path: &'p str) -> Option<&'p str> {
        if self.root.is_empty() {
            Some(path)
        } else {
            path.strip_prefix(self.root)?.strip_prefix('/')
        }
    }

    fn declared(&self, directory: &str) -> Option<Vec<(Namespace, bool)>> {
        directory
            .split('+')
            .map(|part| {
                let namespace = part.parse::<Namespace>().ok()?;
                let known = self.namespaces.contains_key(&namespace);
                Some((namespace, known))
            })
            .collect()
    }

    fn prefix(&self) -> String {
        if self.root.is_empty() {
            String::new()
        } else {
            format!("{}/", self.root)
        }
    }

    pub(crate) fn check_placement(&self, path: &str, record: &Record, id: &Digest) -> Result<()> {
        let expected = directory(record);
        let located = self
            .within(path)
            .and_then(|rest| rest.split_once('/'))
            .map(|(directory, _)| directory);
        if located != Some(expected.as_str()) {
            return Err(Error::Invalid(format!(
                "assertion {id} belongs under {}{expected}/, not {path}",
                self.prefix()
            )));
        }
        Ok(())
    }
}

fn lower_hex(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn directory(record: &Record) -> String {
    record
        .statement()
        .selections()
        .map(|selection| selection.root.namespace())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join("+")
}
