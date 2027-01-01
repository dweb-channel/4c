use super::*;

fn fixture() -> (tempfile::TempDir, Store) {
    let temp = tempfile::tempdir().expect("temporary home");
    let store = Store::new(temp.path());
    (temp, store)
}

fn im_input(message_id: &str, group_id: &str) -> ImInput {
    ImInput {
        platform: "dingtalk".into(),
        robot_code: "robot".into(),
        chat_id: "cid_direct".into(),
        message_id: message_id.into(),
        sender_id: "staff_owner".into(),
        sender_name: "Owner".into(),
        group_id: group_id.into(),
        text: "hello".into(),
        has_attachments: false,
        attachments: Vec::new(),
        attachments_failed: 0,
    }
}

fn im_outcome(text: &str) -> Outcome {
    Outcome {
        generation: "gen".into(),
        turn_id: "turn".into(),
        status: "completed".into(),
        text: text.into(),
        error: String::new(),
    }
}

#[test]
fn im_input_is_registered_once_per_robot_delivery_even_across_groups() {
    let (_temp, store) = fixture();
    let (id, first) = store
        .register_im_input(im_input("m1", "g_a"))
        .expect("history fixture");
    assert_eq!(first, Registration::Inserted);
    // A provider redelivery and the same robot bound in another Group.
    assert_eq!(
        store
            .register_im_input(im_input("m1", "g_a"))
            .expect("history fixture")
            .0,
        id
    );
    assert_eq!(
        store
            .register_im_input(im_input("m1", "g_b"))
            .expect("history fixture")
            .0,
        id
    );
    let mut changed = im_input("m1", "g_a");
    changed.text = "different".into();
    assert!(matches!(
        store.register_im_input(changed),
        Err(Error::IdConflict)
    ));
    let work = store.im_work().expect("history fixture");
    assert_eq!(work.waiting.len(), 1);
    assert_eq!(work.waiting[0].1.group_id, "g_a");
}

#[test]
fn im_input_waits_until_claimed_then_awaits_one_delivery() {
    let (_temp, store) = fixture();
    let (id, _) = store
        .register_im_input(im_input("m1", "g_a"))
        .expect("history fixture");
    assert!(matches!(
        store.record_im_delivery(id, ImDeliveryStatus::Sent, String::new()),
        Err(Error::Invalid(_))
    ));
    assert_eq!(
        store.claim_im_input(id).expect("history fixture"),
        Registration::Inserted
    );
    assert_ne!(
        store.claim_im_input(id).expect("history fixture"),
        Registration::Inserted
    );
    let work = store.im_work().expect("history fixture");
    assert!(work.waiting.is_empty() && work.undelivered.is_empty());

    store
        .record_result(Uuid::new_v4(), vec![id], im_outcome("answer"))
        .expect("history fixture");
    let work = store.im_work().expect("history fixture");
    assert_eq!(work.undelivered.len(), 1);
    assert!(matches!(
        &work.undelivered[0].2,
        ImOutcome::Result(_, outcome) if outcome.text == "answer"
    ));

    assert_eq!(
        store
            .record_im_delivery(id, ImDeliveryStatus::Sent, String::new())
            .expect("history fixture"),
        Registration::Inserted
    );
    assert_ne!(
        store
            .record_im_delivery(id, ImDeliveryStatus::Failed, "late".into())
            .expect("history fixture"),
        Registration::Inserted
    );
    assert_eq!(store.im_work().expect("history fixture"), ImWork::default());
    let related = store
        .find_input(id)
        .expect("history fixture")
        .expect("history fixture");
    assert!(
        related
            .iter()
            .any(|r| matches!(r, Record::ImDelivery { .. }))
    );
}

#[test]
fn cancelled_im_input_is_delivered_as_not_started() {
    let (_temp, store) = fixture();
    let (id, _) = store
        .register_im_input(im_input("m1", "g_a"))
        .expect("history fixture");
    store
        .record_not_started(Uuid::new_v4(), id, StartFailure::Cancelled)
        .expect("history fixture");
    let work = store.im_work().expect("history fixture");
    assert!(work.waiting.is_empty());
    assert_eq!(
        work.undelivered[0].2,
        ImOutcome::NotStarted(StartFailure::Cancelled)
    );
}

#[test]
fn a_redelivery_with_different_downloads_keeps_the_first_record() {
    let (_temp, store) = fixture();
    let mut first = im_input("m1", "g_a");
    first.has_attachments = true;
    first.attachments_failed = 1;
    first.attachments = vec![attachment("aa")];
    let (id, _) = store
        .register_im_input(first.clone())
        .expect("history fixture");
    let mut again = first.clone();
    again.attachments_failed = 0;
    again.attachments.push(attachment("bb"));
    let (again_id, registration) = store.register_im_input(again).expect("history fixture");
    assert_eq!((again_id, registration), (id, Registration::Existing));
    let work = store.im_work().expect("history fixture");
    assert_eq!(work.waiting[0].1, first, "the first record is kept");
}

#[test]
fn im_attachments_require_the_attachment_flag_and_a_stored_path() {
    let (_temp, store) = fixture();
    let mut input = im_input("m1", "g_a");
    input.attachments = vec![attachment("aa")];
    assert!(matches!(
        store.register_im_input(input.clone()),
        Err(Error::Invalid(_))
    ));
    input.has_attachments = true;
    input.attachments[0].path = String::new();
    assert!(matches!(
        store.register_im_input(input.clone()),
        Err(Error::Invalid(_))
    ));
    input.attachments[0].path = "state/blobs/aa".into();
    assert!(store.register_im_input(input).is_ok());
}

