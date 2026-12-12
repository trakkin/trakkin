mod provider;

const SERVICE: trakkin_fixtures::Service = trakkin_fixtures::Service::AnimeTracker;

fn main() -> anyhow::Result<()> {
    provider::serve()
}
