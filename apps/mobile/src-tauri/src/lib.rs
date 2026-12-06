//! Tauri layer for the mobile approval shell. All rules live in
//! `cccc-client-core`; this crate owns state, transport, and commands.
//! The bearer token never enters the webview: pairing is parsed in Rust,
//! requests are built and sent in Rust, and the UI receives only the
//! queue model. Token persistence in the platform keychain/keystore is
//! the next step (see apps/mobile/README.md); until then pairing lives
//! in memory for the process lifetime.

use std::sync::Mutex;
use std::time::Duration;

use cccc_client_core::{
    AnswerRequest, HttpRequest, Pairing, parse_pending, parse_summary, pending_request,
    summary_request,
};
use serde_json::{Value, json};
use tauri::{Manager, State};

#[derive(Default)]
struct AppState {
    pairing: Mutex<Option<Pairing>>,
}

fn current_pairing(state: &State<'_, AppState>) -> Result<Pairing, String> {
    state
        .pairing
        .lock()
        .map_err(|_| "state unavailable".to_owned())?
        .clone()
        .ok_or_else(|| "not paired yet".to_owned())
}

/// Largest daemon response the shell will buffer. A Waiting page is
/// small; anything past this is a broken or foreign endpoint, and the
/// 15s timeout alone does not bound memory.
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

async fn send(request: HttpRequest) -> Result<Value, String> {
    // Bounded total time: a tunnel that stalls must fail the refresh,
    // not hang the approval surface. Redirects are refused outright:
    // the daemon API never redirects, and following one would carry
    // the bearer token to wherever it points.
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    let method = reqwest::Method::from_bytes(request.method.as_bytes())
        .map_err(|error| error.to_string())?;
    let mut builder = client
        .request(method, &request.url)
        .header(reqwest::header::AUTHORIZATION, &request.authorization);
    if let Some(body) = request.body {
        builder = builder
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body);
    }
    let mut response = builder.send().await.map_err(|error| error.to_string())?;
    let status = response.status();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err("daemon response is too large".to_owned());
        }
        body.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&body).map_err(|error| error.to_string())?;
    if !status.is_success() {
        let message = value
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("daemon request failed");
        return Err(format!("{status}: {message}"));
    }
    Ok(value)
}

/// Parse and store a pairing payload (scanned QR text or pasted code).
/// Returns only display data — never the token.
#[tauri::command]
fn pair(state: State<'_, AppState>, payload: String) -> Result<Value, String> {
    let pairing = Pairing::parse(&payload).map_err(|error| error.to_string())?;
    let display = json!({
        "endpoint": pairing.endpoint.origin(),
        "name": pairing.name,
    });
    *state
        .pairing
        .lock()
        .map_err(|_| "state unavailable".to_owned())? = Some(pairing);
    Ok(display)
}

/// The full Waiting queue: summary first, then pending items per Group
/// that reports any. Groups whose state is unknown are surfaced as such
/// instead of silently dropped.
#[tauri::command]
async fn waiting(state: State<'_, AppState>) -> Result<Value, String> {
    let pairing = current_pairing(&state)?;
    let summary = send(summary_request(&pairing)).await?;
    let mut groups = Vec::new();
    for group in parse_summary(&summary) {
        // One Group failing to load must not blank the whole queue:
        // it degrades to the same "state unknown" the summary uses.
        let mut pending = group.pending;
        let items = match group.pending {
            Some(0) | None => Vec::new(),
            Some(_) => match send(pending_request(&pairing, &group.group_id)).await {
                Ok(page) => parse_pending(&group.group_id, &page)
                    .into_iter()
                    .map(|item| {
                        json!({
                            "group_id": item.group_id,
                            "event_id": item.event_id,
                            "ts": item.ts,
                            "by": item.by,
                            "text": item.text,
                            "question": item.question.map(|question| json!({
                                "context": question.context,
                                "prompt": question.prompt,
                                "options": question.options.iter().map(|option| json!({
                                    "id": option.id,
                                    "label": option.label,
                                    "consequence": option.consequence,
                                })).collect::<Vec<_>>(),
                                "recommended_option_id": question.recommended_option_id,
                            })),
                        })
                    })
                    .collect(),
                Err(_) => {
                    pending = None;
                    Vec::new()
                }
            },
        };
        groups.push(json!({
            "group_id": group.group_id,
            "pending": pending,
            "oldest_ts": group.oldest_ts,
            "items": items,
        }));
    }
    Ok(json!({ "groups": groups }))
}

/// Answer one Waiting item. `client_id` is minted by the UI per tap and
/// reused across retries so the daemon can deduplicate.
#[tauri::command]
async fn answer(
    state: State<'_, AppState>,
    group_id: String,
    event_id: String,
    client_id: String,
    option_id: Option<String>,
    text: Option<String>,
    note: Option<String>,
) -> Result<Value, String> {
    let pairing = current_pairing(&state)?;
    let answer = match (option_id, text, note) {
        (Some(option_id), None, None) => AnswerRequest::Option { option_id },
        (None, Some(text), None) => AnswerRequest::Text { text },
        (Some(option_id), None, Some(note)) => AnswerRequest::OptionWithNote { option_id, note },
        _ => return Err("answer must be an option, free text, or an option with a note".into()),
    };
    let request = answer
        .build(&pairing, &group_id, &event_id, &client_id)
        .map_err(|error| error.to_string())?;
    send(request).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![pair, waiting, answer])
        .setup(|app| {
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("4C")
            .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the 4C mobile shell");
}
