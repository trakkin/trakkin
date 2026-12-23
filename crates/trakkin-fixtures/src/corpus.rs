use std::{fmt::Write, fs, path::Path, process::Command};

use anyhow::{Result, ensure};
use trakkin_mappings_corpus::{Corpus, GitRepository};

use crate::{
    MAINTAINER, SECOND_PART, Scenario,
    Service::{self, AnimeTracker, MediaServer, TvTracker},
    Universe,
};

fn manifest() -> String {
    let mut text = String::from(
        r#"version = 1
instance = "demo"
licenses = ["CC0-1.0"]
classes = ["video"]
"#,
    );
    for service in [TvTracker, AnimeTracker, MediaServer] {
        text.push_str(&format!("[namespaces.\"{}\".references]\n", service.id()));
        text.push_str("'series/[0-9]+' = { episode = [\"episode\"] }\n");
    }
    text
}

fn folder(root: &Path, other: Service) -> std::path::PathBuf {
    let mut ids = [TvTracker.id(), other.id()];
    ids.sort_unstable();
    root.join("mappings").join(ids.join("+"))
}

pub(crate) fn git_command() -> Command {
    let mut command = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "core.hooksPath=/dev/null"]);
    command
}

fn git(root: &Path, args: &[&str]) -> Result<()> {
    let output = git_command()
        .current_dir(root)
        .env("GIT_AUTHOR_DATE", "2025-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2025-01-01T00:00:00Z")
        .args(args)
        .output()?;
    ensure!(
        output.status.success(),
        "git {}: {}",
        args[0],
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

pub fn checkout(root: &Path) -> Result<Corpus> {
    Ok(Corpus::local_inferred(
        GitRepository::open(root)?,
        "refs/heads/main",
    )?)
}

fn commit(root: &Path, message: &str) -> Result<()> {
    git(root, &["add", "--all"])?;
    git(root, &["commit", "-m", message])?;
    git(root, &["update-server-info"])
}

fn pair(id: u32, other: Service) -> String {
    let (left, right) = (TvTracker.reference(id), other.reference(id));
    format!(
        "{left} <=> {right}\n\n{left} :: episode(episode=1..24) <=> {right} :: episode(episode=1..24)\n\n"
    )
}

fn write_shard(path: &Path, text: &str) -> Result<()> {
    let mut records =
        trakkin_mappings_language::parse_with_limits(text, trakkin_mappings_corpus::SHARD_LIMITS)?
            .into_records();
    records.sort_by_cached_key(|record| record.assertion_id());
    let output = records
        .iter()
        .map(|record| record.format())
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(path, output)?;
    Ok(())
}

pub fn generate(root: &Path, world: &Universe, editorial: bool) -> Result<()> {
    if root.join(".git").exists() {
        return Ok(());
    }
    let staging = root.with_extension("initializing");
    if staging.try_exists()? {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir(&staging)?;
    git(
        &staging,
        &["init", "--object-format=sha1", "--template=", "-b", "main"],
    )?;
    git(&staging, &["config", "user.name", MAINTAINER])?;
    git(&staging, &["config", "user.email", "demo@example.invalid"])?;
    git(&staging, &["config", "commit.gpgsign", "false"])?;
    fs::write(staging.join("manifest.toml"), manifest())?;
    commit(&staging, "data(demo): initialize universe")?;
    if world.pairs() > 0 {
        let trackers = folder(&staging, AnimeTracker);
        for (page, first) in (1..=world.pairs()).step_by(1800).enumerate() {
            let dir = trackers.join(format!("{:02x}", page / 16));
            fs::create_dir_all(&dir)?;
            let mut file = String::new();
            for id in first..(first + 1800).min(world.pairs() + 1) {
                if id == 1 && world.split() {
                    writeln!(
                        file,
                        "# The Last Meridian, split into two parts\n\
                         {tv} :: episode(episode=1..12) <=> {first} :: episode(episode=1..12)\n\n\
                         {tv} :: episode(episode=13..24) <=> {second} :: episode(episode=1..12)\n",
                        tv = TvTracker.reference(1),
                        first = AnimeTracker.reference(1),
                        second = AnimeTracker.reference(SECOND_PART),
                    )?;
                } else if id == 5 && world.includes(Scenario::Conflicts) {
                    writeln!(
                        file,
                        "# Same title, different production\n{} !<=> {}\n",
                        TvTracker.reference(id),
                        AnimeTracker.reference(id)
                    )?;
                } else if !(id == 7 && world.includes(Scenario::Missing)
                    || editorial && id >= 8 && id % 4 == 0)
                {
                    file.push_str(&pair(id, AnimeTracker));
                }
            }
            write_shard(&dir.join(format!("{:x}.trk", page % 16)), &file)?;
        }
        let server = folder(&staging, MediaServer).join("00");
        fs::create_dir_all(&server)?;
        write_shard(&server.join("0.trk"), &pair(1, MediaServer))?;
        commit(&staging, "data(demo): publish reviewed mappings")?;
    }
    fs::rename(staging, root)?;
    Ok(())
}

pub fn correct(root: &Path) -> Result<()> {
    let path = folder(root, AnimeTracker).join("00/0.trk");
    let mut text = fs::read_to_string(&path)?;
    let mapping = trakkin_mappings_language::parse(&pair(7, AnimeTracker))?;
    for record in mapping.records() {
        let formatted = record.format();
        if text.contains(&formatted) {
            text = text.replace(&formatted, "");
        } else {
            text.push('\n');
            text.push_str(&formatted);
        }
    }
    write_shard(&path, &text)?;
    commit(root, "data(demo): change Lost in Transit mapping")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_corpus_and_correction_are_reproducible() {
        let tmp = tempfile::tempdir().unwrap();
        let world = crate::Options {
            size: Some(crate::Size::Tiny),
            ..Default::default()
        }
        .universe(None)
        .unwrap();
        let root = tmp.path().join("repo");
        generate(&root, &world, false).unwrap();
        let mut corpus = checkout(&root).unwrap();
        let first = corpus.refresh().unwrap();
        correct(&root).unwrap();
        assert_eq!(corpus.refresh().unwrap().len(), first.len() + 2);
        let other = tmp.path().join("second");
        generate(&other, &world, false).unwrap();
        assert_eq!(
            checkout(&other).unwrap().refresh().unwrap().commit(),
            first.commit()
        );
    }
}
