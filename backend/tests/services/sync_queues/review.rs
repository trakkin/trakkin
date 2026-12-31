use super::*;

#[tokio::test]
async fn findings_group_thousands_of_items_and_page_their_evidence() {
    let harness = Harness::start().await;
    let store = &harness.service.store;
    let draft = policy(false);
    let policy = harness.save(draft.clone()).await;
    let queued = harness
        .service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap();
    let claim = store.claim_plan().await.unwrap().unwrap();
    let library = (1..=2051)
        .map(|key| (SOURCE, item(&key.to_string(), 1)))
        .collect::<Vec<_>>();
    let plan = trakkin::services::sync::plan(&draft.request, &library, []);
    let preview = serde_json::to_value(&plan).unwrap();
    assert_eq!(preview["findings"].as_array().unwrap().len(), 1);
    assert_eq!(preview["findings"][0]["count"], 2051);
    assert!(preview.to_string().len() < 512);
    store.finish_plan(&claim, Ok(plan)).await.unwrap();
    let run = store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(run.run.finding_count, 2051);
    assert_eq!(run.run.write_count, 0);
    let groups = store.findings(OWNER_ID, None, None).await.unwrap().groups;
    let [group] = groups.as_slice() else {
        panic!("expected one finding group")
    };
    assert_eq!(group.kind, FindingKind::EntryCreationDisabled);
    assert_eq!(group.source_id, Some(SOURCE));
    assert_eq!(group.count, 2051);
    let first = store.finding_items(OWNER_ID, group.id, None).await.unwrap();
    assert_eq!(first.items.len(), 30);
    assert_eq!(first.items[0].item_key.as_deref(), Some("1"));
    assert_eq!(
        first.items[0].reference.as_deref(),
        Some("example.tracker://media/1")
    );
    let second = store
        .finding_items(OWNER_ID, group.id, first.next_cursor)
        .await
        .unwrap();
    assert_eq!(second.items[0].position, 31);
    let last = store
        .finding_items(OWNER_ID, group.id, Some(2050))
        .await
        .unwrap();
    assert_eq!(last.items[0].position, 2051);
    assert!(last.next_cursor.is_none());
    assert!(
        store
            .finding_items(Uuid::nil(), group.id, None)
            .await
            .unwrap()
            .items
            .is_empty()
    );

    harness
        .service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap();
    assert_eq!(
        store
            .findings(OWNER_ID, None, None)
            .await
            .unwrap()
            .groups
            .len(),
        1
    );
    let claim = store.claim_plan().await.unwrap().unwrap();
    store
        .finish_plan(
            &claim,
            Ok(trakkin::services::sync::plan(&draft.request, &[], [])),
        )
        .await
        .unwrap();
    assert!(
        store
            .findings(OWNER_ID, None, None)
            .await
            .unwrap()
            .groups
            .is_empty()
    );
    assert_eq!(
        store
            .findings(OWNER_ID, Some(run.run.id), None)
            .await
            .unwrap()
            .groups
            .len(),
        1
    );
}

#[tokio::test]
async fn finished_reviews_leave_the_queue_but_stay_in_activity() {
    let harness = Harness::scanned().await;
    let activity = ActivityStore::new(harness.database.pool());
    let policy = harness
        .save(PolicyDraft {
            review: true,
            ..policy(false)
        })
        .await;
    let run = harness.plan(&policy, false).await;
    let request = async |filter| {
        activity
            .page(OWNER_ID, filter, None, None, None)
            .await
            .unwrap()
            .events
            .into_iter()
            .find(|event| event.run_id == Some(run) && event.status == "awaiting_review")
            .map(|event| event.id)
    };
    let event = request(TimelineFilter::Review).await.unwrap();
    let store = &harness.service.store;
    let detail = store.run(OWNER_ID, run).await.unwrap();
    let remaining = store
        .review(
            OWNER_ID,
            run,
            detail.run.review_token,
            Some(&[detail.writes[0].id]),
            ReviewDecision::Skip,
        )
        .await
        .unwrap();
    assert_eq!(request(TimelineFilter::Review).await, Some(event));
    let policies = store.policies(OWNER_ID).await.unwrap();
    let active = policies[0].active_run.as_ref().unwrap();
    assert_eq!(active.id, run);
    assert_eq!(active.status, RunStatus::AwaitingReview);
    store
        .review(
            OWNER_ID,
            run,
            remaining.run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert_eq!(request(TimelineFilter::Review).await, None);
    assert_eq!(request(TimelineFilter::All).await, Some(event));
}

#[tokio::test]
async fn list_removals_and_note_replacements_survive_review_and_incomplete_scans_suppress_removals()
{
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let catalog = &service.catalog.store;
    for (id, member, note) in [(SOURCE, false, "  new  "), (DESTINATION, true, "old")] {
        let target = catalog.target(id).await.unwrap();
        let mut entry = item("10", 0);
        entry.state.as_mut().unwrap().fields.extend([
            FieldValue {
                field: list(id),
                value: Some(ItemValue::Flag(member)),
                changed_at: None,
            },
            FieldValue {
                field: Field::Note,
                value: Some(ItemValue::Text(note.into())),
                changed_at: None,
            },
        ]);
        catalog.record(&target, &entry).await.unwrap();
    }

    let mut draft = policy(true);
    draft.request.memberships = vec![MembershipRoute {
        source: SOURCE,
        source_list: "planned".into(),
        destination: DESTINATION,
        destination_list: "weekend".into(),
        mirror: true,
    }];
    draft.request.selections = vec![Selected {
        data: Selection::Notes,
        resolver: Resolver::Unanimous,
    }];
    let policy = harness.save(draft).await;
    let id = harness.plan(&policy, false).await;
    let detail = service.store.run(OWNER_ID, id).await.unwrap();
    assert_eq!(detail.run.status, RunStatus::AwaitingReview);
    assert_eq!(detail.impact.pending, 1);
    assert_eq!(detail.impact.list_removals, 1);
    assert_eq!(detail.impact.completion_changes, 0);
    assert_eq!(detail.impact.note_changes, 1);
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());

    sqlx::query("UPDATE catalog_scans SET status = 'partial' WHERE source_id = $1")
        .bind(SOURCE)
        .execute(&harness.database.pool())
        .await
        .unwrap();
    let preview = service
        .preview_request(OWNER_ID, &policy.draft.request)
        .await
        .unwrap();
    assert_eq!(preview.writes.len(), 1);
    assert_eq!(
        preview.writes[0].fields,
        [FieldValue {
            field: Field::Note,
            value: Some(ItemValue::Text("  new  ".into())),
            changed_at: None
        }]
    );
}