fn attachment(sha: &str) -> cccc_contracts::chet::ImAttachment {
    cccc_contracts::chet::ImAttachment {
        kind: "image".into(),
        path: format!("state/blobs/{sha}"),
        title: "image.png".into(),
        mime_type: "image/png".into(),
        bytes: 3,
        sha256: sha.into(),
    }
}

#[test]
fn im_input_requires_text_or_attachments() {
    let (_temp, store) = fixture();
    let mut empty = im_input("m1", "g_a");
    empty.text = "  ".into();
    assert!(matches!(
        store.register_im_input(empty.clone()),
        Err(Error::Invalid(_))
    ));
    empty.has_attachments = true;
    assert!(store.register_im_input(empty).is_ok());
}

fn request(text: &str) -> TextRequest {
    TextRequest {
        text: text.into(),
        context: Some(GroupContext {
            group_id: "g_fixture".into(),
            group_title: "Fixture Group".into(),
            scope_key: None,
        }),
        ..Default::default()
    }
}

fn group_input() -> GroupInput {
    GroupInput {
        group_id: "g_fixture".into(),
        group_generation: "group-generation".into(),
        event_id: "member-reply".into(),
        reply_to: Some("chet-request".into()),
        sender: GroupInputSender::Actor {
            actor_id: "peer".into(),
            actor_generation: "actor-generation".into(),
        },
    }
}

#[test]
fn progress_only_waits_for_a_receipt_and_survives_restart() {
    let (temp, store) = fixture();
    let source = group_input();
    let (progress, _) = store
        .register_group_input_with_mode(source.clone(), true)
        .expect("progress");
    assert_eq!(
        store
            .register_group_input_with_mode(source.clone(), true)
            .expect("retry"),
        (progress, Registration::Existing)
    );
    assert!(store.claim_group_input(progress).is_err());
    assert!(store.register_group_input(source.clone()).is_err());

    let prepare = |id, inactive| {
        Store::new(temp.path())
            .prepare_progress(id, false, inactive, |source| {
                Ok(Some(serde_json::json!(source.event_id)))
            })
            .expect("progress")
    };
    let input = || {
        let id = Uuid::new_v4();
        store.register_input(id, request("next")).expect("input");
        id
    };
    let first = input();
    assert!(matches!(prepare(first, None), Progress::Ready(items) if items.len() == 1));
    let second = input();
    // A queued input still owns its prefix, but a restart without
    // evidence of admission must not consume it.
    assert!(
        matches!(prepare(second, None), Progress::Pending { input_id, .. } if input_id == first)
    );
    assert!(matches!(prepare(second, Some(first)), Progress::Ready(items) if items.len() == 1));
    store
        .register_group_input_with_mode(
            GroupInput {
                event_id: "later".into(),
                ..source
            },
            true,
        )
        .expect("later");
    store
        .record_receipt(
            Uuid::new_v4(),
            second,
            Receipt {
                generation: "gen".into(),
                turn_id: "turn".into(),
            },
        )
        .expect("accepted");
    let last = input();
    assert!(
        matches!(prepare(last, None), Progress::Ready(items) if items == [serde_json::json!("later")])
    );
    store
        .record_result(Uuid::new_v4(), vec![last], im_outcome("ok"))
        .expect("done");
    assert!(matches!(prepare(input(), None), Progress::Ready(items) if items.is_empty()));
}

#[test]
fn progress_only_keeps_overflow_and_releases_a_refused_carrier() {
    let (temp, store) = fixture();
    let home = crate::HomeLayout::from_path(temp.path()).expect("home");
    for i in 0..17 {
        let input = GroupInput {
            event_id: format!("step-{i}"),
            ..group_input()
        };
        store
            .register_group_input_with_mode(input, true)
            .expect("progress");
    }
    let prepare = |s: &Store, id| {
        let progress = s
            .prepare_progress(id, false, None, |source| {
                Ok(Some(serde_json::json!(source.event_id)))
            })
            .expect("progress");
        let Progress::Ready(items) = progress else {
            panic!("no pending input")
        };
        items
    };
    let first = Uuid::new_v4();
    store
        .register_input(first, request("first"))
        .expect("input");
    assert!(prepare(&Store::for_home(&home.for_chet("other")), first).is_empty());
    let batch = prepare(&store, first);
    assert_eq!(batch.len(), 16);
    store
        .record_not_started(Uuid::new_v4(), first, StartFailure::AssistantUnavailable)
        .expect("refusal");
    let second = Uuid::new_v4();
    store
        .register_input(second, request("retry"))
        .expect("input");
    assert_eq!(prepare(&store, second), batch);
    store
        .record_result(Uuid::new_v4(), vec![second], im_outcome("ok"))
        .expect("done");
    assert_eq!(
        prepare(&store, Uuid::new_v4()),
        [serde_json::json!("step-16")]
    );
}

