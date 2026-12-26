//! `cancel_inputs` stops only the named inputs: it never drains other queued
//! work, never interrupts a turn shared with other inputs, and never touches a
//! different turn that became current.
use super::*;
use crate::ops::codex_voice_analyst::WorkspaceBinding;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::{accept_async, tungstenite::Message};

/// A Codex fake that answers interrupts and reports each interrupted turn.
async fn session_reporting_interrupts() -> (
    Arc<AnalystSession>,
    JoinHandle<()>,
    mpsc::UnboundedReceiver<String>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
    let (interrupts, interrupted) = mpsc::unbounded_channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = accept_async(stream).await.expect("websocket");
        while let Some(frame) = socket.next().await {
            let Message::Text(text) = frame.expect("frame") else {
                continue;
            };
            let request: Value = serde_json::from_str(&text).expect("request");
            let Some(id) = request["id"].as_u64() else {
                continue;
            };
            let result = match request["method"].as_str().expect("method") {
                "initialize" | "thread/name/set" | "turn/steer" => json!({}),
                "thread/start" => json!({"thread":{"id":"thread-cancel"}}),
                "thread/read" => json!({"thread":{"id":"thread-cancel","turns":[]}}),
                "turn/interrupt" => {
                    let turn = request["params"]["turnId"].as_str().unwrap_or_default();
                    let _ = interrupts.send(turn.to_owned());
                    json!({})
                }
                method => panic!("unexpected cancel test method: {method}"),
            };
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":id,"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .expect("response");
        }
    });
    let session = AnalystSession::connect_for_test(
        WorkspaceBinding {
            root: PathBuf::from("/tmp"),
        },
        "generation-cancel".into(),
        endpoint,
        PathBuf::from("codex"),
    )
    .await
    .expect("connect test Analyst");
    (Arc::new(session), server, interrupted)
}

fn active(turn_id: &str, ids: &[&str]) -> ActiveTurn {
    ActiveTurn {
        turn_id: turn_id.into(),
        latest_delegation_id: ids.last().copied().unwrap_or_default().into(),
        delegation_ids: ids.iter().map(|id| (*id).into()).collect(),
        origin: AnalystTurnOrigin::Terminal,
        cancelling: false,
        deltas: String::new(),
        message: String::new(),
        completed_text: String::new(),
        result_overflowed: false,
        work: Default::default(),
    }
}

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|id| (*id).into()).collect()
}

async fn finish(session: Arc<AnalystSession>, server: JoinHandle<()>) {
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn withdraws_only_the_named_queued_inputs() {
    let (session, server, mut interrupted) = session_reporting_interrupts().await;
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    {
        let mut state = lifecycle.state.lock().await;
        state.active = Some(active("turn-web", &["web-current"]));
        for (id, origin) in [
            ("im-a", AnalystTurnOrigin::ChetText),
            ("web-next", AnalystTurnOrigin::ChetText),
            ("group", AnalystTurnOrigin::Group),
        ] {
            state
                .queue
                .push_back(queue::QueuedInput::new(id, id, origin));
        }
        lifecycle
            .queue_len
            .store(3, std::sync::atomic::Ordering::Release);
    }
    let report = lifecycle
        .cancel_inputs(&ids(&["im-a"]))
        .await
        .expect("cancel");
    assert_eq!(
        report,
        InputCancelReport {
            withdrawn: ids(&["im-a"]),
            ..Default::default()
        }
    );
    assert!(matches!(
        events.recv().await.expect("withdrawn"),
        AnalystLifecycleEvent::Completed {
            source: AnalystCompletionSource::HostNotStarted,
            delegation_id,
            status,
            ..
        } if delegation_id == "im-a" && status == "cancelled"
    ));
    let state = lifecycle.state.lock().await;
    let queued: Vec<_> = state
        .queue
        .iter()
        .map(|input| input.delegation_id.as_str())
        .collect();
    assert_eq!(queued, ["web-next", "group"], "other work keeps its place");
    assert!(!state.active.as_ref().expect("active").cancelling);
    drop(state);
    assert!(interrupted.try_recv().is_err(), "the current turn runs on");
    finish(session, server).await;
}

#[tokio::test]
async fn a_turn_shared_with_other_inputs_is_left_running() {
    let (session, server, mut interrupted) = session_reporting_interrupts().await;
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    lifecycle.state.lock().await.active = Some(active("turn-mixed", &["im-a", "web"]));
    let report = lifecycle
        .cancel_inputs(&ids(&["im-a"]))
        .await
        .expect("cancel");
    assert!(report.shared_turn);
    assert!(!report.cancelled_turn);
    assert!(
        !lifecycle
            .state
            .lock()
            .await
            .active
            .as_ref()
            .expect("active")
            .cancelling
    );
    assert!(interrupted.try_recv().is_err());
    finish(session, server).await;
}

#[tokio::test]
async fn its_own_turn_is_interrupted_once() {
    let (session, server, mut interrupted) = session_reporting_interrupts().await;
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    lifecycle.state.lock().await.active = Some(active("turn-im", &["im-a", "im-b"]));
    let report = lifecycle
        .cancel_inputs(&ids(&["im-a", "im-b", "im-waiting"]))
        .await
        .expect("cancel");
    assert_eq!(
        report,
        InputCancelReport {
            cancelled_turn: true,
            ..Default::default()
        }
    );
    assert_eq!(interrupted.recv().await.expect("interrupt"), "turn-im");
    let again = lifecycle
        .cancel_inputs(&ids(&["im-a", "im-b"]))
        .await
        .expect("repeat");
    assert_eq!(again, InputCancelReport::default(), "nothing more to stop");
    assert!(interrupted.try_recv().is_err(), "interrupted only once");
    finish(session, server).await;
}

#[tokio::test]
async fn a_different_turn_that_became_current_is_not_cancelled() {
    let (session, server, mut interrupted) = session_reporting_interrupts().await;
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    // The chat's turn already ended; the user's Web input is current now.
    lifecycle.state.lock().await.active = Some(active("turn-web", &["web"]));
    let report = lifecycle
        .cancel_inputs(&ids(&["im-a"]))
        .await
        .expect("cancel");
    assert_eq!(report, InputCancelReport::default());
    assert!(
        !lifecycle
            .state
            .lock()
            .await
            .active
            .as_ref()
            .expect("active")
            .cancelling
    );
    assert!(interrupted.try_recv().is_err());
    finish(session, server).await;
}

#[tokio::test]
async fn input_already_handed_to_the_runtime_is_reported_not_withdrawable() {
    let (session, server, mut interrupted) = session_reporting_interrupts().await;
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    {
        let mut state = lifecycle.state.lock().await;
        state.active = Some(active("turn-web", &["web"]));
        state.native_pending.push_back(PendingStart {
            delegation_id: "im-a".into(),
            origin: AnalystTurnOrigin::ChetText,
            cancelling: false,
        });
    }
    let report = lifecycle
        .cancel_inputs(&ids(&["im-a"]))
        .await
        .expect("cancel");
    assert_eq!(
        report,
        InputCancelReport {
            not_withdrawable: ids(&["im-a"]),
            ..Default::default()
        }
    );
    assert_eq!(lifecycle.state.lock().await.native_pending.len(), 1);
    assert!(interrupted.try_recv().is_err());
    finish(session, server).await;
}
