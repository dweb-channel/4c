//! Protocol-level simulation tests for Codex `RuntimeMode::Structured`.
//! Runs against a loopback fake WebSocket `app-server` without spawning real Codex.

use super::super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::time::{Duration, timeout};
use tokio_tungstenite::tungstenite::Message;

async fn recv_event(events: &mut broadcast::Receiver<AnalystEvent>) -> AnalystEvent {
    timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("timed out waiting for analyst event")
        .expect("event channel closed")
}

#[tokio::test]
async fn codex_structured_drops_remote_tui_and_preserves_model_and_reasoning_effort() {
    let observed_start = Arc::new(Mutex::new(Value::Null));
    let observed_resume = Arc::new(Mutex::new(Value::Null));

    // 1. Fresh thread/start in Structured mode
    {
        let start_capture = Arc::clone(&observed_start);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let endpoint = format!("ws://{}", listener.local_addr().expect("addr"));
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("websocket");
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let req: Value = serde_json::from_str(&text).expect("json");
                let method = req["method"].as_str().unwrap_or_default();
                let result = match method {
                    "initialize" => json!({}),
                    "thread/start" => {
                        *start_capture.lock().expect("lock") = req["params"].clone();
                        json!({"thread": {"id": "th-structured-1"}})
                    }
                    "thread/name/set" => json!({}),
                    "thread/read" => json!({"thread": {"id": "th-structured-1", "turns": []}}),
                    _ => json!({}),
                };
                socket
                    .send(Message::Text(
                        json!({"id": req["id"], "result": result})
                            .to_string()
                            .into(),
                    ))
                    .await
                    .expect("reply");
            }
        });

        let session = AnalystSession::connect_structured_actor_for_test(
            WorkspaceBinding {
                root: std::env::current_dir().expect("cwd"),
            },
            "gen-structured-start".into(),
            endpoint,
            vec![
                "codex".into(),
                "-m".into(),
                "gpt-5.4".into(),
                "-c".into(),
                "model_reasoning_effort=\"high\"".into(),
            ],
            None,
        )
        .await
        .expect("connect structured");

        assert_eq!(session.runtime_mode(), RuntimeMode::Structured);
        assert!(!session.has_native_tui());
        assert!(session.tui_command().is_empty());
        assert!(session.owns_conversation());
        assert!(session.projects_live_stream());
        assert!(session.bridges_direct_reply());
        assert_eq!(observed_start.lock().expect("lock")["model"], "gpt-5.4");

        session
            .stop(session.generation())
            .await
            .expect("stop start session");
        server.await.expect("start server");
    }

    // 2. Resumed thread/resume in Structured mode preserves both model and reasoning effort
    {
        let resume_capture = Arc::clone(&observed_resume);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let endpoint = format!("ws://{}", listener.local_addr().expect("addr"));
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("websocket");
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let req: Value = serde_json::from_str(&text).expect("json");
                let method = req["method"].as_str().unwrap_or_default();
                let result = match method {
                    "initialize" => json!({}),
                    "thread/resume" => {
                        *resume_capture.lock().expect("lock") = req["params"].clone();
                        json!({"thread": {"id": "th-saved-9"}})
                    }
                    _ => json!({}),
                };
                socket
                    .send(Message::Text(
                        json!({"id": req["id"], "result": result})
                            .to_string()
                            .into(),
                    ))
                    .await
                    .expect("reply");
            }
        });

        let session = AnalystSession::connect_structured_actor_for_test(
            WorkspaceBinding {
                root: std::env::current_dir().expect("cwd"),
            },
            "gen-structured-resume".into(),
            endpoint,
            vec![
                "codex".into(),
                "--model".into(),
                "gpt-5.4".into(),
                "-c".into(),
                "model_reasoning_effort=\"high\"".into(),
            ],
            Some("th-saved-9".into()),
        )
        .await
        .expect("connect structured resume");

        assert!(!session.has_native_tui());
        assert!(session.tui_command().is_empty());
        let captured = observed_resume.lock().expect("lock").clone();
        assert_eq!(captured["model"], "gpt-5.4");
        assert_eq!(captured["config"]["model_reasoning_effort"], "high");

        session
            .stop(session.generation())
            .await
            .expect("stop resume session");
        server.await.expect("resume server");
    }
}