#[tokio::test]
async fn review_prefers_destination_artwork_and_falls_back_to_the_contributing_library() {
    let harness = Harness::scanned().await;
    let catalog = &harness.service.catalog.store;
    let source = catalog.target(SOURCE).await.unwrap();
    let destination = catalog.target(DESTINATION).await.unwrap();
    let mut series = item("100", 0);
    series.artwork.portrait = Some("poster".into());
    catalog.record(&source, &series).await.unwrap();
    let mut episode = item("10", 5);
    episode.parent = Some(series.key.clone());
    catalog.record(&source, &episode).await.unwrap();

    let policy = harness.save(policy(false)).await;
    let run = harness.plan(&policy, true).await;
    let reviewed = async || {
        harness
            .service
            .store
            .run(OWNER_ID, run)
            .await
            .unwrap()
            .writes
            .into_iter()
            .find(|write| write.document.item_key == episode.key)
            .unwrap()
    };
    let change = reviewed().await;
    assert_eq!(change.artwork_source_id, SOURCE);
    assert_eq!(change.artwork_item_key, series.key);
    assert_eq!(change.artwork, series.artwork);

    let mut local = item("10", 0);
    local.artwork.portrait = Some("local".into());
    catalog.record(&destination, &local).await.unwrap();
    let change = reviewed().await;
    assert_eq!(change.artwork_source_id, DESTINATION);
    assert_eq!(change.artwork_item_key, local.key);
    assert_eq!(change.artwork, local.artwork);
}

#[tokio::test]
async fn approving_a_preview_replaces_the_automatic_run_that_followed_it() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let mut draft = policy(true);
    draft.review = true;
    let saved = harness.save(draft).await;
    let preview = harness.plan(&saved, true).await;
    let automatic = harness.plan(&saved, false).await;
    let status = async |run| service.store.run(OWNER_ID, run).await.unwrap().run.status;
    assert_eq!(status(automatic).await, RunStatus::AwaitingReview);
    let approve = async |run| {
        let token = service.store.run(OWNER_ID, run).await.unwrap();
        let token = token.run.review_token;
        let decision = ReviewDecision::Approve;
        service
            .store
            .review(OWNER_ID, run, token, None, decision)
            .await
    };
    approve(preview).await.unwrap();
    assert_eq!(status(preview).await, RunStatus::Applying);
    assert_eq!(status(automatic).await, RunStatus::Cancelled);

    let harness = Harness::scanned().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    let preview = harness.plan(&saved, true).await;
    let sending = harness.plan(&saved, false).await;
    let token = service.store.run(OWNER_ID, preview).await.unwrap();
    let token = token.run.review_token;
    let refused = service
        .store
        .review(OWNER_ID, preview, token, None, ReviewDecision::Approve)
        .await;
    assert!(refused.is_err());
    let status = async |run| service.store.run(OWNER_ID, run).await.unwrap().run.status;
    assert_eq!(status(preview).await, RunStatus::Previewed);
    assert_eq!(status(sending).await, RunStatus::Applying);
}

