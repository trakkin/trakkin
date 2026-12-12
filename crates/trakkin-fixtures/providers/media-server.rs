mod provider;

const SERVICE: trakkin_fixtures::Service = trakkin_fixtures::Service::MediaServer;

fn main() -> anyhow::Result<()> {
    provider::serve()
}
