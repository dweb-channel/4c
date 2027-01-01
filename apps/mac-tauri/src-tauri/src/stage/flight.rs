//! Transparent transition-flight animation window for switching hosts.

use super::*;

/// 正在播放的切换动画。
pub(crate) struct Flight {
    app: AppHandle,
    from: WebviewWindow,
    rail: WebviewWindow,
    early: Option<Early>,
}

/// 记下离开时的画面并开始动画。返回 `None` 时直接切换即可。
pub(crate) async fn begin(
    app: &AppHandle,
    state: &AppState,
    from: &WebviewWindow,
    from_id: &str,
    to_id: &str,
) -> Option<Flight> {
    let stage = app.state::<Stage>();
    if from_id == to_id
        || !enabled(state)
        || !from.is_visible().unwrap_or(false)
        || from.is_minimized().unwrap_or(true)
    {
        return None;
    }
    // 缩略图没显示时没有起点，直接切换更干净。
    let rail = {
        let inner = stage.data();
        inner.rail.as_ref().filter(|r| r.shown)?.label.clone()
    };
    let rail = app.get_webview_window(&rail)?;
    let started = Instant::now();
    let fresh = stage
        .data()
        .shots
        .get(from_id)
        .is_some_and(|shot| shot.within(SHOT_FRESH));
    if !fresh {
        shoot(app, from, from_id, STEP_TIMEOUT).await;
    }
    if from.is_fullscreen().unwrap_or(false) || stage.waiting.load(Ordering::SeqCst) > 1 {
        return None;
    }
    let window = frame(from)?;
    let play = app.get_webview_window(PLAY_LABEL)?;
    let (rail_x, _) = dock(window, screen_left(from));
    let origin = (rail_x.min(window.x) - PAD, window.y - PAD);
    let size = (window.x + window.w + PAD - origin.0, window.h + PAD * 2.0);
    let point = pointer(app).zip(frame(&rail));
    let (rev, index, script) = {
        let mut inner = stage.data();
        let index = inner.slots.iter().position(|id| id == to_id)?;
        // 当前主机不在左侧显示时，没有位置可以缩回去。
        if inner
            .hosts
            .iter()
            .any(|h| h.id == from_id && h.stage_hidden)
        {
            return None;
        }
        inner.rev += 1;
        let layout = boxes(inner.slots.len(), window);
        let mut view = serde_json::json!({ "box": layout, "index": index });
        view["flat"] = point
            .is_some_and(|((x, y), area)| {
                let (x, y) = (x - area.x, y - area.y);
                layout.hit(inner.slots.len(), x, y)
                    && ((y - MARGIN + 12.0) / layout.pitch).floor() == index as f64
            })
            .into();
        let side = |id: &str| {
            serde_json::json!({
                "name": inner.hosts.iter().find(|h| h.id == id).map(|h| h.label.as_str()).unwrap_or("4C"),
                "image": inner.shots.get(id).and_then(|s| s.full.as_deref()),
            })
        };
        view["rev"] = inner.rev.into();
        view["from"] = side(from_id);
        view["to"] = side(to_id);
        view["rail"] = serde_json::json!({ "x": rail_x - origin.0, "y": PAD });
        view["main"] = serde_json::json!({ "x": window.x - origin.0, "y": PAD, "w": window.w, "h": window.h, "r": CORNER });
        (inner.rev, index, format!("prepare({view})"))
    };
    let (tx, mut rx) = mpsc::channel(1);
    *stage.reply.lock().unwrap_or_else(|p| p.into_inner()) = Some((rev, tx));
    let _ = play.eval("clear()");
    let _ = play.set_size(LogicalSize::new(size.0, size.1));
    let _ = play.set_position(LogicalPosition::new(origin.0, origin.1));
    let _ = play.show();
    let _ = play.eval(script);
    let ready = matches!(
        tokio::time::timeout(STEP_TIMEOUT, rx.recv()).await,
        Ok(Some(true))
    );
    eprintln!(
        "[4c-mac-tauri] 切换动画准备 {} ms，画面已提前截好 {fresh}，可播放 {ready}",
        started.elapsed().as_millis(),
    );
    if !ready {
        stage.reply.lock().unwrap_or_else(|p| p.into_inner()).take();
        let _ = play.hide();
        return None;
    }
    // 缩略图栏留在原处，只有点中的那张飞出去。
    let _ = webview_snapshot::follow(&rail, None);
    let _ = rail.eval(format!("lift({index})"));
    let _ = play.eval("go()");
    let _ = from.hide();
    let early = app
        .get_webview_window(&pool_window_label_for_host(to_id))
        .map(|to| Early::new(from, to));
    let flown = Instant::now();
    // 新窗口在动画期间就画好，落地时不用再等。
    let (landed, ()) = tokio::join!(tokio::time::timeout(FLIGHT_LIMIT, rx.recv()), async {
        if let Some(early) = &early {
            drawn(&early.0).await;
        }
    });
    eprintln!(
        "[4c-mac-tauri] 切换动画播放 {} ms，按时落地 {}",
        flown.elapsed().as_millis(),
        landed.is_ok()
    );
    stage.reply.lock().unwrap_or_else(|p| p.into_inner()).take();
    Some(Flight {
        app: app.clone(),
        from: from.clone(),
        rail,
        early,
    })
}

