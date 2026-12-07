//! Tauri layer for the mobile approval shell. All rules live in
//! `cccc-client-core`; this crate owns state, transport, storage, and
//! commands. The bearer token never enters the webview: pairing is parsed
//! in Rust, persisted in the platform secret store (`store`), requests are
//! built and sent in Rust, and the UI receives only display data and the
//! queue model.

mod store;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use cccc_client_core::{
    AnswerRequest, Branding, HttpRequest, MAX_LOGO_BYTES, Pairing, WaitingItem, branding_request,
    decode_pairing, encode_pairing, logo_data_url, logo_media_type, logo_request, parse_branding,
    parse_pending, parse_summary, pending_request, summary_request,
};
use futures::stream::{self, StreamExt};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager, State};

/// Largest daemon JSON response the shell will buffer. A Waiting page is
/// small; anything past this is a broken or foreign endpoint, and the
/// 15s timeout alone does not bound memory.
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
/// Pending pages fetched at once. Enough to hide tunnel latency across a
/// handful of Groups without opening a burst of streams on a phone.
const PENDING_CONCURRENCY: usize = 4;

struct AppState {
    pairing: Mutex<Option<Pairing>>,
    /// Bumped on every pair/unpair. A refresh that started under an older
    /// pairing must not write its results into the new pairing's caches.
    generation: AtomicU64,
    /// One client for the app's lifetime so TLS sessions and HTTP/2
    /// connections to the tunnel are reused across refreshes.
    client: reqwest::Client,
    /// Last pending page per Group, keyed by the summary revision it was
    /// fetched under. An unchanged revision reuses it without a request.
    pending_cache: Mutex<HashMap<String, (String, Value)>>,
    /// Header branding, refetched only when `updated_at` changes.
    branding_cache: Mutex<Option<CachedBranding>>,
    /// Why the saved pairing could not be loaded at startup, if it failed.
    load_error: Mutex<Option<String>>,
}