#[tokio::test]
async fn codex_structured_normalizes_stream_filters_commentary_and_answers_interactions() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("addr"));
    let received_responses = Arc::new(Mutex::new(Vec::<Value>::new()));
    let captured_responses = Arc::clone(&received_responses);

    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("websocket");

        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let req: Value = serde_json::from_str(&text).expect("json");
            let method = req.get("method").and_then(Value::as_str);
            if method.is_none() && req.get("id").is_some() {
                captured_responses.lock().expect("responses").push(req);
                if captured_responses.lock().expect("responses").len() == 2 {
                    // After both interactions are answered, emit final answer + turn completion,
                    // followed by an unsolicited background turn without any client turn/start.
                    for frame in [
                        json!({
                            "method": "item/started",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "item": {"id": "msg-final", "type": "agentMessage", "phase": "final_answer"}
                            }
                        }),
                        json!({
                            "method": "item/agentMessage/delta",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "itemId": "msg-final",
                                "delta": "Codex structured reply."
                            }
                        }),
                        json!({
                            "method": "item/completed",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "item": {"id": "msg-final", "type": "agentMessage", "phase": "final_answer", "text": "Codex structured reply."}
                            }
                        }),
                        json!({
                            "method": "turn/completed",
                            "params": {
                                "threadId": "th-stream",
                                "turn": {"id": "turn-submitted", "status": "completed"}
                            }
                        }),
                        // Unsolicited background turn (no delegation_id)
                        json!({
                            "method": "turn/started",
                            "params": {
                                "threadId": "th-stream",
                                "turn": {"id": "turn-unsolicited", "status": "inProgress"}
                            }
                        }),
                        json!({
                            "method": "item/agentMessage/delta",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-unsolicited",
                                "itemId": "msg-bg",
                                "delta": "Background note."
                            }
                        }),
                        json!({
                            "method": "turn/completed",
                            "params": {
                                "threadId": "th-stream",
                                "turn": {"id": "turn-unsolicited", "status": "completed"}
                            }
                        }),
                    ] {
                        socket
                            .send(Message::Text(frame.to_string().into()))
                            .await
                            .expect("emit post-interaction frame");
                    }
                }
                continue;
            }
            match method.unwrap_or_default() {
                "initialize" | "thread/name/set" => {
                    socket
                        .send(Message::Text(
                            json!({"id": req["id"], "result": {}}).to_string().into(),
                        ))
                        .await
                        .expect("ack");
                }
                "thread/start" => {
                    socket
                        .send(Message::Text(
                            json!({"id": req["id"], "result": {"thread": {"id": "th-stream"}}})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .expect("thread start");
                }
                "thread/read" => {
                    socket
                        .send(Message::Text(
                            json!({"id": req["id"], "result": {"thread": {"id": "th-stream", "turns": []}}})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .expect("thread read");
                }
                "turn/start" => {
                    socket
                        .send(Message::Text(
                            json!({"id": req["id"], "result": {"turn": {"id": "turn-submitted"}}})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .expect("turn start ack");
                    for frame in [
                        json!({
                            "method": "turn/started",
                            "params": {"threadId": "th-stream", "turn": {"id": "turn-submitted", "status": "inProgress"}}
                        }),
                        json!({
                            "method": "item/reasoning/summaryTextDelta",
                            "params": {"threadId": "th-stream", "turnId": "turn-submitted", "itemId": "rs-1", "summaryIndex": 0, "delta": "Inspecting state"}
                        }),
                        json!({
                            "method": "turn/plan/updated",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "plan": [{"step": "Check repo", "status": "inProgress"}]
                            }
                        }),
                        json!({
                            "method": "item/started",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "item": {"id": "msg-commentary", "type": "agentMessage", "phase": "commentary"}
                            }
                        }),
                        json!({
                            "method": "item/agentMessage/delta",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "itemId": "msg-commentary",
                                "delta": "Let me check files first."
                            }
                        }),
                        json!({
                            "method": "item/started",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "item": {"id": "mcp-1", "type": "mcpToolCall", "server": "cccc", "tool": "cccc_task"}
                            }
                        }),
                        json!({
                            "method": "item/completed",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "item": {"id": "mcp-1", "type": "mcpToolCall", "server": "cccc", "tool": "cccc_task", "status": "completed"}
                            }
                        }),
                        json!({
                            "id": 101,
                            "method": "item/tool/requestUserInput",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "itemId": "ui-1",
                                "isBlocking": true,
                                "questions": [{
                                    "id": "env",
                                    "header": "Target",
                                    "question": "Pick target",
                                    "options": [
                                        {"label": "dev", "description": "Dev env"},
                                        {"label": "prod", "description": "Prod env"}
                                    ]
                                }]
                            }
                        }),
                        json!({
                            "id": 102,
                            "method": "mcpServer/elicitation/request",
                            "params": {
                                "threadId": "th-stream",
                                "turnId": "turn-submitted",
                                "serverName": "github",
                                "mode": "url",
                                "message": "Approve GitHub",
                                "url": "https://example.test/gh"
                            }
                        }),
                    ] {
                        socket
                            .send(Message::Text(frame.to_string().into()))
                            .await
                            .expect("emit turn frame");
                    }
                }
                _ => {}
            }
        }
    });

    let session = AnalystSession::connect_structured_actor_for_test(
        WorkspaceBinding {
            root: std::env::current_dir().expect("cwd"),
        },
        "gen-structured-e2e".into(),
        endpoint,
        vec!["codex".into()],
        None,
    )
    .await
    .expect("connect structured");
    let mut events = session.subscribe();

    let receipt = session
        .start_turn(
            session.generation(),
            "actor-delivery:ev-user-1",
            "hello codex",
        )
        .await
        .expect("start_turn");
    assert_eq!(receipt.turn_id, "turn-submitted");

    // 1. turn/started carries exact requested_delegation_id
    let ev = recv_event(&mut events).await;
    assert_eq!(ev.message["method"], "turn/started");
    assert_eq!(
        ev.requested_delegation_id.as_deref(),
        Some("actor-delivery:ev-user-1")
    );

    // 2. reasoning -> cccc/agentThought/delta
    let ev = recv_event(&mut events).await;
    assert_eq!(ev.message["method"], "cccc/agentThought/delta");
    assert_eq!(ev.message["params"]["delta"], "Inspecting state");

    // 3. plan -> cccc/planUpdated with normalized status
    let ev = recv_event(&mut events).await;
    assert_eq!(ev.message["method"], "cccc/planUpdated");
    assert_eq!(ev.message["params"]["entries"][0]["status"], "in_progress");

    // 4. commentary delta was suppressed; next events are mcpToolCall started + completed
    let ev = recv_event(&mut events).await;
    assert_eq!(ev.message["method"], "cccc/toolActivity");
    assert_eq!(ev.message["params"]["phase"], "started");
    assert_eq!(ev.message["params"]["title"], "cccc_task");

    let ev = recv_event(&mut events).await;
    assert_eq!(ev.message["method"], "cccc/toolActivity");
    assert_eq!(ev.message["params"]["phase"], "completed");

    // 5. Two server interaction requests surface as cccc/approvalRequired (no raw id -> no -32601)
    let ev1 = recv_event(&mut events).await;
    assert_eq!(ev1.message["method"], "cccc/approvalRequired");
    assert!(ev1.message.get("id").is_none());
    let q_req_id = ev1.message["params"]["request_id"]
        .as_str()
        .expect("question req id")
        .to_owned();

    let ev2 = recv_event(&mut events).await;
    assert_eq!(ev2.message["method"], "cccc/approvalRequired");
    assert!(ev2.message.get("id").is_none());
    let el_req_id = ev2.message["params"]["request_id"]
        .as_str()
        .expect("elicitation req id")
        .to_owned();

    let perms = session.permissions();
    assert_eq!(perms.len(), 2);
    assert_eq!(perms[0]["kind"], "question");
    assert_eq!(perms[1]["kind"], "mcp_elicitation");

    // Answer both interactions via AnalystSession control surface
    session
        .respond_interaction(
            session.generation(),
            &q_req_id,
            json!({
                "outcome": {
                    "outcome": "answered",
                    "answers": [{"questionId": "env", "selectedOptionIds": ["dev"]}]
                }
            }),
        )
        .await
        .expect("answer question");
    session
        .respond_permission(session.generation(), &el_req_id, true)
        .await
        .expect("accept elicitation");
    assert!(session.permissions().is_empty());

    // 6. Final answer streams through and completes
    let ev = recv_event(&mut events).await;
    assert_eq!(ev.message["method"], "item/agentMessage/delta");
    assert_eq!(ev.message["params"]["delta"], "Codex structured reply.");

    let ev = recv_event(&mut events).await;
    assert_eq!(ev.message["method"], "turn/completed");
    assert_eq!(ev.message["params"]["turn"]["id"], "turn-submitted");

    // 7. Unsolicited background turn has requested_delegation_id == None
    let bg_start = recv_event(&mut events).await;
    assert_eq!(bg_start.message["method"], "turn/started");
    assert_eq!(bg_start.message["params"]["turn"]["id"], "turn-unsolicited");
    assert_eq!(bg_start.requested_delegation_id, None);

    let bg_delta = recv_event(&mut events).await;
    assert_eq!(bg_delta.message["method"], "item/agentMessage/delta");
    assert_eq!(bg_delta.message["params"]["delta"], "Background note.");

    let bg_done = recv_event(&mut events).await;
    assert_eq!(bg_done.message["method"], "turn/completed");

    // Verify exact JSON-RPC responses received by mock Codex app-server (no -32601 errors)
    let replies = received_responses.lock().expect("replies").clone();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0]["id"], 101);
    assert_eq!(
        replies[0]["result"],
        json!({"answers": {"env": {"answers": ["dev"]}}})
    );
    assert_eq!(replies[1]["id"], 102);
    assert_eq!(
        replies[1]["result"],
        json!({"action": "accept", "content": {}})
    );

    session.stop(session.generation()).await.expect("stop");
    server.await.expect("server");
}

