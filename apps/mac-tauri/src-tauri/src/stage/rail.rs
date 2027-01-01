//! Stage thumbnail rail child-window lifecycle, edge reveal, and click handling.

use super::*;

pub(super) fn build(
    app: &AppHandle,
    label: &str,
    parent: Option<&WebviewWindow>,
    script: &str,
) -> tauri::Result<WebviewWindow> {
    let url = Url::parse(STAGE_URL).map_err(|_| tauri::Error::WebviewNotFound)?;
    let handle = app.clone();
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::CustomProtocol(url))
        .initialization_script(script)
        .on_navigation(move |url| {
            if url.scheme() == "cccc-shell" {
                receive(&handle, url);
                return false;
            }
            url.as_str() == STAGE_URL
        })
        .title("4C 主机")
        .inner_size(RAIL_WIDTH, 200.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .focusable(false)
        .focused(false)
        .accept_first_mouse(true)
        .skip_taskbar(true)
        .visible(false);
    builder = match parent {
        Some(parent) => builder.parent(parent)?,
        None => builder.always_on_top(true),
    };
    builder.build()
}

/// 让缩略图栏跟着当前窗口。切换主机时沿用同一个栏，不重建，避免闪动。
pub(super) fn attach(app: &AppHandle, parent: &WebviewWindow) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let Some(window) = frame(parent) else { return };
    let stage = app.state::<Stage>();
    watch(app, parent);
    let existing = stage
        .data()
        .rail
        .as_ref()
        .map(|r| (r.label.clone(), r.parent == parent.label(), r.shown));
    if let Some((label, same, shown)) = existing {
        if let Some(rail) = app.get_webview_window(&label) {
            if !same {
                if let Some(rail) = stage.data().rail.as_mut() {
                    rail.parent = parent.label().to_owned();
                }
                let _ = webview_snapshot::follow(&rail, Some(parent));
                // 跟随新窗口时系统会把它显示出来。
                let _ = if shown { rail.show() } else { rail.hide() };
            }
            place(app, parent);
            return;
        }
        stage.data().rail = None;
    }
    let (x, docked) = dock(window, screen_left(parent));
    let area;
    let (label, script) = {
        let mut inner = stage.data();
        let layout = boxes(inner.slots.len(), window);
        area = layout.rail(inner.slots.len(), window, x);
        let mut view = payload(&inner, layout.in_rail());
        inner.last = view.clone();
        view["away"] = (!docked).into();
        (
            format!("{LABEL_PREFIX}{}", NEXT.fetch_add(1, Ordering::Relaxed)),
            format!(
                "window.__stage = {view}; window.__look = {};",
                inner.look.json()
            ),
        )
    };
    let rail = match build(app, &label, Some(parent), &script) {
        Ok(rail) => rail,
        Err(err) => {
            eprintln!("[4c-mac-tauri] 无法显示主机缩略图: {err}");
            return;
        }
    };
    let _ = rail.set_size(LogicalSize::new(area.w, area.h));
    let _ = rail.set_position(LogicalPosition::new(area.x, area.y));
    if docked {
        let _ = rail.show();
    }
    stage.data().rail = Some(Rail {
        label: label.clone(),
        parent: parent.label().to_owned(),
        docked,
        shown: docked,
        through: false,
        held: false,
    });
}

/// 当前窗口移动或缩放时，缩略图栏跟着调整。每个窗口只监听一次。
pub(super) fn watch(app: &AppHandle, parent: &WebviewWindow) {
    let label = parent.label().to_owned();
    if !app.state::<Stage>().data().watched.insert(label.clone()) {
        return;
    }
    let handle = app.clone();
    let owner = parent.clone();
    parent.on_window_event(move |event| {
        // 移动窗口可能在同一线程再次触发事件，等本次回调返回后再处理。
        let app = handle.clone();
        let label = label.clone();
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                let owner = owner.clone();
                tauri::async_runtime::spawn(async move {
                    let main = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        let current = main
                            .state::<Stage>()
                            .data()
                            .rail
                            .as_ref()
                            .is_some_and(|r| r.parent == label);
                        if current {
                            place(&main, &owner);
                        }
                    });
                });
            }
            WindowEvent::Destroyed => {
                tauri::async_runtime::spawn(async move {
                    app.state::<Stage>().data().watched.remove(&label);
                });
            }
            _ => {}
        }
    });
}

