use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    trakkin::runtime::run_from_environment().await
}
