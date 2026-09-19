use std::io;

fn main() -> io::Result<()> {
    trakkin_web::export_openapi(&trakkin::http::openapi())?;
    Ok(())
}
