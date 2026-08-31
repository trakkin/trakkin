use std::{env, path::Path};

use trakkin_mappings_corpus::{Corpus, GitRepository};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let usage = "usage: trakkin-corpus CHECKOUT BRANCH";
    let directory = args.next().ok_or(usage)?;
    let branch = args.next().ok_or(usage)?;
    if args.next().is_some() {
        return Err(usage.into());
    }
    let git = GitRepository::open(Path::new(&directory))?;
    let mut corpus = Corpus::local_inferred(git, &format!("refs/heads/{branch}"))?;
    let revision = corpus.refresh()?;
    println!(
        "{} {} {} assertions",
        revision.manifest().instance,
        revision.commit(),
        revision.len()
    );
    Ok(())
}
