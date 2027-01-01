use super::fixtures::{A, TRACKER};
use crate::{
    models::catalog::{ContentAddress, Field, Item, ItemValue as Value},
    services::sync::plan,
    testing::{request, tracked, value},
};

#[test]
fn work_grows_with_the_number_of_titles_and_not_with_their_square() {
    // Comparing every title with every other one exceeds the planner's work limit.
    const TITLES: usize = 4_000;
    let item = |source, title: usize, count| {
        let reference = format!("example.tracker://media/{title}");
        let progress = Field::Progress {
            axis: "episode".into(),
        };
        let item = Item {
            key: title.to_string(),
            addresses: vec![
                ContentAddress::reference(&reference),
                ContentAddress::counter(&reference, "episode", "episode"),
            ],
            state: Some(tracked(vec![value(progress, Value::Count(count))])),
            ..Default::default()
        };
        (source, item)
    };
    let items = (0..TITLES)
        .flat_map(|title| [item(A, title, 5), item(TRACKER, title, 1)])
        .collect::<Vec<_>>();
    let preview = plan(&request([A], [TRACKER]), &items, []);
    assert_eq!(preview.writes.len(), TITLES);
    for write in preview.writes {
        let mut titles = write.contributors.iter().map(|c| &c.item_key);
        assert!(titles.all(|title| *title == write.item_key));
    }
}
