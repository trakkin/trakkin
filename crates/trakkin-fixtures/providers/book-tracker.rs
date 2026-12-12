mod provider;

const SERVICE: trakkin_fixtures::Service = trakkin_fixtures::Service::BookTracker;

fn main() -> anyhow::Result<()> {
    provider::serve()
}