pub(super) fn place(app: &AppHandle, parent: &WebviewWindow) {
    let Some(window) = frame(parent) else { return };
    let stage = app.state::<Stage>();
    let (x, docked) = dock(window, screen_left(parent));
    let area;
    let (label, script, before) = {
        let mut inner = stage.data();
        let layout = boxes(inner.slots.len(), window);
        area = layout.rail(inner.slots.len(), window, x);
        // 内容没变就不打扰页面。
        let mut view = payload(&inner, layout.in_rail());
        let changed = view != inner.last;
        if changed {
            inner.last = view.clone();
        }
        let Some(rail) = inner.rail.as_mut() else {
            return;
        };
        let before = rail.docked;
        rail.docked = docked;
        if docked != before {
            rail.shown = docked;
        }
        view["away"] = (!rail.shown).into();
        let script = changed.then(|| format!("render({view})"));
        (rail.label.clone(), script, before)
    };
    let Some(rail) = app.get_webview_window(&label) else {
        return;
    };
    if let Some(script) = script {
        let _ = rail.eval(script);
    }
    let now = frame(&rail);
    if now.is_none_or(|r| (r.h - area.h).abs() > 0.5) {
        let _ = rail.set_size(LogicalSize::new(area.w, area.h));
    }
    if now.is_none_or(|r| (r.x - area.x).abs() > 0.5 || (r.y - area.y).abs() > 0.5) {
        let _ = rail.set_position(LogicalPosition::new(area.x, area.y));
    }
    if docked != before {
        reveal(app, &label, docked);
    }
}

pub(super) fn reveal(app: &AppHandle, label: &str, on: bool) {
    let Some(rail) = app.get_webview_window(label) else {
        return;
    };
    if on {
        let _ = rail.show();
        // 系统隐藏子窗口时会断开它和主窗口的关系，重新显示后要接回去，否则拖动时跟不上。
        let parent = app
            .state::<Stage>()
            .data()
            .rail
            .as_ref()
            .filter(|r| r.label == label)
            .map(|r| r.parent.clone());
        if let Some(parent) = parent
            .and_then(|label| app.get_webview_window(&label))
            .filter(|parent| parent.is_visible().unwrap_or(false))
        {
            let _ = webview_snapshot::follow(&rail, Some(&parent));
        }
        let _ = rail.eval("reveal(true)");
        return;
    }
    let _ = rail.eval("reveal(false)");
    let app = app.clone();
    let label = label.to_owned();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(210)).await;
        let main = app.clone();
        let _ = app.run_on_main_thread(move || {
            let gone = main
                .state::<Stage>()
                .data()
                .rail
                .as_ref()
                .is_some_and(|r| r.label == label && !r.shown);
            if gone && let Some(rail) = main.get_webview_window(&label) {
                let _ = rail.hide();
            }
        });
    });
}

