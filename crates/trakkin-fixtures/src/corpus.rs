use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Result, ensure};
use trakkin_mappings_corpus::{Corpus, GitRepository, SHARD_LIMITS};
use trakkin_mappings_language::{parse, parse_with_limits};

use crate::{
    MAINTAINER, SECOND_PART, Scenario,
    Service::{self, AnimeTracker, MediaServer, TvTracker},
    Universe,
};

pub fn generate(root: &Path, world: &Universe, editorial: bool) -> Result<()> {
    if root.join(".git").exists() {
        return Ok(());
    }
    let staging = initialize(root, "main", &manifest())?;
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
                        "# One series split into two parts\n\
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

fn initialize(root: &Path, branch: &str, manifest: &str) -> Result<PathBuf> {
    let staging = root.with_extension("initializing");
    if staging.try_exists()? {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir(&staging)?;
    git(
        &staging,
        &["init", "--object-format=sha1", "--template=", "-b", branch],
    )?;
    git(&staging, &["config", "user.name", MAINTAINER])?;
    git(&staging, &["config", "user.email", "demo@example.invalid"])?;
    git(&staging, &["config", "commit.gpgsign", "false"])?;
    fs::write(staging.join("manifest.toml"), manifest)?;
    commit(&staging, "data(demo): initialize universe")?;
    Ok(staging)
}

pub fn publish(root: &Path, world: &Universe) -> Result<()> {
    let video = root.join("video.git");
    if !video.join(".git").exists() {
        let staging = initialize(&video, "v1", include_str!("corpus/video.toml"))?;
        if world.pairs() > 0 {
            let mut shows = String::new();
            for (movie, tmdb, tvdb) in crate::catalog::video_pairs() {
                let (left, right) = if movie {
                    ("movie", "movie")
                } else {
                    ("series", "tv")
                };
                writeln!(
                    shows,
                    "com.thetvdb://{left}/{tvdb} <=> org.themoviedb://{right}/{tmdb}\n"
                )?;
            }
            shard(&staging, "com.thetvdb+org.themoviedb", 0, &shows)?;
            let split = if world.split() {
                format!(
                    "{tv} :: episode(episode=1..12) <=> {first} :: episode(episode=1..12)\n\n\
                     {tv} :: episode(episode=13..24) <=> {second} :: episode(episode=1..12)\n",
                    tv = TvTracker.native_reference(1),
                    first = AnimeTracker.native_reference(1),
                    second = AnimeTracker.native_reference(SECOND_PART),
                )
            } else {
                native_pair(1)
            };
            shard(&staging, "co.anilist+org.themoviedb", 0, &split)?;
            let count = if world.size == crate::Size::Small {
                world.tracked()
            } else {
                world.pairs()
            };
            for (page, first) in (2..=count).step_by(1800).enumerate() {
                let mut file = String::new();
                for id in first..(first + 1800).min(count + 1) {
                    if id == 5 && world.includes(Scenario::Conflicts) {
                        writeln!(
                            file,
                            "# Brotherhood is a separate adaptation from the 2003 series.\n{} !<=> co.anilist://media/5114\n",
                            TvTracker.native_reference(id)
                        )?;
                    } else if !(id == 7 && world.includes(Scenario::Missing)) {
                        file.push_str(&native_pair(id));
                    }
                }
                shard(&staging, "co.anilist+net.myanimelist", page, &file)?;
            }
            commit(&staging, "data: match shows and movies")?;
        }
        fs::rename(staging, video)?;
    }
    let print = root.join("print.git");
    if !print.join(".git").exists() {
        let staging = initialize(&print, "v1", include_str!("corpus/print.toml"))?;
        if world.pairs() > 0 {
            let mut books = String::new();
            for (anilist, mal) in crate::catalog::print_pairs() {
                writeln!(
                    books,
                    "co.anilist://media/{anilist} <=> net.myanimelist://manga/{mal}\n"
                )?;
            }
            shard(&staging, "co.anilist+net.myanimelist", 0, &books)?;
            commit(&staging, "data: match manga")?;
        }
        fs::rename(staging, print)?;
    }
    Ok(())
}

fn shard(root: &Path, pair: &str, page: usize, file: &str) -> Result<()> {
    let dir = root
        .join("mappings")
        .join(pair)
        .join(format!("{:02x}", page / 16));
    fs::create_dir_all(&dir)?;
    write_shard(&dir.join(format!("{:x}.trk", page % 16)), file)
}

fn native_pair(id: u32) -> String {
    let left = TvTracker.native_reference(id);
    let right = AnimeTracker.native_reference(id);
    let count = crate::catalog::episodes(id);
    format!(
        "{left} <=> {right}\n\n{left} :: episode(episode=1..{count}) <=> {right} :: episode(episode=1..{count})\n\n"
    )
}

pub fn correct(root: &Path) -> Result<()> {
    let path = root.join("mappings/co.anilist+net.myanimelist/00/0.trk");
    let mut text = fs::read_to_string(&path)?;
    let mapping = parse(&native_pair(7))?;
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
    commit(root, "data(demo): correct the seventh mapping")
}

pub fn checkout(root: &Path) -> Result<Corpus> {
    Ok(Corpus::local_inferred(
        GitRepository::open(root)?,
        "refs/heads/main",
    )?)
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

fn folder(root: &Path, other: Service) -> PathBuf {
    let mut ids = [TvTracker.id(), other.id()];
    ids.sort_unstable();
    root.join("mappings").join(ids.join("+"))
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

fn commit(root: &Path, message: &str) -> Result<()> {
    git(root, &["add", "--all"])?;
    git(root, &["commit", "-m", message])?;
    git(root, &["update-server-info"])
}

fn pair(id: u32, other: Service) -> String {
    let (left, right) = (TvTracker.reference(id), other.reference(id));
    let episodes = crate::catalog::episodes(id);
    format!(
        "{left} <=> {right}\n\n{left} :: episode(episode=1..{episodes}) <=> {right} :: episode(episode=1..{episodes})\n\n"
    )
}

fn write_shard(path: &Path, text: &str) -> Result<()> {
    let mut records = parse_with_limits(text, SHARD_LIMITS)?.into_records();
    records.sort_by_cached_key(|record| record.assertion_id());
    let output = records
        .iter()
        .map(|record| record.format())
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(path, output)?;
    Ok(())
}
