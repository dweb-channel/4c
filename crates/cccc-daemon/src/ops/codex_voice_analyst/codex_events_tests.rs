use super::*;

#[test]
fn normalizes_tool_items_reasoning_and_plan_updates() {
    let mut normalizer = CodexStreamNormalizer::default();

    // Command execution started + failed
    let started = normalizer.normalize(json!({
        "method": "item/started",
        "params": {
            "threadId": "th-1",
            "turnId": "t-1",
            "item": {"id": "cmd-1", "type": "commandExecution", "command": "cargo test -p cccc-pair-daemon"}
        }
    }));
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["method"], "cccc/toolActivity");
    assert_eq!(started[0]["params"]["phase"], "started");
    assert_eq!(started[0]["params"]["itemType"], "commandExecution");
    assert_eq!(
        started[0]["params"]["title"],
        "cargo test -p cccc-pair-daemon"
    );

    let failed = normalizer.normalize(json!({
        "method": "item/completed",
        "params": {
            "threadId": "th-1",
            "turnId": "t-1",
            "item": {"id": "cmd-1", "type": "commandExecution", "command": "cargo test -p cccc-pair-daemon", "status": "completed", "exitCode": 101, "aggregatedOutput": "1 failed\n"}
        }
    }));
    assert_eq!(failed[0]["params"]["phase"], "failed");
    assert_eq!(
        failed[0]["params"]["facts"],
        json!({"kind": "command", "command": "cargo test -p cccc-pair-daemon", "output": "1 failed"})
    );

    // File change
    let edit = normalizer.normalize(json!({
        "method": "item/completed",
        "params": {
            "threadId": "th-1",
            "turnId": "t-1",
            "item": {
                "id": "fc-1",
                "type": "fileChange",
                "status": "completed",
                "changes": [
                    {"path": "src/a.rs", "kind": {"type": "update"}, "diff": "@@ -1 +1 @@\n-old\n+new\n"},
                    {"path": "src/b.rs", "kind": {"type": "add"}, "diff": "one\ntwo\n"}
                ]
            }
        }
    }));
    assert_eq!(edit[0]["params"]["title"], "Edit 2 files");
    assert_eq!(edit[0]["params"]["detail"], "src/a.rs, src/b.rs");
    assert_eq!(
        edit[0]["params"]["facts"],
        json!({"kind": "patch", "file_paths": ["src/a.rs", "src/b.rs"], "diff": [3, 1],
            "output": "@@ -1 +1 @@\n-old\n+new\n+one\n+two"})
    );

    // CCCC MCP tool preserves cccc_* name for direct_reply trailing-tool protection
    let mcp = normalizer.normalize(json!({
        "method": "item/started",
        "params": {
            "threadId": "th-1",
            "turnId": "t-1",
            "item": {"id": "mcp-1", "type": "mcpToolCall", "server": "cccc", "tool": "cccc_task"}
        }
    }));
    assert_eq!(mcp[0]["params"]["title"], "cccc_task");

    // Non-CCCC MCP tool includes server prefix
    let ext_mcp = normalizer.normalize(json!({
        "method": "item/started",
        "params": {
            "threadId": "th-1",
            "turnId": "t-1",
            "item": {"id": "mcp-2", "type": "mcpToolCall", "server": "github", "tool": "list_prs"}
        }
    }));
    assert_eq!(ext_mcp[0]["params"]["title"], "github:list_prs");

    // Web search, dynamic tool, image view
    let search = normalizer.normalize(json!({
        "method": "item/started",
        "params": {
            "threadId": "th-1",
            "turnId": "t-1",
            "item": {"id": "ws-1", "type": "webSearch", "query": "rust tokio select"}
        }
    }));
    assert_eq!(search[0]["params"]["title"], "Search rust tokio select");

    let dyn_tool = normalizer.normalize(json!({
        "method": "item/completed",
        "params": {
            "threadId": "th-1",
            "turnId": "t-1",
            "item": {"id": "dt-1", "type": "dynamicToolCall", "namespace": "repo", "tool": "diff", "success": false}
        }
    }));
    assert_eq!(dyn_tool[0]["params"]["title"], "repo:diff");
    assert_eq!(dyn_tool[0]["params"]["phase"], "failed");

    let img = normalizer.normalize(json!({
        "method": "item/started",
        "params": {
            "threadId": "th-1",
            "turnId": "t-1",
            "item": {"id": "iv-1", "type": "imageView", "path": "shots/ui.png"}
        }
    }));
    assert_eq!(img[0]["params"]["title"], "View shots/ui.png");

    // Reasoning summary parts + delta
    assert!(
        normalizer
            .normalize(json!({
                "method": "item/reasoning/summaryPartAdded",
                "params": {"threadId": "th-1", "turnId": "t-1", "itemId": "r-1", "summaryIndex": 0}
            }))
            .is_empty()
    );
    let r1 = normalizer.normalize(json!({
        "method": "item/reasoning/summaryTextDelta",
        "params": {"threadId": "th-1", "turnId": "t-1", "itemId": "r-1", "summaryIndex": 0, "delta": "Checking schema"}
    }));
    assert_eq!(r1[0]["method"], "cccc/agentThought/delta");
    assert_eq!(r1[0]["params"]["delta"], "Checking schema");
    let sep = normalizer.normalize(json!({
        "method": "item/reasoning/summaryPartAdded",
        "params": {"threadId": "th-1", "turnId": "t-1", "itemId": "r-1", "summaryIndex": 1}
    }));
    assert_eq!(sep[0]["method"], "cccc/agentThought/delta");
    assert_eq!(sep[0]["params"]["delta"], "\n\n");

    // Plan update normalizes `step` -> `content` and `inProgress` -> `in_progress`
    let plan = normalizer.normalize(json!({
        "method": "turn/plan/updated",
        "params": {
            "threadId": "th-1",
            "turnId": "t-1",
            "plan": [
                {"step": "Read protocol", "status": "completed"},
                {"step": "Implement normalizer", "status": "inProgress"},
                {"step": "Run tests", "status": "pending"}
            ]
        }
    }));
    assert_eq!(plan[0]["method"], "cccc/planUpdated");
    assert_eq!(
        plan[0]["params"]["entries"],
        json!([
            {"content": "Read protocol", "status": "completed"},
            {"content": "Implement normalizer", "status": "in_progress"},
            {"content": "Run tests", "status": "pending"}
        ])
    );
}

