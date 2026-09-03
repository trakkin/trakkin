use std::{env, path::Path};

use trakkin_mappings_corpus::{Corpus, GitRepository, SHARD_LIMITS};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let usage = "usage: trakkin-corpus <check|path> CHECKOUT BRANCH [CANDIDATE_COMMIT|ASSERTION]";
    let operation = args.next().ok_or(usage)?;
    let directory = args.next().ok_or(usage)?;
    let branch = args.next().ok_or(usage)?;
    let value = args.next();
    if args.next().is_some() {
        return Err(usage.into());
    }
    let git = GitRepository::open(Path::new(&directory))?;
    let mut corpus = Corpus::local_inferred(git, &format!("refs/heads/{branch}"))?;
    let base = corpus.refresh()?;
    match operation.as_str() {
        "check" => {
            let candidate = value
                .map(|rev| corpus.candidate(&rev.parse()?))
                .transpose()?;
            let revision = candidate.as_ref().unwrap_or(&base);
            println!(
                "{} {} {} assertions",
                revision.manifest().instance,
                revision.commit(),
                revision.len()
            );
        }
        "path" => {
            let record =
                trakkin_mappings_language::parse_record(&value.ok_or(usage)?, SHARD_LIMITS)
                    .map_err(|error| format!("{error}"))?;
            println!("{}", base.manifest().shard_path(&record));
        }
        _ => return Err(usage.into()),
    }
    Ok(())
}
