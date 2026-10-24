use trakkin_provider_sdk::{
    control::async_trait,
    library::{
        ContentAddress, Item, ItemPage, Key, LibraryProvider, Observation, Result, State, field,
        value,
    },
};

struct Games;

#[async_trait]
impl LibraryProvider for Games {
    async fn list_items(&self, _: Key, _: Option<String>, _: u32) -> Result<ItemPage> {
        Ok(ItemPage {
            items: vec![Item {
                key: "1".into(),
                capability_profile: "game".into(),
                title: "Tidepool".into(),
                addresses: vec![ContentAddress::reference("example.arcade://item/1")],
                state: Some(State {
                    tracked: true,
                    fields: vec![Observation::new(
                        field::Kind::NamedCount("example.arcade://stats/achievements".into()),
                        value::Kind::Count(13),
                    )],
                    ..Default::default()
                }),
                ..Default::default()
            }],
            complete: true,
            cursor: None,
        })
    }
}

#[tokio::test]
async fn an_external_provider_reports_games_without_a_new_builtin_channel() {
    let source = Key::new("example.arcade", "library");
    let page = Games.list_items(source.clone(), None, 1).await.unwrap();
    let field = &page.items[0].state.as_ref().unwrap().fields[0];
    assert_eq!(
        field.value.as_ref().unwrap().kind,
        Some(value::Kind::Count(13))
    );
    assert!(Games.write(source, vec![]).await.is_err());
}
