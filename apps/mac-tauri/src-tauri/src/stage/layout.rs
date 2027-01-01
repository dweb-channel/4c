//! Stage rail geometry, slot ordering, and webview payload helpers.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct Boxes {
    pub(super) tw: f64,
    pub(super) th: f64,
    pub(super) pitch: f64,
    pub(super) top: f64,
    pub(super) left: f64,
}

impl Boxes {
    /// 缩略图栏自己的窗口从第一张上方一点开始。
    pub(super) fn in_rail(self) -> Self {
        Self {
            top: MARGIN,
            ..self
        }
    }

    pub(super) fn rail(self, count: usize, window: Rect, x: f64) -> Rect {
        let count = count.max(1) as f64;
        Rect {
            x,
            y: window.y + self.top - MARGIN,
            w: RAIL_WIDTH,
            h: count * self.pitch - CAPTION + NAME_BOTTOM + MARGIN * 2.0,
        }
    }

    /// 坐标以缩略图栏窗口为准。
    pub(super) fn hit(self, count: usize, x: f64, y: f64) -> bool {
        let y = y - MARGIN;
        (self.left - 8.0..=self.left + self.tw + 12.0).contains(&x)
            && y >= -12.0
            && y < count as f64 * self.pitch - 12.0
            && (y + 12.0) % self.pitch <= self.th + NAME_BOTTOM + 12.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
}

#[derive(Serialize)]
struct Item<'a> {
    /// 点击时用来认主机，列表怎么变都不会点错。
    key: String,
    name: &'a str,
    count: usize,
    online: bool,
    shot: Option<&'a str>,
}

/// 点中的位置让给刚离开的主机，其余位置不动，避免每次切换都重新找。
/// `saved` 是用户拖动排好的顺序，刚启动或主机重新出现时按它归位。
pub(super) fn arrange(
    slots: &[String],
    others: &[String],
    active: &str,
    saved: &[String],
) -> Vec<String> {
    let slots = if slots.is_empty() { saved } else { slots };
    let mut fresh: Vec<&String> = others.iter().filter(|id| !slots.contains(id)).collect();
    // 排序里没有的主机，就是排序时正在使用的那台，优先补当前主机空出的位置。
    fresh.sort_by_key(|id| saved.contains(id));
    let mut fresh = fresh.into_iter();
    let mut next: Vec<String> = slots
        .iter()
        .filter_map(|id| {
            if id == active {
                fresh.next().cloned()
            } else {
                others.contains(id).then(|| id.clone())
            }
        })
        .collect();
    let rank = |id: &String| saved.iter().position(|s| s == id);
    for id in fresh {
        let at = rank(id)
            .and_then(|mine| {
                next.iter()
                    .position(|other| rank(other).is_some_and(|r| r > mine))
            })
            .unwrap_or(next.len());
        next.insert(at, id.clone());
    }
    next
}

/// 按页面给出的顺序重排。拖动期间主机有增减时返回 `None`，保持原样。
pub(super) fn reorder(slots: &[String], keys: &str) -> Option<Vec<String>> {
    let next: Vec<String> = keys
        .split(',')
        .map(|key| pick(slots, key))
        .collect::<Option<_>>()?;
    let unique: HashSet<&String> = next.iter().collect();
    (next.len() == slots.len() && unique.len() == slots.len()).then_some(next)
}

/// 按窗口高度排缩略图，放不下时一起缩小。
pub(super) fn boxes(count: usize, window: Rect) -> Boxes {
    let ratio = (window.h / window.w).clamp(0.5, 1.2);
    let count = count.max(1) as f64;
    let room = (window.h / count - CAPTION) / ratio;
    let tw = THUMB_WIDTH.min(room).max(MIN_THUMB_WIDTH).round();
    let th = (tw * ratio).round();
    let pitch = th + CAPTION;
    Boxes {
        tw,
        th,
        pitch,
        top: ((window.h - count * pitch + CAPTION - 30.0) / 2.0)
            .max(0.0)
            .round(),
        left: LEFT,
    }
}

/// 缩略图栏的横坐标，以及窗口左边是否放得下。
pub(super) fn dock(window: Rect, screen_left: f64) -> (f64, bool) {
    let x = window.x - RAIL_WIDTH;
    (x.max(screen_left), x >= screen_left)
}

pub(super) fn frame(window: &WebviewWindow) -> Option<Rect> {
    let scale = window.scale_factor().ok().filter(|s| *s > 0.0)?;
    let at = window.outer_position().ok()?.to_logical::<f64>(scale);
    let size = window.outer_size().ok()?.to_logical::<f64>(scale);
    (size.width > 0.0 && size.height > 0.0).then_some(Rect {
        x: at.x,
        y: at.y,
        w: size.width,
        h: size.height,
    })
}

pub(super) fn screen_left(window: &WebviewWindow) -> f64 {
    window
        .current_monitor()
        .ok()
        .flatten()
        .map(|m| m.position().to_logical::<f64>(m.scale_factor()).x)
        .unwrap_or(0.0)
}

pub(super) fn payload(inner: &Inner, layout: Boxes) -> serde_json::Value {
    let hosts: Vec<_> = inner
        .slots
        .iter()
        .filter_map(|id| inner.hosts.iter().find(|h| h.id == *id))
        .map(|host| Item {
            key: stable_id(&host.id),
            name: &host.label,
            count: host.urgent_count,
            online: host.online,
            shot: inner.shots.get(&host.id).and_then(|s| s.small.as_deref()),
        })
        .collect();
    serde_json::json!({ "hosts": hosts, "box": layout })
}
