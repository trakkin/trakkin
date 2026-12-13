use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};

use crate::{Options, Universe};

const MARKER: &str = "trakkin-demo-v1.json";

pub struct Sandbox {
    pub root: PathBuf,
    pub world: Universe,
    _lock: File,
}

pub fn save(path: &Path, data: &impl Serialize) -> Result<()> {
    let temp = path.with_extension("new");
    fs::write(&temp, serde_json::to_vec_pretty(data)?)?;
    fs::rename(temp, path)?;
    Ok(())
}

pub fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

impl Sandbox {
    fn lock(parent: &Path) -> Result<File> {
        fs::create_dir_all(parent)?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(parent.join(".demo.lock"))?;
        lock.try_lock()
            .context("A demo is already running. Stop it before resetting.")?;
        Ok(lock)
    }

    pub fn load(root: &Path) -> Result<Universe> {
        ensure!(
            !root.is_symlink(),
            "Refusing to use a symlink as the demo directory"
        );
        let marker = root.join(MARKER);
        ensure!(
            !marker.is_symlink(),
            "Refusing to use a symlink as the demo marker"
        );
        read(&marker).context("Not a Trakkin demo directory; refusing to modify it")
    }

    fn discard(root: &Path) -> Result<()> {
        if root.try_exists()? {
            Self::load(root)?;
            fs::remove_dir_all(root)?;
        }
        Ok(())
    }

    pub fn remove(parent: &Path) -> Result<()> {
        let _lock = Self::lock(parent)?;
        Self::discard(&parent.join("demo"))
    }

    pub fn open(parent: &Path, options: &Options) -> Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let lock = Self::lock(parent)?;
        let root = parent.join("demo");
        options.universe(None)?;
        if options.reset {
            Self::discard(&root)?;
        }
        let saved = root.try_exists()?.then(|| Self::load(&root)).transpose()?;
        let world = options.universe(saved.as_ref())?;
        if let Some(previous) = saved {
            ensure!(
                world == previous,
                "Demo settings changed. Use --reset to rebuild the sandbox."
            );
        } else {
            fs::DirBuilder::new().mode(0o700).create(&root)?;
            save(&root.join(MARKER), &world)?;
        }
        Ok(Self {
            root,
            world,
            _lock: lock,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn reset_refuses_a_borrowed_marker() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("demo");
        fs::create_dir(&root)?;
        let other = tmp.path().join("other.json");
        save(&other, &Options::default().universe(None)?)?;
        symlink(other, root.join(MARKER))?;
        assert!(Sandbox::remove(tmp.path()).is_err());
        assert!(root.is_dir());
        Ok(())
    }

    #[test]
    fn reset_never_touches_an_unmarked_or_running_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let options = Options {
            reset: true,
            ..Default::default()
        };
        let live = Sandbox::open(tmp.path(), &options).unwrap();
        assert!(Sandbox::open(tmp.path(), &options).is_err());
        drop(live);
        fs::remove_file(tmp.path().join("demo").join(MARKER)).unwrap();
        assert!(Sandbox::open(tmp.path(), &options).is_err());
        assert!(tmp.path().join("demo").exists());
    }
}