#[test]
fn group_input_is_one_durable_input_per_group_generation_and_event() {
    let (temp, store) = fixture();
    let source = group_input();
    let (id, registration) = store
        .register_group_input(source.clone())
        .expect("register");
    assert!(!id.is_nil());
    assert_eq!(registration, Registration::Inserted);
    let reopened = Store::new(temp.path());
    assert_eq!(
        reopened
            .register_group_input(source.clone())
            .expect("retry"),
        (id, Registration::Existing)
    );
    let mut conflicting = source.clone();
    conflicting.sender = GroupInputSender::Actor {
        actor_id: "peer".into(),
        actor_generation: "replacement-actor".into(),
    };
    assert!(matches!(
        reopened.register_group_input(conflicting),
        Err(Error::IdConflict)
    ));
    let mut replacement = source;
    replacement.group_generation = "replacement-group".into();
    let (other, registration) = reopened
        .register_group_input(replacement)
        .expect("different Group generation");
    assert_ne!(other, id);
    assert_eq!(registration, Registration::Inserted);
    assert_eq!(reopened.page(None, 20).expect("history").records.len(), 2);
}

#[test]
fn source_unavailable_and_a_group_claim_cannot_both_be_recorded() {
    let (temp, store) = fixture();
    let text_input = Uuid::new_v4();
    store
        .register_input(text_input, request("hello"))
        .expect("text input");
    assert!(matches!(
        store.record_not_started(Uuid::new_v4(), text_input, StartFailure::SourceUnavailable),
        Err(Error::Invalid(_))
    ));
    let (claimed, _) = store.register_group_input(group_input()).expect("input");
    assert_eq!(
        store.claim_group_input(claimed).expect("claim"),
        Registration::Inserted
    );
    assert!(matches!(
        store.record_not_started(Uuid::new_v4(), claimed, StartFailure::SourceUnavailable),
        Err(Error::OutcomeConflict)
    ));
    assert_eq!(
        store
            .record_not_started(Uuid::new_v4(), claimed, StartFailure::AssistantUnavailable)
            .expect("known post-claim admission failure"),
        Registration::Inserted
    );
    let mut stopped_source = group_input();
    stopped_source.event_id = "stopped-before-claim".into();
    let (stopped, _) = store.register_group_input(stopped_source).expect("input");
    let failure_id = Uuid::new_v4();
    assert_eq!(
        store
            .record_not_started(failure_id, stopped, StartFailure::SourceUnavailable)
            .expect("source retired"),
        Registration::Inserted
    );
    assert_eq!(
        store
            .claim_group_input(stopped)
            .expect("claim after source failure"),
        Registration::Existing
    );
    assert_eq!(
        store
            .record_not_started(failure_id, stopped, StartFailure::SourceUnavailable)
            .expect("idempotent source failure"),
        Registration::Existing
    );
    for index in 0..8 {
        let mut source = group_input();
        source.event_id = format!("event-{index}");
        let (input, _) = store.register_group_input(source).expect("input");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let claim_barrier = barrier.clone();
        let claim_path = temp.path().to_owned();
        let claim = std::thread::spawn(move || {
            claim_barrier.wait();
            Store::new(claim_path).claim_group_input(input)
        });
        barrier.wait();
        let failure =
            store.record_not_started(Uuid::new_v4(), input, StartFailure::SourceUnavailable);
        let claim = claim.join().expect("claim thread");
        assert!(
            matches!(
                (claim, failure),
                (Ok(Registration::Inserted), Err(Error::OutcomeConflict))
                    | (Ok(Registration::Existing), Ok(Registration::Inserted))
            ),
            "either the claim or the pre-claim failure wins, never both"
        );
        let facts = store.find_input(input).expect("history").expect("input");
        let claims = facts
            .iter()
            .filter(|fact| matches!(fact, Record::GroupDispatch { .. }))
            .count();
        let failures = facts
            .iter()
            .filter(|fact| matches!(fact, Record::NotStarted { .. }))
            .count();
        assert_eq!(claims + failures, 1);
    }
}

#[test]
fn group_input_validates_source_identity_before_recording_current_and_legacy_sources() {
    let (_temp, store) = fixture();
    for source in [
        GroupInput {
            group_generation: "".into(),
            ..group_input()
        },
        GroupInput {
            sender: GroupInputSender::Actor {
                actor_id: "peer".into(),
                actor_generation: "legacy:".into(),
            },
            ..group_input()
        },
        GroupInput {
            event_id: "chet-request".into(),
            ..group_input()
        },
        GroupInput {
            sender: GroupInputSender::Actor {
                actor_id: " peer ".into(),
                actor_generation: "actor-generation".into(),
            },
            ..group_input()
        },
    ] {
        assert!(matches!(
            store.register_group_input(source),
            Err(Error::Invalid(_))
        ));
    }
    assert!(
        store
            .page(None, 20)
            .expect("empty history")
            .records
            .is_empty()
    );
    let member = GroupInput {
        reply_to: None,
        ..group_input()
    };
    let (member_id, status) = store.register_group_input(member).expect("member input");
    assert_eq!(status, Registration::Inserted);
    let user = GroupInput {
        event_id: "user-message".into(),
        sender: GroupInputSender::User,
        reply_to: None,
        ..group_input()
    };
    let (user_id, status) = store.register_group_input(user).expect("user input");
    assert_eq!(status, Registration::Inserted);
    assert_ne!(member_id, user_id);
    assert_eq!(store.page(None, 20).expect("history").records.len(), 2);
    let source = GroupInput {
        group_generation: "legacy:2026-10-01T00:00:00Z".into(),
        sender: GroupInputSender::Actor {
            actor_id: "peer".into(),
            actor_generation: "legacy:2026-10-02T00:00:00Z".into(),
        },
        ..group_input()
    };
    let (_, status) = store.register_group_input(source).expect("legacy source");
    assert_eq!(status, Registration::Inserted);
    assert_eq!(
        store
            .page(None, 20)
            .expect("three accepted inputs")
            .records
            .len(),
        3
    );
}