#[tokio::test]
async fn codex_structured_clears_pending_interactions_on_turn_completed_and_server_resolved() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().canonicalize().expect("canonical");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let endpoint = format!("ws://{}", listener.local_addr().expect("addr"));
    let (gate_tx, mut gate_rx) = tokio::sync::mpsc::unbounded_channel::<&'static str>();

    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("ws accept");
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let msg: Value = serde_json::from_str(&text).expect("json");
            let method = msg
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match method {
                "initialize" | "thread/name/set" => {
                    let _ = socket
                        .send(Message::Text(
                            json!({"id": msg["id"], "result": {}}).to_string().into(),
                        ))
                        .await;
                }
                "thread/start" => {
                    let _ = socket
                        .send(Message::Text(
                            json!({"id": msg["id"], "result": {"thread": {"id": "th-cleanup"}}})
                                .to_string()
                                .into(),
                        ))
                        .await;
                }
                "thread/read" => {
                    let _ = socket
                        .send(Message::Text(
                            json!({"id": msg["id"], "result": {"thread": {"id": "th-cleanup", "turns": []}}})
                                .to_string()
                                .into(),
                        ))
                        .await;
                }
                "turn/start" => {
                    let _ = socket
                        .send(Message::Text(
                            json!({"id": msg["id"], "result": {"turn": {"id": "turn-cancel"}}})
                                .to_string()
                                .into(),
                        ))
                        .await;
                    let initial_frames = [
                        json!({"method": "turn/started", "params": {"threadId": "th-cleanup", "turn": {"id": "turn-cancel", "status": "inProgress"}}}),
                        // Interaction 1: will be resolved out-of-band by `serverRequest/resolved`
                        json!({
                            "id": 201,
                            "method": "item/tool/requestUserInput",
                            "params": {
                                "threadId": "th-cleanup",
                                "turnId": "turn-cancel",
                                "itemId": "ui-201",
                                "questions": [{
                                    "id": "q_resolve",
                                    "header": "Resolved externally",
                                    "question": "Pick one",
                                    "options": [{"label": "yes"}]
                                }]
                            }
                        }),
                        // Interaction 2: left unanswered when the turn is cancelled
                        json!({
                            "id": 202,
                            "method": "mcpServer/elicitation/request",
                            "params": {
                                "threadId": "th-cleanup",
                                "turnId": "turn-cancel",
                                "serverName": "github",
                                "mode": "url",
                                "message": "Authorize"
                            }
                        }),
                    ];
                    for frame in initial_frames {
                        let _ = socket.send(Message::Text(frame.to_string().into())).await;
                    }
                    // Wait for test to observe both pending cards, then send `serverRequest/resolved` for 201.
                    if gate_rx.recv().await == Some("resolve_201") {
                        let _ = socket
                            .send(Message::Text(
                                json!({
                                    "method": "serverRequest/resolved",
                                    "params": {"threadId": "th-cleanup", "requestId": 201}
                                })
                                .to_string()
                                .into(),
                            ))
                            .await;
                        // Emit a reasoning delta as a synchronization fence after serverRequest/resolved.
                        let _ = socket
                            .send(Message::Text(
                                json!({
                                    "method": "item/reasoning/summaryTextDelta",
                                    "params": {"threadId": "th-cleanup", "turnId": "turn-cancel", "itemId": "r-fence", "summaryIndex": 0, "delta": "fence"}
                                })
                                .to_string()
                                .into(),
                            ))
                            .await;
                    }
                    // Wait for test to verify only 202 remains, then cancel/complete the turn.
                    if gate_rx.recv().await == Some("cancel_turn") {
                        let _ = socket
                            .send(Message::Text(
                                json!({
                                    "method": "turn/completed",
                                    "params": {"threadId": "th-cleanup", "turn": {"id": "turn-cancel", "status": "interrupted"}}
                                })
                                .to_string()
                                .into(),
                            ))
                            .await;
                    }
                }
                _ => {}
            }
        }
    });

    let session = AnalystSession::connect_structured_actor_for_test(
        WorkspaceBinding { root },
        "gen-codex-cleanup".into(),
        endpoint,
        vec!["codex".into()],
        None,
    )
    .await
    .expect("connect codex structured");
    let mut events = session.subscribe();

    session
        .start_turn(session.generation(), "actor-delivery:ev-cancel", "deploy")
        .await
        .expect("start_turn");

    assert_eq!(
        recv_event(&mut events).await.message["method"],
        "turn/started"
    );
    assert_eq!(
        recv_event(&mut events).await.message["method"],
        "cccc/approvalRequired"
    );
    assert_eq!(
        recv_event(&mut events).await.message["method"],
        "cccc/approvalRequired"
    );
    assert_eq!(session.permissions().len(), 2);

    // 1. serverRequest/resolved removes rpc_id=201, leaving only elicitation 202.
    gate_tx.send("resolve_201").expect("gate resolve");
    let fence = recv_event(&mut events).await;
    assert_eq!(fence.message["method"], "cccc/agentThought/delta");
    let after_resolve = session.permissions();
    assert_eq!(after_resolve.len(), 1);
    assert_eq!(after_resolve[0]["kind"], "mcp_elicitation");

    // 2. Cancelled/completed turn clears remaining unanswered interactions automatically.
    gate_tx.send("cancel_turn").expect("gate cancel");
    let done = recv_event(&mut events).await;
    assert_eq!(done.message["method"], "turn/completed");
    assert!(
        session.permissions().is_empty(),
        "permissions() must be empty after turn/completed"
    );

    session.stop(session.generation()).await.expect("stop");
    server.await.expect("server");
}
