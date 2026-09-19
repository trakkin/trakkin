use std::{env, fs, io, path::PathBuf};

use serde::Serialize;

pub fn export_openapi(document: &impl Serialize) -> io::Result<PathBuf> {
    let mut args = env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: export_openapi <output-path>",
        ));
    };
    let path = PathBuf::from(path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut json = serde_json::to_vec_pretty(document)?;
    json.push(b'\n');
    fs::write(&path, json)?;
    Ok(path)
}
