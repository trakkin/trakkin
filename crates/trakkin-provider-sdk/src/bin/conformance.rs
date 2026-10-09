use tokio::process::Command;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [executable, id, version] = args.as_slice() else {
        return Err("usage: trakkin-provider-conformance EXECUTABLE PROVIDER_ID VERSION".into());
    };
    trakkin_provider_sdk::testing::check(&mut Command::new(executable), id, version).await
}
