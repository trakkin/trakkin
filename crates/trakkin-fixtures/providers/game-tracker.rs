mod provider;

const SERVICE: trakkin_fixtures::Service = trakkin_fixtures::Service::GameTracker;
const VERSION: &str = "1.0.0";

fn main() -> anyhow::Result<()> {
    provider::serve()
}