#[test]
fn concurrent_group_input_registration_and_dispatch_each_have_one_owner() {
    let (temp, store) = fixture();
    let home = temp.path().to_path_buf();
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let home = home.clone();
            std::thread::spawn(move || Store::new(home).register_group_input(group_input()))
        })
        .collect();
    let results: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().expect("worker").expect("registration"))
        .collect();
    assert!(results.iter().all(|(id, _)| *id == results[0].0));
    assert_eq!(
        results
            .iter()
            .filter(|(_, status)| *status == Registration::Inserted)
            .count(),
        1
    );
    assert_eq!(store.page(None, 20).expect("history").records.len(), 1);
    let input_id = results[0].0;
    let threads = (0..8)
        .map(|_| {
            let home = temp.path().to_path_buf();
            std::thread::spawn(move || Store::new(home).claim_group_input(input_id).expect("claim"))
        })
        .collect::<Vec<_>>();
    let results = threads
        .into_iter()
        .map(|thread| thread.join().expect("thread"))
        .collect::<Vec<_>>();
    assert_eq!(
        results
            .iter()
            .filter(|value| **value == Registration::Inserted)
            .count(),
        1
    );
    assert_eq!(
        Store::new(temp.path())
            .claim_group_input(input_id)
            .expect("restart"),
        Registration::Existing
    );
    let facts = store.find_input(input_id).expect("find").expect("input");
    assert_eq!(
        facts
            .iter()
            .filter(|item| matches!(item, Record::GroupDispatch { .. }))
            .count(),
        1
    );
    assert!(matches!(
        store.claim_group_input(Uuid::new_v4()),
        Err(Error::UnknownInput)
    ));
}

#[test]
fn unknown_write_cannot_be_retried_as_new_work() {
    let (_temp, store) = fixture();
    let id = Uuid::new_v4();
    let input = request("one operation");
    let first = store.register_input_with(id, input.clone(), |file, bytes| {
        file.write_all(bytes)?;
        Err(io::Error::other("injected lost write acknowledgement"))
    });
    assert!(matches!(first, Err(Error::Unknown(_))));
    assert_eq!(
        store.register_input(id, input).expect("retry"),
        Registration::Existing
    );
    assert_eq!(store.page(None, 20).expect("history").records.len(), 1);
}

#[test]
fn interrupted_tail_leaves_history_readable_and_is_repaired_on_next_write() {
    let (_temp, store) = fixture();
    let prior = Uuid::new_v4();
    store
        .register_input(prior, request("prior"))
        .expect("prior");
    let head = store.page(None, 10).expect("page").head;
    OpenOptions::new()
        .append(true)
        .open(store.journal())
        .expect("journal")
        .write_all(b"{\"kind\":\"result\",\"incomplete\"")
        .expect("interrupted write");
    let damaged = fs::read(store.journal()).expect("damaged");
    assert_eq!(
        store.page(None, 10).expect("page after interruption").head,
        head
    );
    assert_eq!(store.after(0, 10).expect("updates").records.len(), 1);
    assert_eq!(
        store.find_input(prior).expect("find").expect("prior").len(),
        1
    );
    assert_eq!(
        fs::read(store.journal()).expect("read is nonmutating"),
        damaged
    );
    assert!(matches!(
        store.page(Some(head - 1), 10),
        Err(Error::Invalid(_))
    ));
    let next = Uuid::new_v4();
    store
        .register_input(next, request("next"))
        .expect("recover and append");
    assert_eq!(
        store
            .after(head, 10)
            .expect("updates after repair")
            .records
            .len(),
        1
    );
    let prior_facts = store.find_input(prior).expect("find").expect("prior");
    assert_eq!(prior_facts.len(), 1, "no result may be fabricated");
}

#[test]
fn initialization_recovers_only_its_own_incomplete_header_and_marker() {
    for (journal, marker_bytes) in [
        (&HEADER[..0], &INITIALIZED[..0]),
        (&HEADER[..5], &INITIALIZED[..0]),
        (HEADER, &INITIALIZED[..5]),
    ] {
        let (_temp, store) = fixture();
        fs::create_dir_all(&store.root).expect("root");
        fs::write(store.journal(), journal).expect("journal prefix");
        fs::write(store.lock_path(), marker_bytes).expect("marker prefix");
        assert!(
            store
                .page(None, 10)
                .expect("read incomplete init")
                .records
                .is_empty()
        );
        store
            .register_input(Uuid::new_v4(), request("initial"))
            .expect("recover init");
        assert_eq!(store.page(None, 10).expect("history").records.len(), 1);
    }
    let (_temp, store) = fixture();
    fs::create_dir_all(&store.root).expect("root");
    fs::write(store.journal(), b"not the header").expect("invalid");
    fs::write(store.lock_path(), b"CCCC_").expect("marker prefix");
    assert!(matches!(
        store.register_input(Uuid::new_v4(), request("x")),
        Err(Error::Corrupt)
    ));
    assert_eq!(
        fs::read(store.journal()).expect("preserved"),
        b"not the header"
    );
}

#[test]
fn interrupted_suffix_does_not_hide_corrupt_complete_records() {
    let (_temp, store) = fixture();
    store
        .register_input(Uuid::new_v4(), request("prior"))
        .expect("prior");
    let mut file = OpenOptions::new()
        .append(true)
        .open(store.journal())
        .expect("journal");
    file.write_all(b"not-json\n{\"partial\"").expect("damage");
    let before = fs::read(store.journal()).expect("before");
    assert!(matches!(store.page(None, 10), Err(Error::Corrupt)));
    assert!(matches!(
        store.register_input(Uuid::new_v4(), request("new")),
        Err(Error::Corrupt)
    ));
    assert_eq!(fs::read(store.journal()).expect("preserved"), before);
}

