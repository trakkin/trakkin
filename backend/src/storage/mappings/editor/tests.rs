use trakkin_mappings_language::{Side, parse_record};

use super::*;

fn item(title: &str, addresses: Vec<ContentAddress>) -> Item {
    Item {
        key: title.to_lowercase(),
        title: title.into(),
        addresses,
        ..Item::default()
    }
}

fn selection(selection: &str) -> ContentAddress {
    ContentAddress::Selection {
        selection: selection.into(),
    }
}

#[test]
fn checks_locate_form_errors_under_their_selection() {
    let record = parse_record(
        "a.example://work <=> b.example://work :: episode(episode=1..3)",
        SUBMISSION_LIMITS,
    )
    .unwrap();
    let mut form = StatementForm::from(record.statement());
    form.right.selections[0].weight = "0".into();
    let checked = check("", Some(&form));
    assert!(checked.record.is_none());
    assert_eq!(
        checked.diagnostics[0].location,
        Some(Location {
            side: Side::Right,
            index: 0
        })
    );
}

#[test]
fn checks_return_the_canonical_record_and_its_form() {
    let checked = check(
        "# Same film\na.example://film/1 <=> b.example://movie/7",
        None,
    );
    assert_eq!(
        checked.record.as_deref(),
        Some("# Same film\na.example://film/1 <=> b.example://movie/7\n")
    );
    assert_eq!(
        checked.form.unwrap().right.selections[0].reference,
        "b.example://movie/7"
    );
    assert!(checked.diagnostics.is_empty());
}

#[test]
fn checks_of_several_records_have_no_form_and_report_lines() {
    let checked = check(
        "a.example://1 <=> b.example://1\n\na.example://2 !<=> b.example://2\n",
        None,
    );
    assert!(checked.form.is_none());
    assert_eq!(
        checked.record.as_deref(),
        Some("a.example://1 <=> b.example://1\n\na.example://2 !<=> b.example://2\n")
    );
    assert_eq!(checked.diagnostics.len(), 1);
    assert!(checked.diagnostics[0].message.starts_with("Line 3: "));
    assert!(checked.diagnostics[0].location.is_none());

    let checked = check("a.example://1 <=>", None);
    assert!(checked.record.is_none());
    assert!(checked.diagnostics[0].message.starts_with("Line 1: "));
}

#[test]
fn parts_come_from_counters_and_child_selections() {
    let items = [
        item(
            "Show",
            vec![
                ContentAddress::reference("tv.example://show/1"),
                ContentAddress::counter("tv.example://show/1", "episode", "episode"),
            ],
        ),
        item(
            "Pilot",
            vec![selection(
                "tv.example://show/1 :: episode(season=1, episode=1)",
            )],
        ),
        item(
            "Other",
            vec![selection("tv.example://show/2 :: chapter(chapter=1)")],
        ),
    ];
    assert_eq!(
        parts("tv.example://show/1", &items),
        vec![MappingPart {
            target: "episode".into(),
            fields: vec![
                MappingField {
                    name: "season".into(),
                    role: MappingFieldRole::Segment
                },
                MappingField {
                    name: "episode".into(),
                    role: MappingFieldRole::Ordinal
                },
            ],
        }]
    );
}

#[test]
fn positions_are_sorted_deduplicated_and_paged() {
    let last = POSITIONS_PAGE + 10;
    let mut items = (1..=last)
        .rev()
        .map(|episode| {
            item(
                &format!("Episode {episode}"),
                vec![selection(&format!(
                    "tv.example://show/1 :: episode(season=1, episode={episode})"
                ))],
            )
        })
        .collect::<Vec<_>>();
    items.push(item(
        "Duplicate",
        vec![selection(
            "tv.example://show/1 :: episode(season=1, episode=2)",
        )],
    ));
    items.push(item(
        "Season",
        vec![selection("tv.example://show/1 :: season(season=1)")],
    ));
    let first = positions("tv.example://show/1", "episode", &items, 0);
    assert_eq!(first.rows.len(), POSITIONS_PAGE);
    assert_eq!(first.rows[1].label, "season 1 \u{00b7} episode 2");
    assert_eq!(first.rows[1].detail, "Episode 2");
    assert_eq!(first.rows[1].context["season"], "1");
    assert_eq!(first.rows[1].coordinates["episode"], "2");
    assert_eq!(first.next, Some(POSITIONS_PAGE.to_string()));
    assert!(!first.complete);
    let rest = positions("tv.example://show/1", "episode", &items, POSITIONS_PAGE);
    assert_eq!(rest.rows.len(), 10);
    assert_eq!(rest.rows[9].coordinates["episode"], last.to_string());
    assert!(rest.next.is_none());
}

#[test]
fn counters_list_positions_up_to_the_observed_extent() {
    let mut anime = item(
        "Anime",
        vec![
            ContentAddress::reference("anime.example://anime/1"),
            ContentAddress::counter("anime.example://anime/1", "episode", "episode"),
        ],
    );
    anime.extents = vec![crate::models::catalog::Extent {
        axis: "episode".into(),
        count: 3,
        complete: false,
    }];
    let listed = positions("anime.example://anime/1", "episode", &[anime.clone()], 0);
    assert_eq!(
        listed
            .rows
            .iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["episode 1", "episode 2", "episode 3"]
    );
    assert!(listed.rows.iter().all(|row| row.context.is_empty()));
    assert!(!listed.complete);
    anime.extents[0].complete = true;
    assert!(positions("anime.example://anime/1", "episode", &[anime], 0).complete);
}

#[test]
fn alternate_selections_describe_parts_and_positions() {
    let mut episode = item(
        "Pilot",
        vec![ContentAddress::reference("local.example://1")],
    );
    episode.alternates = vec![selection(
        "tv.example://show/1 :: episode(season=1, episode=1)",
    )];
    let items = [episode];
    assert_eq!(parts("tv.example://show/1", &items)[0].target, "episode");
    assert_eq!(
        positions("tv.example://show/1", "episode", &items, 0).rows[0].label,
        "season 1 \u{00b7} episode 1"
    );
}
