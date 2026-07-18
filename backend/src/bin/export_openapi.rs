use std::{fs, io, path::Path};

fn main() -> io::Result<()> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/openapi");
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join("trakkin.openapi.json"),
        trakkin::http::openapi().to_pretty_json()?,
    )
}