#[test]
fn empty_history_survives_concurrent_identical_writes_and_rejects_conflicting_retries() {
    let (temp, store) = fixture();
    let page = store.page(None, 20).expect("empty history");
    assert!(page.records.is_empty());
    assert!(page.before.is_none());
    assert_eq!(page.head, 0);
    assert_eq!(store.after(page.head, 20).expect("empty updates").next, 0);
    assert!(!temp.path().join("state/chet").exists());
    let id = Uuid::new_v4();
    let home = temp.path().to_path_buf();
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let home = home.clone();
            std::thread::spawn(move || {
                Store::new(home).register_input(id, request("one operation"))
            })
        })
        .collect();
    let results: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().expect("worker").expect("registration"))
        .collect();
    assert_eq!(
        results
            .iter()
            .filter(|result| **result == Registration::Inserted)
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| **result == Registration::Existing)
            .count(),
        3
    );
    let mut input = request("one operation");
    assert_eq!(
        store
            .register_input(id, input.clone())
            .expect("retry after all writers"),
        Registration::Existing
    );
    assert!(matches!(
        store.register_input(id, request("different")),
        Err(Error::IdConflict)
    ));
    input.context.as_mut().expect("context").scope_key = Some("other".into());
    assert!(matches!(
        store.register_input(id, input),
        Err(Error::IdConflict)
    ));
    assert_eq!(store.page(None, 20).expect("history").records.len(), 1);
}

#[test]
fn runtime_receipt_is_correlated_and_not_a_completion() {
    let (_temp, store) = fixture();
    let input = Uuid::new_v4();
    let receipt_id = Uuid::new_v4();
    let receipt = Receipt {
        generation: "fixture".into(),
        turn_id: "turn".into(),
    };
    assert!(matches!(
        store.record_receipt(receipt_id, input, receipt.clone()),
        Err(Error::UnknownInput)
    ));
    store
        .register_input(input, request("question"))
        .expect("input");
    assert_eq!(
        store
            .record_receipt(receipt_id, input, receipt.clone())
            .expect("receipt"),
        Registration::Inserted
    );
    assert_eq!(
        store
            .record_receipt(receipt_id, input, receipt.clone())
            .expect("retry"),
        Registration::Existing
    );
    assert!(matches!(
        store.record_receipt(Uuid::new_v4(), input, receipt),
        Err(Error::ReceiptConflict)
    ));
    let records = store.page(None, 20).expect("history").records;
    assert_eq!(records.len(), 2);
    assert!(matches!(records.last(), Some(Record::Receipt { input_id, .. }) if *input_id == input));
    assert!(
        !records
            .iter()
            .any(|record| matches!(record, Record::Result { .. }))
    );
}

#[test]
fn results_and_transcripts_are_distinct_durable_facts() {
    let (_temp, store) = fixture();
    let input = Uuid::new_v4();
    let result = Uuid::new_v4();
    let outcome = Outcome {
        generation: "fixture".into(),
        turn_id: "turn".into(),
        status: "completed".into(),
        text: "answer".into(),
        error: String::new(),
    };
    assert!(matches!(
        store.record_result(result, vec![input], outcome.clone()),
        Err(Error::UnknownInput)
    ));
    store
        .register_input(input, request("question"))
        .expect("input");
    assert!(matches!(
        store.record_result(input, vec![input], outcome.clone()),
        Err(Error::IdConflict)
    ));
    assert_eq!(
        store
            .record_result(result, vec![input], outcome.clone())
            .expect("result"),
        Registration::Inserted
    );
    assert_eq!(
        store
            .record_result(result, vec![input], outcome.clone())
            .expect("result retry"),
        Registration::Existing
    );
    assert!(matches!(
        store.record_result(Uuid::new_v4(), vec![input], outcome),
        Err(Error::OutcomeConflict)
    ));
    let transcript = Transcript {
        call_id: "call".into(),
        turn_id: "speech".into(),
        seq: 1,
        role: TranscriptRole::User,
        text: "partial".into(),
        final_update: false,
        complete: false,
    };
    store
        .record_transcript(Uuid::new_v4(), transcript.clone())
        .expect("partial transcript");
    let page = store.page(None, 20).expect("history");
    assert_eq!(page.records.len(), 3);
    assert!(
        matches!(page.records.last(), Some(Record::Transcript { transcript: saved, .. }) if saved == &transcript && !saved.complete)
    );
}

#[test]
fn voice_request_is_distinct_from_spoken_text_and_accepts_runtime_facts() {
    let (_temp, store) = fixture();
    let id = Uuid::new_v4();
    let delegation = VoiceDelegation {
        call_id: "call".into(),
        delegation_id: "provider-id".into(),
        text: "inspect the project".into(),
    };
    assert_eq!(
        store
            .record_voice_delegation(id, delegation.clone())
            .expect("request"),
        Registration::Inserted
    );
    assert_eq!(
        store
            .record_voice_delegation(id, delegation)
            .expect("retry"),
        Registration::Existing
    );
    store
        .record_receipt(
            Uuid::new_v4(),
            id,
            Receipt {
                generation: "g".into(),
                turn_id: "t".into(),
            },
        )
        .expect("receipt");
    store
        .record_result(
            Uuid::new_v4(),
            vec![id],
            Outcome {
                generation: "g".into(),
                turn_id: "t".into(),
                status: "completed".into(),
                text: "result".into(),
                error: String::new(),
            },
        )
        .expect("result");
    let facts = store.find_input(id).expect("lookup").expect("request");
    assert!(matches!(
        facts.first(),
        Some(Record::VoiceDelegation { .. })
    ));
    assert!(matches!(facts.last(), Some(Record::Result { .. })));
}