/// 悬停效果、空白处点穿和边缘滑出。4C 不在最前面时只处理点穿。
pub(super) async fn follow(app: AppHandle) {
    // 缩略图会朝鼠标倾斜，要跟得上屏幕刷新。
    const INSIDE: Duration = Duration::from_millis(16);
    const NEAR: Duration = Duration::from_millis(60);
    const FAR: Duration = Duration::from_millis(200);
    const IDLE: Duration = Duration::from_millis(1000);
    let mut left_at: Option<Instant> = None;
    let mut hovering = false;
    // 先让当前主机的页面加载完。
    let mut refreshed = Instant::now();
    let mut wait = Duration::from_secs(2);
    let mut looked: Option<Instant> = None;
    loop {
        let state = app.state::<AppState>().inner().clone();
        let rail = {
            let stage = app.state::<Stage>();
            let inner = stage.data();
            if inner.rail.is_none() || state.quitting.load(Ordering::SeqCst) {
                stage.following.store(false, Ordering::SeqCst);
                return;
            }
            inner
                .rail
                .as_ref()
                .map(|r| {
                    (
                        r.label.clone(),
                        r.parent.clone(),
                        r.docked,
                        r.shown,
                        r.through,
                        r.held,
                    )
                })
                .map(|r| (r, inner.slots.len()))
        };
        let Some(((label, parent, docked, shown, through, held), count)) = rail else {
            return;
        };
        let (Some(rail), Some(parent)) = (
            app.get_webview_window(&label),
            app.get_webview_window(&parent),
        ) else {
            tokio::time::sleep(IDLE).await;
            continue;
        };
        let front = parent.is_focused().unwrap_or(false);
        if !front && !shown {
            tokio::time::sleep(IDLE).await;
            continue;
        }
        if front && refreshed.elapsed() >= wait {
            refreshed = Instant::now();
            wait = SHOTS_EVERY;
            refresh(&app, &state);
        }
        if front && looked.is_none_or(|at| at.elapsed() > Duration::from_secs(2)) {
            looked = Some(Instant::now());
            follow_look(&app, &parent).await;
        }
        let (Some(point), Some(area), Some(window)) = (pointer(&app), frame(&rail), frame(&parent))
        else {
            tokio::time::sleep(IDLE).await;
            continue;
        };
        let (x, y) = (point.0 - area.x, point.1 - area.y);
        let inside = (0.0..area.w).contains(&x) && (0.0..area.h).contains(&y);
        // 点击默认由缩略图接收。只有确认停在空白处时才放行，避免快速点击落空。
        let blank = shown && inside && !held && !boxes(count, window).hit(count, x, y);
        if blank != through && rail.set_ignore_cursor_events(blank).is_ok() {
            let stage = app.state::<Stage>();
            let mut inner = stage.data();
            if let Some(rail) = inner.rail.as_mut().filter(|r| r.label == label) {
                rail.through = blank;
            }
        }
        if front && !docked {
            let wanted = if shown {
                if inside || held {
                    left_at = None;
                    true
                } else {
                    left_at.get_or_insert_with(Instant::now).elapsed() < Duration::from_millis(300)
                }
            } else {
                left_at = None;
                // 屏幕左边缘整段都能唤出，不必对准缩略图的高度。
                (0.0..3.0).contains(&x) && (window.y..window.y + window.h).contains(&point.1)
            };
            if wanted != shown {
                let handle = app.clone();
                let label = label.clone();
                let _ = app.run_on_main_thread(move || {
                    {
                        let stage = handle.state::<Stage>();
                        let mut inner = stage.data();
                        match inner.rail.as_mut() {
                            Some(rail) if rail.label == label && !rail.docked => {
                                rail.shown = wanted;
                            }
                            _ => return,
                        }
                    }
                    reveal(&handle, &label, wanted);
                });
            }
        }
        let over = shown && inside;
        if over || hovering {
            let _ = rail.eval(format!("hover({x}, {y})"));
        }
        hovering = over;
        if hovering && front {
            prefetch(&app, &state, &parent);
        }
        let near = (-120.0..area.w + 120.0).contains(&x);
        tokio::time::sleep(if over {
            INSIDE
        } else if near || (front && shown && !docked) {
            NEAR
        } else {
            FAR
        })
        .await;
    }
}

/// 换主题后，缩略图栏跟着换颜色。
pub(super) async fn follow_look(app: &AppHandle, parent: &WebviewWindow) {
    let Some(look) = crate::look::read(parent).await else {
        return;
    };
    let stage = app.state::<Stage>();
    let label = {
        let mut inner = stage.data();
        if inner.look == look {
            return;
        }
        inner.look = look.clone();
        inner.rail.as_ref().map(|r| r.label.clone())
    };
    for label in label.into_iter().chain([PLAY_LABEL.to_owned()]) {
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.eval(format!("look({})", look.json()));
        }
    }
}

/// 鼠标位置，和窗口位置使用同一套逻辑坐标。
pub(super) fn pointer(app: &AppHandle) -> Option<(f64, f64)> {
    let scale = app.primary_monitor().ok().flatten()?.scale_factor();
    let at = app.cursor_position().ok()?.to_logical::<f64>(scale);
    Some((at.x, at.y))
}

