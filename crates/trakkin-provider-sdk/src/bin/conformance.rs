use std::{env, fs, process::ExitCode};

use trakkin_provider_sdk::{PROTOCOL_VERSION, testing};

const USAGE: &str = "Usage: trakkin-provider-conformance EXECUTABLE PROVIDER_TOML";

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let result = match args.as_slice() {
        [flag] if flag == "--version" => {
            println!(
                "trakkin-provider-conformance {} (protocol {PROTOCOL_VERSION})",
                env!("CARGO_PKG_VERSION")
            );
            return ExitCode::SUCCESS;
        }
        [flag] if flag == "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [executable, manifest] => match fs::read_to_string(manifest) {
            Ok(contents) => testing::check(executable, &contents).await,
            Err(error) => Err(format!("Could not read {}: {error}", manifest.display()).into()),
        },
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => {
            println!("Provider passed the protocol {PROTOCOL_VERSION} checks");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
