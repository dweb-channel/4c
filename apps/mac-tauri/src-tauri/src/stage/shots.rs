//! Background thumbnail capture, freshness checks, and hover prefetching.

use super::*;

/// 更新其他主机的缩略图。没打开过的先在后台打开，逐台进行。
pub(super) fn refresh(app: &AppHandle, state: &AppState) {
    if app.state::<Stage>().refreshing.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    let state = state.clone();
    tauri::async_runtime::spawn(async move {
        let slots = app.state::<Stage>().data().slots.clone();
        for id in slots {
            if state.quitting.load(Ordering::SeqCst) || !enabled(&state) {
                break;
            }
            refresh_one(&app, &state, &id).await;
            redraw(&app);
        }
        app.state::<Stage>()
            .refreshing
            .store(false, Ordering::SeqCst);
    });
}

pub(super) async fn refresh_one(app: &AppHandle, state: &AppState, id: &str) {
    if let Some(window) = app.get_webview_window(&pool_window_label_for_host(id)) {
        if state.pool().active_host_id() != id && painted(&window).await {
            shoot(app, &window, id, BACKGROUND_TIMEOUT).await;
        }
        return;
    }
    if id == LOCAL_HOST_ID {
        return;
    }
    {
        let stage = app.state::<Stage>();
        let mut inner = stage.data();
        if inner.tried.get(id).is_some_and(|at| at.elapsed() < RETRY) {
            return;
        }
        inner.tried.insert(id.to_owned(), Instant::now());
    }
    let Ok((window, kept)) = crate::workspace_switcher::preload_host(app, state, id).await else {
        return;
    };
    let mut ready = false;
    for _ in 0..24 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        ready = painted(&window).await;
        if ready {
            break;
        }
    }
    if ready {
        // 列表和消息在首屏之后才到。
        tokio::time::sleep(Duration::from_millis(1500)).await;
        shoot(app, &window, id, BACKGROUND_TIMEOUT).await;
    }
    if !ready || !kept {
        crate::workspace_switcher::discard_preload(app, state, id).await;
    }
    eprintln!("[4c-mac-tauri] 后台打开主机：页面就绪 {ready}，保留 {kept}");
}

/// 页面是否已经有内容，避免截到空白页。
pub(super) async fn painted(window: &WebviewWindow) -> bool {
    let (tx, mut rx) = mpsc::channel(1);
    let asked = window.eval_with_callback(
        "document.readyState === 'complete' && (document.body?.innerText.trim().length ?? 0) > 8",
        move |raw| {
            let _ = tx.try_send(raw == "true");
        },
    );
    asked.is_ok()
        && matches!(
            tokio::time::timeout(Duration::from_secs(1), rx.recv()).await,
            Ok(Some(true))
        )
}

pub(super) async fn snapshot(
    window: &WebviewWindow,
    width: Option<f64>,
    limit: Duration,
) -> Option<Arc<str>> {
    let (tx, rx) = oneshot::channel();
    webview_snapshot::capture(window, width, move |jpeg| {
        let _ = tx.send(jpeg);
    })
    .ok()?;
    let jpeg = tokio::time::timeout(limit, rx).await.ok()?.ok()??;
    let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
    Some(format!("data:image/jpeg;base64,{data}").into())
}

/// 截下这台主机当前的画面。
pub(super) async fn shoot(app: &AppHandle, window: &WebviewWindow, id: &str, limit: Duration) {
    // 动画首尾要和真窗口对得上，用原尺寸。
    let (full, small) = tokio::join!(
        snapshot(window, None, limit),
        snapshot(window, Some(THUMB_WIDTH * 1.5), limit)
    );
    if full.is_some() {
        app.state::<Stage>().data().shots.insert(
            id.to_owned(),
            Shot {
                full,
                small,
                taken: Some(Instant::now()),
            },
        );
    }
}

pub(super) fn prefetch(app: &AppHandle, state: &AppState, parent: &WebviewWindow) {
    let id = {
        let pool = state.pool();
        if pool.active_window_label() != parent.label() {
            return;
        }
        pool.active_host_id().to_owned()
    };
    let stage = app.state::<Stage>();
    let recent = stage
        .data()
        .shots
        .get(&id)
        .is_some_and(|shot| shot.within(SHOT_REFRESH));
    if recent || stage.shooting.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    let parent = parent.clone();
    tauri::async_runtime::spawn(async move {
        shoot(&app, &parent, &id, BACKGROUND_TIMEOUT).await;
        app.state::<Stage>().shooting.store(false, Ordering::SeqCst);
    });
}