#[test]
fn filters_commentary_agent_messages_and_keeps_final_or_unphased_messages() {
    let mut normalizer = CodexStreamNormalizer::default();

    // Commentary item is suppressed.
    assert!(normalizer
        .normalize(json!({
            "method": "item/started",
            "params": {"threadId": "th-1", "turnId": "t-1", "item": {"id": "m-comment", "type": "agentMessage", "phase": "commentary"}}
        }))
        .is_empty());
    assert!(normalizer
        .normalize(json!({
            "method": "item/agentMessage/delta",
            "params": {"threadId": "th-1", "turnId": "t-1", "itemId": "m-comment", "delta": "Let me inspect the files first..."}
        }))
        .is_empty());
    assert!(normalizer
        .normalize(json!({
            "method": "item/completed",
            "params": {"threadId": "th-1", "turnId": "t-1", "item": {"id": "m-comment", "type": "agentMessage", "phase": "commentary", "text": "Let me inspect the files first..."}}
        }))
        .is_empty());

    // Final answer streams through once (no duplicate on item/completed).
    normalizer.normalize(json!({
        "method": "item/started",
        "params": {"threadId": "th-1", "turnId": "t-1", "item": {"id": "m-final", "type": "agentMessage", "phase": "final_answer"}}
    }));
    let delta = normalizer.normalize(json!({
        "method": "item/agentMessage/delta",
        "params": {"threadId": "th-1", "turnId": "t-1", "itemId": "m-final", "delta": "All fixed."}
    }));
    assert_eq!(delta.len(), 1);
    assert_eq!(delta[0]["params"]["delta"], "All fixed.");
    assert!(normalizer
        .normalize(json!({
            "method": "item/completed",
            "params": {"threadId": "th-1", "turnId": "t-1", "item": {"id": "m-final", "type": "agentMessage", "phase": "final_answer", "text": "All fixed."}}
        }))
        .is_empty());

    // Missing phase passes through so direct_reply segmentation handles legacy models.
    normalizer.normalize(json!({
        "method": "item/started",
        "params": {"threadId": "th-1", "turnId": "t-1", "item": {"id": "m-legacy", "type": "agentMessage"}}
    }));
    let legacy = normalizer.normalize(json!({
        "method": "item/agentMessage/delta",
        "params": {"threadId": "th-1", "turnId": "t-1", "itemId": "m-legacy", "delta": "Legacy answer"}
    }));
    assert_eq!(legacy.len(), 1);
    assert_eq!(legacy[0]["params"]["delta"], "Legacy answer");
}

