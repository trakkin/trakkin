mod provider;

const SERVICE: trakkin_fixtures::Service = trakkin_fixtures::Service::TvTracker;

fn main() -> anyhow::Result<()> {
    provider::serve()
}