struct CachedBranding {
    updated_at: Option<String>,
    logo_path: Option<String>,
    display: Value,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn build_client() -> reqwest::Client {
    // Bounded total time: a tunnel that stalls must fail the refresh,
    // not hang the approval surface. Redirects are refused outright:
    // the daemon API never redirects, and following one would carry
    // the bearer token to wherever it points.
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn current_pairing(state: &AppState) -> Result<(Pairing, u64), String> {
    let generation = state.generation.load(Ordering::SeqCst);
    let pairing = lock(&state.pairing)
        .clone()
        .ok_or_else(|| "not paired yet".to_owned())?;
    Ok((pairing, generation))
}

fn display(pairing: &Pairing) -> Value {
    json!({
        "endpoint": pairing.endpoint.origin(),
        "name": pairing.name,
    })
}

struct Fetched {
    status: reqwest::StatusCode,
    content_type: String,
    body: Vec<u8>,
}

async fn fetch(
    client: &reqwest::Client,
    request: HttpRequest,
    max_bytes: usize,
) -> Result<Fetched, String> {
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
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if body.len() + chunk.len() > max_bytes {
            return Err("daemon response is too large".to_owned());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Fetched {
        status,
        content_type,
        body,
    })
}

async fn send(client: &reqwest::Client, request: HttpRequest) -> Result<Value, String> {
    let fetched = fetch(client, request, MAX_RESPONSE_BYTES).await?;
    let value: Value = serde_json::from_slice(&fetched.body).map_err(|error| error.to_string())?;
    if !fetched.status.is_success() {
        let message = value
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("daemon request failed");
        return Err(format!("{}: {message}", fetched.status));
    }
    Ok(value)
}

fn item_json(item: WaitingItem) -> Value {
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
}

fn clear_caches(state: &AppState) {
    lock(&state.pending_cache).clear();
    *lock(&state.branding_cache) = None;
}

/// Pairing state for the UI on launch. Returns only display data — never
/// the token. `error` explains a saved pairing that could not be loaded.
#[tauri::command]
fn status(state: State<'_, AppState>) -> Value {
    let pairing = lock(&state.pairing).clone();
    let error = lock(&state.load_error).clone();
    match pairing {
        Some(pairing) => json!({ "paired": true, "pairing": display(&pairing) }),
        None => json!({ "paired": false, "error": error }),
    }
}

/// Parse, store, and persist a pairing payload (scanned QR text or pasted
/// code). Returns only display data — never the token. If the secret
/// store refuses the record, the pairing still works for this session and
/// `persist_error` says why it will not survive a restart.
#[tauri::command]
fn pair(app: AppHandle, state: State<'_, AppState>, payload: String) -> Result<Value, String> {
    let pairing = Pairing::parse(&payload).map_err(|error| error.to_string())?;
    let mut response = display(&pairing);
    if let Err(error) = store::save(&app, &encode_pairing(&pairing)) {
        response["persist_error"] = Value::String(error);
    }
    state.generation.fetch_add(1, Ordering::SeqCst);
    clear_caches(&state);
    *lock(&state.load_error) = None;
    *lock(&state.pairing) = Some(pairing);
    Ok(response)
}

/// Forget the pairing in memory and in the secret store.
#[tauri::command]
fn unpair(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.generation.fetch_add(1, Ordering::SeqCst);
    *lock(&state.pairing) = None;
    *lock(&state.load_error) = None;
    clear_caches(&state);
    store::clear(&app)
}

/// `(pending, items, cache entry to keep)` for one Group.
type PageResult = (Option<u64>, Value, Option<(String, Value)>);

async fn pending_page(
    client: reqwest::Client,
    request: HttpRequest,
    group_id: String,
    pending: Option<u64>,
    revision: Option<String>,
    reusable: Option<(String, Value)>,
) -> PageResult {
    match (pending, reusable) {
        (Some(0) | None, _) => (pending, json!([]), None),
        (Some(_), Some((revision, items))) => (pending, items.clone(), Some((revision, items))),
        (Some(_), None) => match send(&client, request).await {
            Ok(page) => {
                let items = Value::Array(
                    parse_pending(&group_id, &page)
                        .into_iter()
                        .map(item_json)
                        .collect(),
                );
                let fresh = revision.map(|revision| (revision, items.clone()));
                (pending, items, fresh)
            }
            // One Group failing to load must not blank the whole queue:
            // it degrades to the same "state unknown" the summary uses.
            Err(_) => (None, json!([]), None),
        },
    }
}

/// The full Waiting queue: summary first, then pending items per Group
/// that reports any. Pending pages are fetched concurrently and reused
/// while the Group's summary revision is unchanged. Groups whose state is
/// unknown are surfaced as such instead of silently dropped.
/// Error returned by a refresh that finished after the pairing changed.
/// The UI drops such results silently; a newer refresh is already due.
const PAIRING_CHANGED: &str = "pairing_changed";

#[tauri::command]
async fn waiting(state: State<'_, AppState>) -> Result<Value, String> {
    let (pairing, generation) = current_pairing(&state)?;
    let summary = send(&state.client, summary_request(&pairing)).await?;
    let summary = parse_summary(&summary);
    let cached: HashMap<String, (String, Value)> = lock(&state.pending_cache).clone();

    // Each task owns its inputs (the client is a cheap shared handle), so
    // the futures are `'static + Send` as Tauri's async commands require.
    // `buffered` keeps summary order while running up to N at once.
    let tasks: Vec<_> = summary
        .iter()
        .map(|group| {
            // Reuse the last page while the Group's revision is unchanged.
            let reusable = group.revision.as_ref().and_then(|revision| {
                cached
                    .get(&group.group_id)
                    .filter(|(cached_revision, _)| cached_revision == revision)
                    .cloned()
            });
            let client = state.client.clone();
            let request = pending_request(&pairing, &group.group_id);
            let group_id = group.group_id.clone();
            let pending = group.pending;
            let revision = group.revision.clone();
            async move { pending_page(client, request, group_id, pending, revision, reusable).await }
        })
        .collect();
    let results: Vec<PageResult> = stream::iter(tasks)
        .buffered(PENDING_CONCURRENCY)
        .collect()
        .await;

    let mut groups = Vec::with_capacity(summary.len());
    let mut next_cache = HashMap::new();
    for (group, (pending, items, fresh)) in summary.iter().zip(results) {
        if let Some(entry) = fresh {
            next_cache.insert(group.group_id.clone(), entry);
        }
        groups.push(json!({
            "group_id": group.group_id,
            "pending": pending,
            "oldest_ts": group.oldest_ts,
            "revision": group.revision,
            "items": items,
        }));
    }
    // A pair/unpair while this ran: the result belongs to the previous
    // pairing, so neither cache it nor show it (an answer tapped on it
    // would go to the new daemon with the old ids).
    if state.generation.load(Ordering::SeqCst) != generation {
        return Err(PAIRING_CHANGED.to_owned());
    }
    *lock(&state.pending_cache) = next_cache;
    Ok(json!({ "groups": groups }))
}

/// Product name and logo the user configured on the paired daemon, for
/// the app header. The logo is fetched here (with the token) and returned
/// as a size-capped `data:` URL; it is refetched only when the daemon's
/// `updated_at` changes. The OS launcher icon does not follow this.
#[tauri::command]
async fn branding(state: State<'_, AppState>) -> Result<Value, String> {
    let (pairing, generation) = current_pairing(&state)?;
    let body = send(&state.client, branding_request(&pairing)).await?;
    let Some(branding) = parse_branding(&body) else {
        return Ok(Value::Null);
    };
    {
        let cached = lock(&state.branding_cache);
        if let Some(cached) = cached.as_ref()
            && cached.updated_at == branding.updated_at
            && cached.logo_path == branding.logo_icon_path
        {
            return Ok(cached.display.clone());
        }
    }
    let logo = fetch_logo(&state.client, &pairing, &branding).await;
    let display = json!({
        "product_name": branding.product_name,
        "logo": logo,
        "updated_at": branding.updated_at,
    });
    if state.generation.load(Ordering::SeqCst) != generation {
        return Err(PAIRING_CHANGED.to_owned());
    }
    *lock(&state.branding_cache) = Some(CachedBranding {
        updated_at: branding.updated_at.clone(),
        logo_path: branding.logo_icon_path.clone(),
        display: display.clone(),
    });
    Ok(display)
}

async fn fetch_logo(
    client: &reqwest::Client,
    pairing: &Pairing,
    branding: &Branding,
) -> Option<String> {
    let request = logo_request(pairing, branding)?;
    let fetched = fetch(client, request, MAX_LOGO_BYTES).await.ok()?;
    if !fetched.status.is_success() {
        return None;
    }
    logo_data_url(logo_media_type(&fetched.content_type)?, &fetched.body)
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
    let (pairing, _) = current_pairing(&state)?;
    let answer = match (option_id, text, note) {
        (Some(option_id), None, None) => AnswerRequest::Option { option_id },
        (None, Some(text), None) => AnswerRequest::Text { text },
        (Some(option_id), None, Some(note)) => AnswerRequest::OptionWithNote { option_id, note },
        _ => return Err("answer must be an option, free text, or an option with a note".into()),
    };
    let request = answer
        .build(&pairing, &group_id, &event_id, &client_id)
        .map_err(|error| error.to_string())?;
    let response = send(&state.client, request).await?;
    // The answered item leaves the queue; drop its Group's cached page
    // so the next refresh cannot show it again under a stale revision.
    lock(&state.pending_cache).remove(&group_id);
    Ok(response)
}

/// Load the saved pairing into memory. A record that cannot be read or
/// fails validation leaves the app unpaired and explains why.
fn restore_pairing(app: &AppHandle, state: &AppState) {
    let restored = store::load(app).and_then(|record| match record {
        Some(record) => decode_pairing(&record)
            .map(Some)
            .map_err(|error| error.to_string()),
        None => Ok(None),
    });
    match restored {
        Ok(pairing) => *lock(&state.pairing) = pairing,
        Err(error) => *lock(&state.load_error) = Some(error),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState {
            pairing: Mutex::new(None),
            generation: AtomicU64::new(0),
            client: build_client(),
            pending_cache: Mutex::new(HashMap::new()),
            branding_cache: Mutex::new(None),
            load_error: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            status, pair, unpair, waiting, branding, answer
        ])
        .setup(|app| {
            restore_pairing(app.handle(), &app.state::<AppState>());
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
