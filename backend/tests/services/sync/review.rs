use trakkin::services::sync::{Preview, plan};

use super::*;

#[tokio::test]
async fn findings_group_thousands_of_items_and_page_their_evidence() {
    let harness = Harness::start().await;
    let store = &harness.service.store;
    let policy = harness.save(policy(false)).await;
    let request = &policy.draft.request;
    let replan = async |library: &[(Uuid, Item)]| {
        let started = harness.service.start(OWNER_ID, policy.id, true).await;
        let claim = store.claim_plan().await.unwrap().unwrap();
        let plan = plan(request, library, []);
        store.finish_plan(&claim, Ok(plan)).await.unwrap();
        harness.run(started.unwrap().run.id).await
    };
    let groups = async |run| {
        let page = store.findings(OWNER_ID, run, None).await;
        page.unwrap().groups
    };
    let library = (1..=2051)
        .map(|key| (SOURCE, item(&key.to_string(), 1)))
        .collect::<Vec<_>>();
    let run = replan(&library).await;
    assert_eq!((run.run.finding_count, run.run.write_count), (2051, 0));
    let found = groups(None).await;
    let [group] = found.as_slice() else {
        panic!("expected one finding group")
    };
    assert_eq!(group.kind, FindingKind::EntryCreationDisabled);
    assert_eq!(group.source_id, Some(SOURCE));
    assert_eq!(group.count, 2051);

    let items = async |user, cursor| {
        let page = store.finding_items(user, group.id, cursor).await;
        page.unwrap()
    };
    let first = items(OWNER_ID, None).await;
    assert_eq!(first.items.len(), 30);
    assert_eq!(first.items[0].item_key.as_deref(), Some("1"));
    let reference = first.items[0].reference.as_deref();
    assert_eq!(reference, Some("example.tracker://media/1"));
    let second = items(OWNER_ID, first.next_cursor).await;
    assert_eq!(second.items[0].position, 31);
    let last = items(OWNER_ID, Some(2050)).await;
    assert_eq!(last.items[0].position, 2051);
    assert!(last.next_cursor.is_none());
    assert!(items(Uuid::nil(), None).await.items.is_empty());

    replan(&[]).await;
    assert!(groups(None).await.is_empty());
    assert_eq!(groups(Some(run.run.id)).await.len(), 1);
}

#[tokio::test]
async fn a_finished_review_leaves_the_queue_but_stays_in_the_timeline() {
    let harness = Harness::scanned().await;
    let activity = ActivityStore::new(harness.database.pool.clone());
    let mut draft = policy(false);
    draft.review = true;
    let policy = harness.save(draft).await;
    let run = harness.plan(&policy, false).await;
    let request = async |filter| {
        let page = activity.page(OWNER_ID, filter, None, None, None).await;
        let mut events = page.unwrap().events.into_iter();
        let request = events
            .find(|event| event.run_id == Some(run.run.id) && event.status == "awaiting_review");
        request.map(|event| event.id)
    };
    let event = request(TimelineFilter::Review).await.unwrap();
    let skipped = [run.writes[0].id];
    let remaining = harness.review(&run, Some(&skipped), ReviewDecision::Skip);
    let remaining = remaining.await.unwrap();
    assert_eq!(request(TimelineFilter::Review).await, Some(event));
    let policies = harness.service.store.policies(OWNER_ID).await.unwrap();
    let active = policies[0].active_run.as_ref().unwrap();
    assert_eq!(active.id, run.run.id);
    assert_eq!(active.status, RunStatus::AwaitingReview);
    harness.approve(&remaining).await.unwrap();
    assert_eq!(request(TimelineFilter::Review).await, None);
    assert_eq!(request(TimelineFilter::All).await, Some(event));
    let detail = activity.detail(OWNER_ID, event).await.unwrap();
    let evidence = serde_json::to_value(detail.evidence.unwrap()).unwrap();
    assert_eq!(evidence["data"]["writes"]["queued"], 3);
    assert_eq!(evidence["data"]["writes"]["skipped"], 1);
}