pub(super) fn receive(app: &AppHandle, url: &Url) {
    if url.host_str() != Some("stage") {
        return;
    }
    let query = |key: &str| {
        url.query_pairs()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.into_owned())
    };
    let stage = app.state::<Stage>();
    match url.path() {
        "/open" => {
            let id = query("key").and_then(|key| pick(&stage.data().slots, &key));
            let Some(id) = id else { return };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<AppState>().inner().clone();
                let clicked = Instant::now();
                if let Err(err) = crate::workspace_switcher::switch_to_host(&app, &state, &id).await
                {
                    eprintln!("[4c-mac-tauri] 切换主机失败: {err}");
                    if let Some(window) =
                        app.get_webview_window(&state.pool().active_window_label())
                    {
                        crate::window_chrome::show_host_switch_error(&window, &err);
                    }
                } else {
                    eprintln!(
                        "[4c-mac-tauri] 点缩略图切换主机用时 {} ms",
                        clicked.elapsed().as_millis()
                    );
                }
            });
        }
        "/hold" | "/release" => {
            if let Some(rail) = stage.data().rail.as_mut() {
                rail.held = url.path() == "/hold";
            }
        }
        "/order" => {
            let next = {
                let mut inner = stage.data();
                if let Some(rail) = inner.rail.as_mut() {
                    rail.held = false;
                }
                let next = query("keys").and_then(|keys| reorder(&inner.slots, &keys));
                match &next {
                    Some(next) => inner.slots = next.clone(),
                    // 页面已经先换了位置，重发一次让它回到实际顺序。
                    None => inner.last = serde_json::Value::Null,
                }
                next
            };
            if let Some(next) = next {
                let saved = app
                    .state::<AppState>()
                    .config
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .update(|c| {
                        c.host_stage_order = next;
                        Ok(())
                    });
                if let Err(err) = saved {
                    eprintln!("[4c-mac-tauri] 无法保存主机缩略图顺序: {err}");
                }
            }
            redraw(app);
        }
        "/hide" => {
            let Some(id) = query("key").and_then(|key| pick(&stage.data().slots, &key)) else {
                return;
            };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<AppState>().inner().clone();
                let window = app.get_webview_window(&state.pool().active_window_label());
                match (set_host_shown(&app, &state, &id, false), window) {
                    (Ok(()), Some(window)) => crate::window_chrome::show_notice(
                        &window,
                        "已从左侧隐藏，可在「管理主机」里恢复",
                    ),
                    (Err(err), Some(window)) => {
                        crate::window_chrome::show_host_switch_error(&window, &err);
                    }
                    _ => {}
                }
            });
        }
        // 页面加载期间推送的内容会丢失，准备好后再完整发一次。
        "/loaded" => {
            let look = {
                let mut inner = stage.data();
                inner.last = serde_json::Value::Null;
                inner.look.json()
            };
            for (label, window) in app.webview_windows() {
                if label.starts_with(LABEL_PREFIX) {
                    let _ = window.eval(format!("look({look})"));
                }
            }
            redraw(app);
        }
        path @ ("/ready" | "/landed" | "/skip") => {
            let Some(rev) = query("rev").and_then(|v| v.parse::<u64>().ok()) else {
                return;
            };
            let reply = stage.reply.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((wanted, tx)) = reply.as_ref()
                && *wanted == rev
            {
                let _ = tx.try_send(path != "/skip");
            }
        }
        _ => {}
    }
}

pub(super) fn pick(slots: &[String], key: &str) -> Option<String> {
    slots.iter().find(|id| stable_id(id) == key).cloned()
}

pub(super) fn redraw(app: &AppHandle) {
    let app = app.clone();
    // 可能正在页面回调里，等它返回再处理。
    tauri::async_runtime::spawn(async move {
        let main = app.clone();
        let _ = app.run_on_main_thread(move || {
            let parent = main
                .state::<Stage>()
                .data()
                .rail
                .as_ref()
                .map(|r| r.parent.clone());
            if let Some(parent) = parent.and_then(|label| main.get_webview_window(&label)) {
                place(&main, &parent);
            }
        });
    });
}
