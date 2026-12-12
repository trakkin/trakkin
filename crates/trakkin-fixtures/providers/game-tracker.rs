mod provider;

const SERVICE: trakkin_fixtures::Service = trakkin_fixtures::Service::GameTracker;

fn main() -> anyhow::Result<()> {
    provider::serve()
}