#[tokio::test]
async fn list_removals_and_notes_need_review_and_an_incomplete_scan_removes_nothing() {
    let harness = Harness::scanned().await;
    for (library, listed, note) in [(SOURCE, false, "  new  "), (DESTINATION, true, "old")] {
        let mut entry = item("10", 0);
        entry.state.as_mut().unwrap().fields.extend([
            value(list(library), ItemValue::Flag(listed)),
            value(Field::Note, ItemValue::Text(note.into())),
        ]);
        harness.record(library, &entry).await;
    }
    let mut draft = policy(true);
    draft.request.memberships = vec![MembershipRoute {
        source: SOURCE,
        source_list: "planned".into(),
        destination: DESTINATION,
        destination_list: "weekend".into(),
        mirror: true,
    }];
    draft.request.selections = vec![selected(Selection::Notes, Resolver::Unanimous)];
    let policy = harness.save(draft).await;
    let run = harness.plan(&policy, false).await;
    assert_eq!(run.run.status, RunStatus::AwaitingReview);
    assert_eq!(run.impact.pending, 1);
    assert_eq!(run.impact.list_removals, 1);
    assert_eq!(run.impact.completion_changes, 0);
    assert_eq!(run.impact.note_changes, 1);
    assert!(harness.gateway.batches().is_empty());

    sqlx::query("UPDATE catalog_scans SET status = 'partial' WHERE source_id = $1")
        .bind(SOURCE)
        .execute(&harness.database.pool)
        .await
        .unwrap();
    let request = &policy.draft.request;
    let preview = harness.service.preview_request(OWNER_ID, request).await;
    let writes = preview.unwrap().writes;
    assert_eq!(writes.len(), 1);
    let note = value(Field::Note, ItemValue::Text("  new  ".into()));
    assert_eq!(writes[0].fields, [note]);
}

#[tokio::test]
async fn review_shows_the_destinations_artwork_or_else_the_contributing_librarys() {
    let harness = Harness::scanned().await;
    let mut series = item("100", 0);
    series.artwork.portrait = Some("poster".into());
    harness.record(SOURCE, &series).await;
    let mut episode = item("10", 5);
    episode.parent = Some(series.key.clone());
    harness.record(SOURCE, &episode).await;
    let policy = harness.save(policy(false)).await;
    let run = harness.plan(&policy, true).await;
    let mut local = item("10", 0);
    local.artwork.portrait = Some("local".into());
    for (library, shown) in [(SOURCE, series), (DESTINATION, local)] {
        if library == DESTINATION {
            harness.record(DESTINATION, &shown).await;
        }
        let mut writes = harness.run(run.run.id).await.writes.into_iter();
        let change = writes.find(|write| write.document.item_key == "10");
        let change = change.unwrap();
        assert_eq!(change.artwork_source_id, library);
        assert_eq!(change.artwork_item_key, shown.key);
        assert_eq!(change.artwork, shown.artwork);
    }
}

#[tokio::test]
async fn a_preview_replaces_a_later_run_that_waits_for_review_but_not_one_that_is_sending() {
    let harness = Harness::scanned().await;
    for (review, statuses) in [
        (true, [RunStatus::Applying, RunStatus::Cancelled]),
        (false, [RunStatus::Previewed, RunStatus::Applying]),
    ] {
        let mut draft = policy(true);
        draft.review = review;
        let saved = harness.save(draft).await;
        let preview = harness.plan(&saved, true).await;
        let later = harness.plan(&saved, false).await;
        assert_eq!(harness.approve(&preview).await.is_ok(), review);
        for (run, status) in [&preview, &later].into_iter().zip(statuses) {
            assert_eq!(harness.run(run.run.id).await.run.status, status);
        }
        let store = &harness.service.store;
        store.remove_policy(OWNER_ID, saved.id).await.unwrap();
    }
}

#[tokio::test]
async fn review_groups_children_by_library_and_parent_across_pages() {
    let harness = Harness::scanned().await;
    let mut series = item("300", 0);
    series.artwork.portrait = Some("poster".into());
    harness.record(DESTINATION, &series).await;
    for key in ["100", "200"] {
        let parent = Item {
            parent: Some(series.key.clone()),
            title: "Shared title".into(),
            ..item(key, 0)
        };
        harness.record(DESTINATION, &parent).await;
    }
    for n in 10..40 {
        let child = Item {
            parent: Some(if n == 39 { "200" } else { "100" }.into()),
            order: vec![40 - n],
            ..item(&n.to_string(), 0)
        };
        harness.record(DESTINATION, &child).await;
    }
    let run = plan_copies(&harness, 10..=40, |_| {}).await;
    assert_eq!(run.impact.pending, 31);
    assert_eq!(run.writes.len(), 1);
    assert_eq!(run.writes[0].document.item_key, "40");
    assert_eq!(run.groups.len(), 2);
    assert_eq!(run.groups[0].pending, 29);
    assert_eq!(run.groups[0].artwork_item_key, series.key);
    assert_eq!(run.groups[0].artwork, series.artwork);

    let page = async |cursor, library| {
        let store = &harness.service.store;
        let group = Some((library, "100"));
        let page = store.run_writes(OWNER_ID, run.run.id, cursor, group).await;
        page.unwrap()
    };
    let first = page(None, DESTINATION).await;
    let second = page(first.next_cursor, DESTINATION).await;
    assert!(second.next_cursor.is_none());
    let writes = first.writes.iter().chain(&second.writes);
    let keys = writes.map(|write| write.document.item_key.clone());
    assert!(keys.eq((10..=38).rev().map(|n| n.to_string())));
    assert!(page(None, SOURCE).await.writes.is_empty());
}

