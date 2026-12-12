use std::{
    fs,
    io::{self, Write},
    net::SocketAddr,
    path::Path,
};

use super::configuration::{bind_address, data_directory};
use crate::services::instance::DEFAULT_BIND;

pub(crate) const LISTENER: &str = ".http-address";

pub(super) fn publish(directory: &Path, address: SocketAddr) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    write!(file, "{address}")?;
    file.persist(directory.join(LISTENER))?;
    Ok(())
}

fn active_address() -> io::Result<SocketAddr> {
    if let Some(address) = bind_address().map_err(io::Error::other)?
        && address.port() != 0
    {
        return Ok(address);
    }
    let directory = data_directory().map_err(io::Error::other)?;
    match fs::read_to_string(directory.join(LISTENER)) {
        Ok(value) => value.parse().map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(DEFAULT_BIND),
        Err(error) => Err(error),
    }
}

pub(super) fn run_healthcheck() -> io::Result<()> {
    trakkin_web::healthcheck(active_address()?)
}