#[test]
fn manages_user_input_and_mcp_elicitation_interactions() {
    let mut pending = CodexPendingInteractions::default();

    // Option-based requestUserInput -> kind=question
    let notice = pending
        .register(&json!({
            "id": 7,
            "method": "item/tool/requestUserInput",
            "params": {
                "threadId": "th-1",
                "turnId": "t-1",
                "itemId": "ui-1",
                "isBlocking": true,
                "questions": [{
                    "id": "q1",
                    "header": "Deployment target",
                    "question": "Which environment?",
                    "options": [
                        {"label": "staging", "description": "Pre-prod"},
                        {"label": "prod", "description": "Production"}
                    ]
                }]
            }
        }))
        .expect("registered question");
    assert_eq!(notice["method"], "cccc/approvalRequired");
    let req_id = notice["params"]["request_id"]
        .as_str()
        .expect("question requestId")
        .to_owned();
    let descs = pending.descriptors();
    assert_eq!(descs.len(), 1);
    assert_eq!(descs[0]["kind"], "question");
    assert_eq!(descs[0]["questions"][0]["id"], "q1");

    let (rpc_id, payload) = pending
        .take_interaction_response(
            &req_id,
            &json!({
                "outcome": {
                    "outcome": "answered",
                    "answers": [{"questionId": "q1", "selectedOptionIds": ["staging"]}]
                }
            }),
        )
        .expect("encode question answer");
    assert_eq!(rpc_id, json!(7));
    assert_eq!(
        payload,
        json!({"answers": {"q1": {"answers": ["staging"]}}})
    );
    assert!(pending.descriptors().is_empty());

    // Free-text requestUserInput (options: null) -> kind=pi_input
    let text_notice = pending
        .register(&json!({
            "id": "req-text",
            "method": "item/tool/requestUserInput",
            "params": {
                "threadId": "th-1",
                "turnId": "t-1",
                "itemId": "ui-2",
                "isBlocking": true,
                "questions": [{
                    "id": "q_free",
                    "header": "Branch name",
                    "question": "Enter branch name",
                    "options": null
                }]
            }
        }))
        .expect("registered free text");
    let text_id = text_notice["params"]["request_id"]
        .as_str()
        .expect("free-text requestId")
        .to_owned();
    assert_eq!(pending.descriptors()[0]["kind"], "pi_input");
    let (rpc_id, payload) = pending
        .take_interaction_response(&text_id, &json!({"value": "feat/demo"}))
        .expect("encode text");
    assert_eq!(rpc_id, json!("req-text"));
    assert_eq!(
        payload,
        json!({"answers": {"q_free": {"answers": ["feat/demo"]}}})
    );

    // MCP elicitation -> permission allow/deny
    let el_notice = pending
        .register(&json!({
            "id": 99,
            "method": "mcpServer/elicitation/request",
            "params": {
                "threadId": "th-1",
                "turnId": "t-1",
                "serverName": "github",
                "mode": "url",
                "message": "Authorize GitHub app",
                "url": "https://example.test/auth"
            }
        }))
        .expect("registered elicitation");
    let el_id = el_notice["params"]["request_id"]
        .as_str()
        .expect("elicitation requestId")
        .to_owned();
    assert_eq!(pending.descriptors()[0]["kind"], "mcp_elicitation");
    let (rpc_id, payload) = pending
        .take_permission_response(&el_id, true)
        .expect("accept elicitation");
    assert_eq!(rpc_id, json!(99));
    assert_eq!(payload, json!({"action": "accept", "content": {}}));
}