#[tokio::test]
async fn review_groups_children_by_library_and_parent_across_pages() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let catalog = &service.catalog.store;
    let target = catalog.target(DESTINATION).await.unwrap();
    let mut series = item("300", 0);
    series.artwork.portrait = Some("poster".into());
    catalog.record(&target, &series).await.unwrap();
    for key in ["100", "200"] {
        let mut parent = item(key, 0);
        parent.parent = Some(series.key.clone());
        parent.title = "Shared title".into();
        catalog.record(&target, &parent).await.unwrap();
    }
    for n in 10..40 {
        let mut child = item(&n.to_string(), 0);
        child.parent = Some(if n == 39 { "200" } else { "100" }.into());
        child.order = vec![40 - n];
        catalog.record(&target, &child).await.unwrap();
    }

    let store = &service.store;
    let saved = harness.save(policy(false)).await;
    let run = service
        .start(OWNER_ID, saved.id, true)
        .await
        .unwrap()
        .run
        .id;
    let claim = store.claim_plan().await.unwrap().unwrap();
    let mut plan = service
        .preview_request(OWNER_ID, &saved.draft.request)
        .await
        .unwrap();
    let example = plan.writes.pop().unwrap();
    plan.writes = (10..=40)
        .map(|n| {
            let mut write = example.clone();
            write.item_key = n.to_string();
            write
        })
        .collect();
    store.finish_plan(&claim, Ok(plan)).await.unwrap();
    let detail = store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(detail.impact.pending, 31);
    assert_eq!(detail.writes.len(), 1);
    assert_eq!(detail.writes[0].document.item_key, "40");
    assert_eq!(detail.groups.len(), 2);
    assert_eq!(detail.groups[0].pending, 29);
    assert_eq!(detail.groups[0].artwork_item_key, series.key);
    assert_eq!(detail.groups[0].artwork, series.artwork);

    let group = Some((DESTINATION, "100"));
    let first = store.run_writes(OWNER_ID, run, None, group).await.unwrap();
    let second = store
        .run_writes(OWNER_ID, run, first.next_cursor, group)
        .await
        .unwrap();
    let keys = first
        .writes
        .iter()
        .chain(&second.writes)
        .map(|write| write.document.item_key.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        (10..=38).rev().map(|n| n.to_string()).collect::<Vec<_>>()
    );
    assert!(second.next_cursor.is_none());
    assert!(
        store
            .run_writes(OWNER_ID, run, None, Some((SOURCE, "100")))
            .await
            .unwrap()
            .writes
            .is_empty()
    );
}

#[tokio::test]
async fn review_impact_counts_unseen_pages_and_excludes_decided_writes() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    let run = service
        .start(OWNER_ID, saved.id, true)
        .await
        .unwrap()
        .run
        .id;
    let store = &service.store;
    let claim = store.claim_plan().await.unwrap().unwrap();
    let mut plan = service
        .preview_request(OWNER_ID, &saved.draft.request)
        .await
        .unwrap();
    let mut example = plan.writes.pop().unwrap();
    example.fields.extend(
        [
            (Field::Rating, None),
            (Field::Completed, Some(ItemValue::Flag(true))),
        ]
        .map(|(field, value)| FieldValue {
            field,
            value,
            changed_at: None,
        }),
    );
    example
        .effects
        .channels
        .extend([Selection::History, Selection::Rating]);
    plan.writes = (0..30)
        .map(|n| {
            let mut write = example.clone();
            write.item_key = n.to_string();
            write
        })
        .collect();
    store.finish_plan(&claim, Ok(plan)).await.unwrap();
    let first = store.run(OWNER_ID, run).await.unwrap();
    assert!(first.next_write_cursor.is_some());
    assert!(first.writes.len() < 30);
    assert_eq!(first.impact.pending, 30);
    assert_eq!(first.impact.rating_changes, 30);
    assert_eq!(first.impact.clearances, 30);
    assert_eq!(first.impact.undated, 30);
    assert_eq!(first.impact.history, 0);
    let remaining = store
        .review(
            OWNER_ID,
            run,
            first.run.review_token,
            Some(&[first.writes[0].id]),
            ReviewDecision::Skip,
        )
        .await
        .unwrap();
    assert_eq!(remaining.impact.pending, 29);
    assert_eq!(remaining.impact.undated, 29);
    let next = store
        .run_writes(OWNER_ID, run, first.next_write_cursor, None)
        .await
        .unwrap();
    assert!(next.next_cursor.is_none());
    let pending = first
        .writes
        .iter()
        .skip(1)
        .chain(&next.writes)
        .map(|write| write.id)
        .collect::<Vec<_>>();
    let done = store
        .review(
            OWNER_ID,
            run,
            remaining.run.review_token,
            Some(&pending),
            ReviewDecision::Skip,
        )
        .await
        .unwrap();
    assert_eq!(done.impact.pending, 0);
    assert_eq!(done.impact.clearances, 0);
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn expanded_effects_require_review_even_without_a_competing_policy() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    *harness.gateway.drift.lock().unwrap() = true;
    let run_id = harness.plan(&saved, false).await;
    assert!(!service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run_id).await.unwrap();
    assert_eq!(result.impact.pending, 4);
    assert_eq!(result.impact.status_changes, 4);
    assert!(result.run.finding_count > 0);
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}
