#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [executable, manifest] = args.as_slice() else {
        return Err("usage: trakkin-provider-conformance EXECUTABLE PROVIDER_TOML".into());
    };
    trakkin_provider_sdk::testing::check(executable, &std::fs::read_to_string(manifest)?).await
}