/// 动画播放时，新窗口已在同一位置以几乎透明的状态开始绘制，落地时不会闪白或重新排版。
struct Early(WebviewWindow);

impl Early {
    fn new(from: &WebviewWindow, to: WebviewWindow) -> Self {
        let _ = webview_snapshot::set_alpha(&to, 0.01);
        if let Some((position, size)) = crate::workspace_switcher::capture_logical_geometry(from) {
            let _ = to.set_size(size);
            let _ = to.set_position(position);
        }
        let _ = to.show();
        Self(to)
    }
}

impl Drop for Early {
    /// 无论切换成功与否，都不能留下看不见的窗口。
    fn drop(&mut self) {
        let _ = webview_snapshot::set_alpha(&self.0, 1.0);
    }
}

/// 等页面真正画出两帧。
async fn drawn(window: &WebviewWindow) {
    let _ = window.eval(
        "window.__cccc4cDrawn = false; requestAnimationFrame(() => requestAnimationFrame(() => { window.__cccc4cDrawn = true; }))",
    );
    let started = Instant::now();
    while started.elapsed() < PAINT_LIMIT {
        let (tx, mut rx) = mpsc::channel(1);
        let asked = window.eval_with_callback("window.__cccc4cDrawn === true", move |raw| {
            let _ = tx.try_send(raw == "true");
        });
        if asked.is_err()
            || matches!(
                tokio::time::timeout(PAINT_LIMIT, rx.recv()).await,
                Ok(Some(true))
            )
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(12)).await;
    }
}

impl Flight {
    /// 露出真窗口。切换失败时先把原窗口放回来。
    pub(crate) async fn land(self, switched: bool) {
        if !switched {
            if let Some(early) = &self.early {
                let _ = early.0.hide();
            }
            let _ = self.from.show();
            let _ = self.from.set_focus();
            let _ = webview_snapshot::follow(&self.rail, Some(&self.from));
            let _ = self.rail.eval("lift(-1)");
        }
        let ready = self.early.is_some() && switched;
        drop(self.early);
        let Some(play) = self.app.get_webview_window(PLAY_LABEL) else {
            return;
        };
        let state = self.app.state::<AppState>().inner().clone();
        let label = state.pool().active_window_label();
        if let Some(window) = self.app.get_webview_window(&label) {
            tokio::join!(drawn(&self.rail), async {
                if !ready {
                    drawn(&window).await;
                }
            });
        }
        let _ = play.eval("finish()");
        tokio::time::sleep(Duration::from_millis(95)).await;
        let _ = play.eval("clear()");
        let _ = play.hide();
    }
}
