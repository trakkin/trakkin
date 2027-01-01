use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::{Digest, Limits, Namespace, Record};

use crate::{Error, Manifest, NamespaceDefinition, Result};

pub const SHARD_LIMITS: Limits = Limits {
    bytes: MAX_SHARD_BYTES,
    records: 16_384,
    selections_per_record: 256,
};
pub(crate) const MANIFEST_PATH: &str = "manifest.toml";
pub(crate) const MAX_ANCILLARY_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_SHARD_BYTES: usize = 768 * 1024;
const MAX_PATH_BYTES: usize = 1024;

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum PathKind {
    Manifest,
    Shard,
    Other,
}

#[derive(Clone, Copy)]
pub(crate) struct Layout<'m> {
    root: &'m str,
    namespaces: &'m BTreeMap<Namespace, NamespaceDefinition>,
}

impl Manifest {
    pub(crate) fn layout(&self) -> Layout<'_> {
        Layout {
            root: self.shards_root(),
            namespaces: &self.namespaces,
        }
    }

    pub fn shard_path(&self, record: &Record) -> String {
        format!("{}.trk", self.layout().placement(record))
    }
}

impl Layout<'_> {
    pub(crate) fn classify(&self, path: &str) -> Result<PathKind> {
        check_path(path)?;
        if path == MANIFEST_PATH {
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
            || parts[1].len() > 65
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

    pub(crate) fn placement(&self, record: &Record) -> String {
        let anchor = record
            .statement()
            .selections()
            .map(|selection| &selection.root)
            .min()
            .expect("statements select at least one root");
        let hash = Digest::of_bytes(anchor.as_str().as_bytes());
        let hash = hash.hex();
        format!(
            "{}{}/{}/{}",
            self.prefix(),
            directory(record),
            &hash[..2],
            &hash[2..3]
        )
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
        let radix = path
            .rsplit_once('/')
            .and_then(|(_, leaf)| leaf.strip_suffix(".trk"))
            .and_then(|leaf| leaf.get(1..))
            .expect("classified shard path");
        if !id.hex().starts_with(radix) {
            return Err(Error::Invalid(format!(
                "assertion {id} is outside the shard's radix prefix: {path}"
            )));
        }
        Ok(())
    }

    pub(crate) fn check_leaves<'a>(&self, paths: impl IntoIterator<Item = &'a str>) -> Result<()> {
        let shards: BTreeSet<_> = paths
            .into_iter()
            .filter(|path| matches!(self.classify(path), Ok(PathKind::Shard)))
            .collect();
        for path in &shards {
            if shorter_leaves(path).any(|path| shards.contains(path.as_str())) {
                return Err(overlapping_leaves(path));
            }
        }
        Ok(())
    }
}

pub(crate) fn check_path(path: &str) -> Result<()> {
    if path.len() > MAX_PATH_BYTES || path.split('/').any(|part| !safe_component(part)) {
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

pub(crate) fn lower_hex(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The paths of the shards that would also cover the assertions of this one.
pub(crate) fn shorter_leaves(path: &str) -> impl Iterator<Item = String> {
    let (directory, leaf) = path.rsplit_once('/').expect("classified shard path");
    let leaf = leaf
        .strip_suffix(".trk")
        .expect("classified shard extension");
    (1..leaf.len()).map(move |length| format!("{directory}/{}.trk", &leaf[..length]))
}

pub(crate) fn overlapping_leaves(path: &str) -> Error {
    Error::Invalid(format!("overlapping radix leaves at {path}"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::MANIFEST;

    #[test]
    fn shards_only_live_in_folders_of_declared_namespaces() {
        let classify = |folder: &str, path: &str| {
            let text = MANIFEST.replace("licenses", &format!("shards = {folder:?}\nlicenses"));
            let manifest = Manifest::parse(text.as_bytes()).unwrap();
            manifest.layout().classify(path).ok()
        };
        for (folder, path) in [("mappings", "mappings/a+b/12/3.trk"), (".", "a+b/12/3.trk")] {
            assert_eq!(classify(folder, path), Some(PathKind::Shard), "{path}");
        }
        for path in ["README.md", "docs/guide.md"] {
            assert_eq!(classify("mappings", path), Some(PathKind::Other), "{path}");
        }
        for path in [
            "mappings/a+bb/12/3.trk",
            "mappings/b+a/12/3.trk",
            "mappings/a+b/notes.md",
            "notes.trk",
            "a+b/12/3.trk",
            "docs/12/3.trk",
        ] {
            assert_eq!(classify("mappings", path), None, "{path}");
        }
    }
}