#[tokio::test]
async fn the_impact_counts_unseen_pages_but_not_what_is_already_decided() {
    let harness = Harness::scanned().await;
    let run = plan_copies(&harness, 1..=30, |plan| {
        let write = &mut plan.writes[0];
        write.fields.extend([
            value(Field::Rating, None),
            value(Field::Completed, ItemValue::Flag(true)),
        ]);
        let channels = [Selection::History, Selection::Rating];
        write.effects.channels.extend(channels);
    })
    .await;
    assert!(run.next_write_cursor.is_some());
    assert!(run.writes.len() < 30);
    assert_eq!(run.impact.pending, 30);
    assert_eq!(run.impact.rating_changes, 30);
    assert_eq!(run.impact.clearances, 30);
    assert_eq!(run.impact.undated, 30);
    assert_eq!(run.impact.history, 0);
    let first = [run.writes[0].id];
    let remaining = harness.review(&run, Some(&first), ReviewDecision::Skip);
    let remaining = remaining.await.unwrap();
    assert_eq!(remaining.impact.pending, 29);
    assert_eq!(remaining.impact.undated, 29);
    let store = &harness.service.store;
    let next = store.run_writes(OWNER_ID, run.run.id, run.next_write_cursor, None);
    let next = next.await.unwrap();
    assert!(next.next_cursor.is_none());
    let pending = run.writes[1..].iter().chain(&next.writes);
    let pending = pending.map(|write| write.id).collect::<Vec<_>>();
    let done = harness.review(&remaining, Some(&pending), ReviewDecision::Skip);
    let done = done.await.unwrap();
    assert_eq!(done.impact.pending, 0);
    assert_eq!(done.impact.clearances, 0);
    assert!(harness.gateway.batches().is_empty());
}

/// Previews one change for each key, all made from the same planned change.
async fn plan_copies(
    harness: &Harness,
    keys: impl Iterator<Item = u32>,
    change: impl FnOnce(&mut Preview),
) -> RunDetail {
    let (service, store) = (&harness.service, &harness.service.store);
    let saved = harness.save(policy(false)).await;
    let started = service.start(OWNER_ID, saved.id, true).await.unwrap();
    let claim = store.claim_plan().await.unwrap().unwrap();
    let request = &saved.draft.request;
    let mut plan = service.preview_request(OWNER_ID, request).await.unwrap();
    plan.writes.truncate(1);
    change(&mut plan);
    let example = plan.writes.remove(0);
    plan.writes = keys
        .map(|key| {
            let mut write = example.clone();
            write.item_key = key.to_string();
            write
        })
        .collect();
    store.finish_plan(&claim, Ok(plan)).await.unwrap();
    harness.run(started.run.id).await
}

#[tokio::test]
async fn an_effect_the_policy_did_not_know_needs_review_and_cannot_override_another_policy() {
    for contested in [false, true] {
        let harness = Harness::scanned().await;
        let saved = harness.save(policy(true)).await;
        if contested {
            let mut status = policy(true);
            status.name = "Protect independent status writer".into();
            status.request.selections = vec![selected(Selection::Status, Resolver::Precedence)];
            harness.save(status).await;
        }
        *harness.gateway.drift.lock().unwrap() = true;
        let run = harness.plan(&saved, false).await;
        assert!(!harness.service.execute_next().await.unwrap());
        assert_eq!(run.impact.pending, 4);
        assert_eq!(run.impact.status_changes, 4);
        assert!(run.run.finding_count > 0);
        assert_eq!(harness.approve(&run).await.is_err(), contested);
        let reviewed = harness.run(run.run.id).await;
        let status = if contested {
            WriteStatus::Cancelled
        } else {
            WriteStatus::Queued
        };
        assert_eq!(count(&reviewed, status), 4);
        assert!(harness.gateway.batches().is_empty());
    }
}
