use super::*;

fn ids(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn previous_host_takes_the_clicked_slot() {
    let slots = arrange(&[], &ids(&["b", "c", "d"]), "a", &[]);
    assert_eq!(slots, ids(&["b", "c", "d"]));
    let slots = arrange(&slots, &ids(&["a", "b", "d"]), "c", &[]);
    assert_eq!(slots, ids(&["b", "a", "d"]));
    let slots = arrange(&slots, &ids(&["b", "c", "d"]), "a", &[]);
    assert_eq!(slots, ids(&["b", "c", "d"]));
}

#[test]
fn only_the_space_around_thumbnails_lets_clicks_through() {
    let window = Rect {
        x: 300.0,
        y: 50.0,
        w: 1280.0,
        h: 840.0,
    };
    let layout = boxes(3, window);
    let rail = layout.rail(3, window, 110.0);
    assert!(rail.h < window.h);
    assert!(rail.y > window.y);
    for i in 0..3 {
        let top = MARGIN + layout.pitch * f64::from(i);
        assert!(layout.hit(3, LEFT + 10.0, top + 10.0));
        assert!(layout.hit(3, LEFT + 10.0, top + layout.th + 20.0));
        assert!(!layout.hit(3, 188.0, top + 10.0));
    }
    assert!(!layout.hit(3, LEFT + 10.0, 4.0));
    assert!(!layout.hit(3, LEFT + 10.0, rail.h - 4.0));
}

#[test]
fn a_click_opens_the_named_host_even_after_the_list_changed() {
    let key = stable_id("c");
    assert_eq!(pick(&ids(&["b", "c", "d"]), &key).as_deref(), Some("c"));
    assert_eq!(pick(&ids(&["c"]), &key).as_deref(), Some("c"));
    assert_eq!(pick(&ids(&["b", "d"]), &key), None);
}

#[test]
fn removed_and_added_hosts_keep_the_rest_in_place() {
    let slots = ids(&["b", "c", "d"]);
    assert_eq!(
        arrange(&slots, &ids(&["b", "d"]), "a", &[]),
        ids(&["b", "d"])
    );
    assert_eq!(
        arrange(&slots, &ids(&["b", "c", "d", "e"]), "a", &[]),
        ids(&["b", "c", "d", "e"])
    );
    // 当前主机被移除并回到本机。
    assert_eq!(
        arrange(&ids(&["a", "b"]), &ids(&["b"]), "a", &[]),
        ids(&["b"])
    );
}

#[test]
fn dragged_order_survives_restart_switching_and_late_hosts() {
    let saved = ids(&["d", "b", "c"]);
    let start = |others: &[&str], active| arrange(&[], &ids(others), active, &saved);
    assert_eq!(start(&["b", "c", "d"], "a"), saved);
    // 重启后停在另一台主机上，排序时的当前主机补它的位置。
    assert_eq!(start(&["a", "c", "d"], "b"), ids(&["d", "a", "c"]));
    // 晚出现的主机回到自己的位置，新加的排在最后。
    let slots = start(&["c"], "a");
    let slots = arrange(&slots, &ids(&["b", "c", "d", "e"]), "a", &saved);
    assert_eq!(slots, ids(&["d", "b", "c", "e"]));
    // 切换主机仍然只换点中的位置。
    let slots = arrange(&slots, &ids(&["a", "b", "c", "e"]), "d", &saved);
    assert_eq!(slots, ids(&["a", "b", "c", "e"]));
}

#[test]
fn reorder_needs_exactly_the_hosts_on_screen() {
    let slots = ids(&["b", "c", "d"]);
    let keys = |raw: &[&str]| {
        raw.iter()
            .map(|s| stable_id(s))
            .collect::<Vec<_>>()
            .join(",")
    };
    assert_eq!(
        reorder(&slots, &keys(&["d", "b", "c"])),
        Some(ids(&["d", "b", "c"]))
    );
    assert_eq!(reorder(&slots, &keys(&["d", "b"])), None);
    assert_eq!(reorder(&slots, &keys(&["d", "b", "b"])), None);
    assert_eq!(reorder(&slots, &keys(&["d", "b", "x"])), None);
}

#[test]
fn thumbnails_shrink_to_fit_the_window() {
    let window = Rect {
        x: 0.0,
        y: 0.0,
        w: 1280.0,
        h: 840.0,
    };
    assert_eq!(boxes(3, window).tw, THUMB_WIDTH);
    for count in 1..=6 {
        let layout = boxes(count, window);
        assert!(layout.top + layout.pitch * count as f64 <= window.h + CAPTION);
    }
    assert!(boxes(9, window).tw < THUMB_WIDTH);
}

#[test]
fn docks_only_when_the_left_side_has_room() {
    let at = |x| Rect {
        x,
        y: 0.0,
        w: 1280.0,
        h: 840.0,
    };
    assert_eq!(dock(at(300.0), 0.0), (110.0, true));
    assert_eq!(dock(at(40.0), 0.0), (0.0, false));
    // 副屏在主屏左侧时坐标为负。
    assert_eq!(dock(at(-1500.0), -1920.0), (-1690.0, true));
}
