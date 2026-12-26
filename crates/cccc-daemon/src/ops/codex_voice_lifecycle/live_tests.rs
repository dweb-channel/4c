use super::super::codex_voice_analyst::{ProtocolEvent, ToolActivity};
use super::tests::test_session;
use super::*;

const SECRET: &str = "fixture-private-value";

async fn send(lifecycle: &AnalystLifecycle, event: ProtocolEvent<'_>) {
    lifecycle
        .handle(AnalystEvent {
            generation: lifecycle.session.generation().to_owned(),
            requested_delegation_id: None,
            message: event.frame(lifecycle.session.thread_id(), "T"),
        })
        .await;
}

fn tool(phase: &'static str) -> ProtocolEvent<'static> {
    ProtocolEvent::Tool(ToolActivity {
        title: "Read notes",
        item: Some("tool-1"),
        phase: Some(phase),
        ..Default::default()
    })
}

#[tokio::test]
async fn a_running_turn_shows_its_work_and_a_finished_one_shows_nothing() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle =
        AnalystLifecycle::start_with_private(Arc::clone(&session), vec![SECRET.to_owned()]);
    assert_eq!(lifecycle.live(), None);

    send(&lifecycle, ProtocolEvent::TurnStarted).await;
    // The private value arrives in two pieces, neither recognizable alone.
    let (head, rest) = SECRET.split_at(9);
    send(
        &lifecycle,
        ProtocolEvent::ThoughtDelta(&format!("Try {head}")),
    )
    .await;
    send(
        &lifecycle,
        ProtocolEvent::ThoughtDelta(&format!("{rest} now")),
    )
    .await;
    send(&lifecycle, tool("started")).await;
    let started = lifecycle.live().expect("running turn");
    send(&lifecycle, tool("completed")).await;
    send(
        &lifecycle,
        ProtocolEvent::MessageDelta {
            item: None,
            delta: "Done",
        },
    )
    .await;

    let live = lifecycle.live().expect("running turn");
    assert_eq!(live.turn_id, "T");
    assert!(live.revision > started.revision);
    assert!(live.thinking.starts_with("Try ") && live.thinking.ends_with(" now"));
    assert!(!live.thinking.contains(rest), "{}", live.thinking);
    assert_eq!(live.text, "Done");
    assert_eq!(live.activities.len(), 1, "an update replaces its start");
    assert_eq!(live.activities[0]["status"], "completed");
    assert_eq!(live.activities[0]["ts"], started.activities[0]["ts"]);

    {
        let _busy = lifecycle.state.lock().await;
        assert_eq!(lifecycle.live(), Some(live), "busy keeps the last one");
    }

    send(
        &lifecycle,
        ProtocolEvent::ThoughtDelta(&"long ".repeat(4096)),
    )
    .await;
    let long = lifecycle.live().expect("running turn");
    assert!(long.thinking_truncated && long.thinking.len() <= 8 * 1024);

    if let Some(active) = lifecycle.state.lock().await.active.as_mut() {
        active.delegation_ids.push("voice-result:1".into());
    }
    assert_eq!(
        lifecycle.live(),
        None,
        "a member's private result stays hidden"
    );

    send(&lifecycle, ProtocolEvent::completed("completed", ())).await;
    assert_eq!(lifecycle.live(), None);
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}