#[test]
fn clears_pending_interactions_by_rpc_id_and_turn_completion() {
    let mut pending = CodexPendingInteractions::default();

    // Register two requests on turn-1, one unscoped elicitation, and one on turn-2.
    pending
        .register(&json!({
            "id": 11,
            "method": "item/tool/requestUserInput",
            "params": {
                "threadId": "th-1",
                "turnId": "turn-1",
                "questions": [{"id": "q1", "header": "One", "question": "Pick", "options": [{"label": "A"}]}]
            }
        }))
        .expect("q1");
    pending
        .register(&json!({
            "id": "rpc-12",
            "method": "mcpServer/elicitation/request",
            "params": {
                "threadId": "th-1",
                "turnId": "turn-1",
                "serverName": "github",
                "mode": "url",
                "message": "Auth"
            }
        }))
        .expect("el1");
    pending
        .register(&json!({
            "id": 13,
            "method": "mcpServer/elicitation/request",
            "params": {
                "threadId": "th-1",
                "serverName": "slack",
                "mode": "url",
                "message": "Unscoped auth"
            }
        }))
        .expect("el_unscoped");
    pending
        .register(&json!({
            "id": 14,
            "method": "item/tool/requestUserInput",
            "params": {
                "threadId": "th-1",
                "turnId": "turn-2",
                "questions": [{"id": "q2", "header": "Two", "question": "Name", "options": null}]
            }
        }))
        .expect("q2");
    assert_eq!(pending.descriptors().len(), 4);

    // serverRequest/resolved clears only the matching rpc_id.
    pending.clear_by_rpc_id(&json!("rpc-12"));
    assert_eq!(pending.descriptors().len(), 3);

    // Completing/cancelling turn-1 clears turn-1 and unscoped entries, keeping turn-2.
    pending.clear_for_turn(&json!({"threadId": "th-1", "turn": {"id": "turn-1"}}));
    let remaining = pending.descriptors();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["title"], "Two");

    // Completing turn-2 empties the table.
    pending.clear_for_turn(&json!({"threadId": "th-1", "turn": {"id": "turn-2"}}));
    assert!(pending.descriptors().is_empty());
}

#[test]
fn a_sub_agents_turn_leaves_the_main_reply_and_its_cards_alone() {
    let item = |method: &str, extra: Value| {
        let mut params = json!({"threadId": "main", "turnId": "t-1"});
        params
            .as_object_mut()
            .expect("params")
            .extend(extra.as_object().expect("fields").clone());
        json!({"method": method, "params": params})
    };
    let mut normalizer = CodexStreamNormalizer::default();
    for (id, phase) in [("note", "commentary"), ("reply", "final_answer")] {
        normalizer.normalize(item(
            "item/started",
            json!({"item": {"id": id, "type": "agentMessage", "phase": phase}}),
        ));
    }
    let delta = |id: &str| {
        item(
            "item/agentMessage/delta",
            json!({"itemId": id, "delta": "Done."}),
        )
    };
    assert_eq!(normalizer.normalize(delta("reply")).len(), 1);
    let mut pending = CodexPendingInteractions::default();
    let ask = item(
        "mcpServer/elicitation/request",
        json!({"turnId": null, "serverName": "github", "message": "Auth"}),
    );
    let mut request = ask;
    request["id"] = json!(1);
    pending.register(&request).expect("card");

    for method in ["turn/started", "turn/completed"] {
        let turn = json!({"threadId": "child", "turn": {"id": "c-1"}});
        normalizer.normalize(json!({"method": method, "params": turn}));
        pending.clear_for_turn(&turn);
    }

    assert!(normalizer.normalize(delta("note")).is_empty());
    let completed = item(
        "item/completed",
        json!({"item": {"id": "reply", "type": "agentMessage", "text": "Done."}}),
    );
    assert!(normalizer.normalize(completed).is_empty());
    assert_eq!(pending.descriptors().len(), 1);
    pending.clear_for_turn(&json!({"threadId": "main", "turn": {"id": "t-1"}}));
    assert!(pending.descriptors().is_empty());
}