#[test]
fn transcript_retains_in_call_order_and_marks_incomplete_observations() {
    let (_temp, store) = fixture();
    let record = Transcript {
        call_id: "call".into(),
        turn_id: "turn-a".into(),
        seq: 2,
        role: TranscriptRole::User,
        text: "observed only".into(),
        final_update: false,
        complete: false,
    };
    let id = Uuid::new_v4();
    assert_eq!(
        store
            .record_transcript(id, record.clone())
            .expect("incomplete"),
        Registration::Inserted
    );
    assert_eq!(
        store
            .record_transcript(id, record.clone())
            .expect("same receipt"),
        Registration::Existing
    );
    let mut collision = record.clone();
    collision.turn_id = "turn-b".into();
    assert!(matches!(
        store.record_transcript(Uuid::new_v4(), collision),
        Err(Error::IdConflict)
    ));
    let mut wrong = record;
    wrong.complete = true;
    assert!(matches!(
        store.record_transcript(Uuid::new_v4(), wrong),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn try_group_input_states_tracks_stages_and_reuses_cache_under_exclusive_writer_lock() {
    let (_temp, store) = fixture();
    // Empty uninitialized home returns empty states.
    assert!(
        store
            .try_group_input_states()
            .expect("empty")
            .by_source
            .is_empty()
    );

    let waiting_input = GroupInput {
        group_id: "g_1".into(),
        group_generation: "gen_1".into(),
        event_id: "ev_wait".into(),
        sender: GroupInputSender::Actor {
            actor_id: "peer".into(),
            actor_generation: "actor_gen_1".into(),
        },
        reply_to: None,
    };
    let (wait_id, _) = store
        .register_group_input(waiting_input.clone())
        .expect("register waiting");

    let dispatched_input = GroupInput {
        event_id: "ev_disp".into(),
        ..waiting_input.clone()
    };
    let (disp_id, _) = store
        .register_group_input(dispatched_input.clone())
        .expect("register dispatched");
    store.claim_group_input(disp_id).expect("claim");

    let done_input = GroupInput {
        event_id: "ev_done".into(),
        ..waiting_input.clone()
    };
    let (done_id, _) = store
        .register_group_input(done_input.clone())
        .expect("register done");
    store.claim_group_input(done_id).expect("claim done");
    store
        .record_result(
            Uuid::new_v4(),
            vec![done_id],
            Outcome {
                generation: "g".into(),
                turn_id: "t".into(),
                status: "completed".into(),
                text: "left for user".into(),
                error: String::new(),
            },
        )
        .expect("result");

    let states = store.try_group_input_states().expect("projected");
    assert_eq!(
        states
            .by_source
            .get(&("g_1".into(), "gen_1".into(), "ev_wait".into())),
        Some(&GroupInputFact {
            input_id: wait_id,
            sender_actor_generation: Some("actor_gen_1".into()),
            stage: GroupInputStage::Waiting,
        })
    );
    assert_eq!(
        states
            .by_source
            .get(&("g_1".into(), "gen_1".into(), "ev_disp".into()))
            .map(|fact| fact.stage),
        Some(GroupInputStage::Dispatched)
    );
    assert_eq!(
        states
            .by_source
            .get(&("g_1".into(), "gen_1".into(), "ev_done".into()))
            .map(|fact| fact.stage),
        Some(GroupInputStage::Terminal)
    );

    // While a concurrent writer holds the exclusive lock, try_group_input_states
    // never blocks and reuses the last confirmed cache entry for this Home.
    let lock = store.writer().expect("acquire exclusive writer lock");
    let reused = store
        .try_group_input_states()
        .expect("reuse cache while lock is contended");
    assert!(Arc::ptr_eq(&states, &reused));
    drop(lock);

    // On a fresh Home with no cached result yet, a contended lock returns an error
    // so the caller reports unknown instead of blocking.
    let (_temp2, cold_store) = fixture();
    cold_store
        .register_group_input(waiting_input)
        .expect("seed cold store");
    let cold_lock = cold_store.writer().expect("lock cold store");
    assert!(cold_store.try_group_input_states().is_err());
    drop(cold_lock);
}

#[test]
fn try_group_input_states_rejects_dual_file_and_semantic_corruption() {
    let (_temp, store) = fixture();
    let input = GroupInput {
        group_id: "g_1".into(),
        group_generation: "gen_1".into(),
        event_id: "ev_1".into(),
        sender: GroupInputSender::User,
        reply_to: None,
    };
    let (_id, _) = store.register_group_input(input.clone()).expect("register");
    assert_eq!(
        store
            .try_group_input_states()
            .expect("warm")
            .by_source
            .len(),
        1
    );

    // Appending a record referencing an unknown input ID invalidates the cache and fails Corrupt.
    let bogus = Record::NotStarted {
        id: Uuid::new_v4(),
        created_at: cccc_contracts::utc_now(),
        input_id: Uuid::new_v4(),
        reason: StartFailure::Cancelled,
    };
    let mut line = serde_json::to_vec(&bogus).expect("encode");
    line.push(b'\n');
    let mut file = OpenOptions::new()
        .append(true)
        .open(store.journal())
        .expect("open journal");
    file.write_all(&line).expect("append bogus");
    file.sync_all().expect("sync");
    assert!(matches!(
        store.try_group_input_states(),
        Err(Error::Corrupt)
    ));

    // Removing lock while journal exists is dual-file corruption, never an empty history.
    let (_temp2, store2) = fixture();
    store2.register_group_input(input).expect("register2");
    fs::remove_file(store2.lock_path()).expect("remove lock");
    assert!(matches!(store2.page(None, 20), Err(Error::Corrupt)));
    assert!(matches!(
        store2.try_group_input_states(),
        Err(Error::Corrupt)
    ));
    assert!(!store2.lock_path().exists());
}

#[test]
fn first_write_between_open_and_lookup_is_readable() {
    let (_temp, store) = fixture();
    let opened = File::open(store.lock_path());
    assert!(
        opened
            .as_ref()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    );
    let id = Uuid::new_v4();
    store.register_input(id, request("first")).expect("write");

    let (_lock, mut file) = store
        .finish_reader_open(opened, false)
        .expect("read after first write")
        .expect("initialized history");
    let end = complete_end(&mut file).expect("end");
    let (start, record) = read_previous(&mut file, HEADER.len() as u64, end).expect("input");
    assert_eq!(start, HEADER.len() as u64);
    assert_eq!(record.id(), id);
}

#[test]
fn first_writer_between_open_and_lookup_preserves_nonblocking_reads() {
    let (_temp, store) = fixture();
    let opened = File::open(store.lock_path());
    let writer = store.writer().expect("create and lock");
    assert!(matches!(
        store.finish_reader_open(opened, true),
        Err(Error::Rejected(error)) if is_lock_contended(&error)
    ));
    drop(writer);
    assert!(store.reader().expect("uninitialized history").is_none());
    assert!(!store.journal().exists());
}

#[test]
fn text_request_keeps_legacy_history_readable_and_omits_empty_new_fields() {
    let (_temp, store) = fixture();
    let legacy_id = Uuid::new_v4();
    // Write a record in the exact pre-T1219 shape without `groups` or `attachments`.
    let legacy_line = format!(
        "{{\"kind\":\"input\",\"id\":\"{legacy_id}\",\"created_at\":\"2026-01-01T00:00:00Z\",\"request\":{{\"text\":\"legacy text\",\"context\":null}}}}\n"
    );
    let mut lock = store.writer().expect("writer");
    store.initialize(&mut lock).expect("init");
    let mut file = OpenOptions::new()
        .append(true)
        .open(store.journal())
        .expect("open journal");
    file.write_all(legacy_line.as_bytes()).expect("write");
    drop(file);
    drop(lock);

    let found = store
        .find_input(legacy_id)
        .expect("find")
        .expect("legacy record");
    match &found[0] {
        Record::Input { request, .. } => {
            assert_eq!(request.text, "legacy text");
            assert!(request.groups.is_empty());
            assert!(request.attachments.is_empty());
            assert!(request.reply_to.is_none() && request.quote.is_none());
        }
        other => panic!("unexpected record: {other:?}"),
    }

    // Plain request omits empty `groups` and `attachments` on wire/disk.
    let serialized = serde_json::to_value(TextRequest {
        text: "plain".into(),
        ..Default::default()
    })
    .expect("serialize");
    let obj = serialized.as_object().expect("object");
    assert!(!obj.contains_key("groups"));
    assert!(!obj.contains_key("attachments"));
    assert!(!obj.contains_key("reply_to"));
    assert!(!obj.contains_key("quote"));

    let reply = TextRequest {
        reply_to: Some(legacy_id),
        ..request("follow up")
    };
    let (_, quote) = store
        .register_input_with_quote(Uuid::new_v4(), reply)
        .expect("quote legacy input");
    assert_eq!(quote.expect("user quote").text, "legacy text");
}

#[test]
fn chet_quote_is_bounded_nonrecursive_and_reconciles_an_uncertain_write() {
    let (home, store) = fixture();
    let source = Uuid::new_v4();
    store
        .register_input(source, request(&"中🦀".repeat(300)))
        .expect("source");
    let reply = Uuid::new_v4();
    let submitted = TextRequest {
        reply_to: Some(source),
        ..request("second message")
    };
    let lost = store.register_input_with(reply, submitted.clone(), |file, bytes| {
        file.write_all(bytes)?;
        Err(io::Error::other("lost confirmation"))
    });
    assert!(matches!(lost, Err(Error::Unknown(_))));

    let reopened = Store::new(home.path());
    let retry = reopened
        .register_input_for_dispatch(reply, submitted)
        .expect("retry");
    assert_eq!(retry.status, Registration::Existing);
    assert!(retry.model_quote.is_none());
    let quote = retry.quote.expect("persisted excerpt");
    assert_eq!(quote.role, TranscriptRole::User);
    assert_eq!(quote.text, format!("{}中…", "中🦀".repeat(255)));
    let without_reply = request("second message");
    assert!(matches!(
        reopened.register_input(reply, without_reply),
        Err(Error::IdConflict)
    ));
    let next = TextRequest {
        reply_to: Some(reply),
        ..request("third")
    };
    let (_, quote) = reopened
        .register_input_with_quote(Uuid::new_v4(), next)
        .expect("next");
    assert_eq!(quote.expect("no nested quote").text, "second message");
    assert_eq!(reopened.page(None, 10).expect("page").records.len(), 3);
}

#[test]
fn chet_quote_caps_model_text_at_utf8_boundaries_without_changing_the_preview() {
    let (_temp, store) = fixture();
    let original = Uuid::new_v4();
    let exact = "🦀".repeat(4096);
    store
        .register_input(original, request(&exact))
        .expect("exactly 16 KiB");
    let result = Uuid::new_v4();
    let long = format!("{}end of source", "中文🦀".repeat(1800));
    store
        .record_result(result, vec![original], im_outcome(&long))
        .expect("long answer");
    for id in [original, result] {
        let input = TextRequest {
            reply_to: Some(id),
            ..request("follow up")
        };
        let first = store
            .register_input_for_dispatch(Uuid::new_v4(), input.clone())
            .expect("first");
        let preview = first.quote.expect("excerpt");
        assert_eq!(preview.text.chars().count(), 512);
        assert!(preview.text.ends_with('…'));
        let model = first.model_quote.expect("model body");
        assert_eq!(model.role, preview.role);
        if id == original {
            assert_eq!(model.text, exact);
        } else {
            let prefix = model
                .text
                .strip_suffix("\n[Quoted message truncated at 16 KiB]")
                .expect("explicit truncation");
            assert!(long.starts_with(prefix));
            assert!((16 * 1024 - 3..=16 * 1024).contains(&model.text.len()));
        }
        // A deliberate resend has a new ID and receives the same original.
        let resend = store
            .register_input_for_dispatch(Uuid::new_v4(), input)
            .expect("resend");
        assert_eq!(resend.model_quote.as_ref(), Some(&model));
        assert_eq!(resend.quote.as_ref(), Some(&preview));
    }
}

#[test]
fn chet_quote_refuses_hidden_prompts_partial_outcomes_and_nonmessage_facts() {
    let (_temp, store) = fixture();
    let mut invalid = vec![Uuid::nil(), Uuid::new_v4()];
    for own in [OwnInput::FirstRun, OwnInput::MemoryUpkeep] {
        let id = own.new_id();
        store
            .register_input(id, request("internal task"))
            .expect("host input");
        invalid.push(id);
    }
    invalid.push(store.register_group_input(group_input()).expect("group").0);
    invalid.push(
        store
            .register_im_input(im_input("source", "g_a"))
            .expect("im")
            .0,
    );
    for (status, text) in [
        ("in_progress", "partial"),
        ("cancelled", "partial"),
        ("failed", "partial"),
        ("completed", "  "),
    ] {
        let input = Uuid::new_v4();
        let result = Uuid::new_v4();
        store
            .register_input(input, request("start"))
            .expect("start");
        store
            .record_result(
                result,
                vec![input],
                Outcome {
                    status: status.into(),
                    ..im_outcome(text)
                },
            )
            .expect("terminal");
        invalid.push(result);
    }
    let before = store.page(None, 50).expect("before").head;
    let id = Uuid::new_v4();
    invalid.push(id);
    for target in invalid {
        let reply = TextRequest {
            reply_to: Some(target),
            ..request("ask")
        };
        assert!(matches!(
            store.register_input(id, reply),
            Err(Error::Invalid(_))
        ));
    }
    assert_eq!(store.page(None, 50).expect("after").head, before);
}

#[test]
fn text_request_supports_groups_and_attachments_only_with_bounds_and_idempotency() {
    let (_temp, store) = fixture();
    let sha = "a".repeat(64);
    let attachment = TextAttachment {
        path: format!("attachments/{sha}"),
        title: "shot.png".into(),
        mime_type: "image/png".into(),
        bytes: 128,
        sha256: sha,
    };
    let group = GroupContext {
        group_id: "g_one".into(),
        group_title: "Group One".into(),
        scope_key: Some("s_one".into()),
    };

    // Empty text and empty attachments must be rejected.
    assert!(matches!(
        store.register_input(
            Uuid::new_v4(),
            TextRequest {
                text: "   ".into(),
                groups: vec![group.clone()],
                ..Default::default()
            }
        ),
        Err(Error::Invalid(_))
    ));

    // Attachment-only request with referenced groups succeeds and is idempotent.
    let id = Uuid::new_v4();
    let req = TextRequest {
        text: String::new(),
        groups: vec![group.clone()],
        attachments: vec![attachment.clone()],
        ..Default::default()
    };
    assert_eq!(
        store.register_input(id, req.clone()).expect("first"),
        Registration::Inserted
    );
    assert_eq!(
        store.register_input(id, req).expect("retry"),
        Registration::Existing
    );

    let reply = store
        .register_input_for_dispatch(
            Uuid::new_v4(),
            TextRequest {
                reply_to: Some(id),
                ..request("describe the attachment")
            },
        )
        .expect("file-only source");
    let quoted = reply.model_quote.expect("attachment titles");
    assert_eq!(quoted.text, "shot.png");
    assert_eq!(quoted.role, TranscriptRole::User);

    // Exceeding 10 groups or 10 attachments must be rejected.
    assert!(matches!(
        store.register_input(
            Uuid::new_v4(),
            TextRequest {
                text: "too many groups".into(),
                groups: vec![group; 11],
                ..Default::default()
            }
        ),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        store.register_input(
            Uuid::new_v4(),
            TextRequest {
                text: String::new(),
                attachments: vec![attachment; 11],
                ..Default::default()
            }
        ),
        Err(Error::Invalid(_))
    ));
}
