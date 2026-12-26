//! macOS 顶部菜单栏动态图标渲染器：
//! - 主体为与 `web/src/features/chet/ChetHead.tsx` 一致的 16×16 **实心**像素 Chet（实心圆盘 + 透明镂空双 2×2 方眼）
//! - `urgent_count == 0` 时作为 macOS Template 图标（40×44 @2x，系统自动随浅/深菜单栏变色，双眼透出菜单栏底色）
//! - `urgent_count > 0` 时在右上角叠加 `#007AFF` 系统蓝 4×4 超采样抗锯齿圆形/胶囊数字角标（`1`..`99+`），
//!   并在角标外缘切出干净透明月牙隔离缝，既自然嵌入 Chet 右上角又完全不遮挡右眼。

use std::process::Command;

use tauri::image::Image;

/// Retina `@2x` 菜单栏画布固定高度（22pt × 2 = 44px）。
pub const TRAY_CANVAS_HEIGHT: u32 = 44;
/// 无角标时的紧凑画布宽度（20pt × 2 = 40px，不占多余菜单栏横向留白）。
pub const TRAY_IDLE_WIDTH: u32 = 40;

/// 渲染结果：包含 RGBA 图像与是否启用 macOS Template 渲染模式。
pub struct RenderedTrayIcon {
    pub image: Image<'static>,
    pub is_template: bool,
}

/// 供 `tray.rs` 调用的入口：按当前待处理计数与系统深浅外观生成托盘图标。
pub fn render_tray_icon(urgent_count: usize, dark_menu_bar: bool) -> RenderedTrayIcon {
    let (rgba, width, height) = render_tray_rgba(urgent_count, dark_menu_bar);
    let image = Image::new_owned(rgba, width, height);
    RenderedTrayIcon {
        image,
        is_template: urgent_count == 0,
    }
}

/// 检测 macOS 当前是否处于深色外观（无角标时系统自带 Template 适配；仅在显示彩色蓝标时用于匹配 Chet 墨色）。
pub fn detect_dark_menu_bar() -> bool {
    #[cfg(target_os = "macos")]
    {
        Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .trim()
                    .eq_ignore_ascii_case("dark")
            })
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// 根据角标字符数返回紧凑的 Retina `@2x` 偶数画布宽度。
pub fn canvas_width_for_count(urgent_count: usize) -> u32 {
    if urgent_count == 0 {
        return TRAY_IDLE_WIDTH;
    }
    match format_badge_label(urgent_count).len() {
        1 => 50, // 25pt：32px 实心 Chet + 右上角 22px 蓝色正圆
        2 => 56, // 28pt：32px 实心 Chet + 右上角 28px 蓝色胶囊
        _ => 62, // 31pt：32px 实心 Chet + 右上角 34px 蓝色 99+ 胶囊
    }
}

/// 生成实心像素 Chet（及可选右上角蓝标）的 RGBA 像素缓冲（纯 safe Rust，零外部图像依赖）。
/// 返回 `(rgba_bytes, width, height)`。
pub fn render_tray_rgba(urgent_count: usize, dark_menu_bar: bool) -> (Vec<u8>, u32, u32) {
    let w_u32 = canvas_width_for_count(urgent_count);
    let h_u32 = TRAY_CANVAS_HEIGHT;
    let w = w_u32 as usize;
    let h = h_u32 as usize;
    let mut canvas = RgbaCanvas::new(w, h);

    // Template 模式下 macOS 只读取 alpha 通道，使用纯黑即可；彩色模式下随深/浅菜单栏切换实心墨色
    let ink_rgb: [u8; 3] = if urgent_count > 0 && dark_menu_bar {
        [248, 250, 252]
    } else if urgent_count > 0 {
        [20, 22, 26]
    } else {
        [0, 0, 0]
    };

    // 1. 绘制 16×16 原味实心像素 Chet（每像素 2×2 物理像素 = 32×32px = 16pt @2x）：
    //    - 无待处理：居中摆放，采用与三端 App Icon 统一的 `glance` 向右微瞄镂空 2×2 方眼
    //    - 有待处理：微向左下稳住（x=3, y=9），采用 `rest` 居中镂空 2×2 方眼，完全避开右上角蓝标切口
    let cell: usize = 2;
    let grid: usize = 16;
    let origin_x: usize = if urgent_count > 0 {
        3
    } else {
        (w - grid * cell) / 2
    };
    let origin_y: usize = if urgent_count > 0 {
        9
    } else {
        (h - grid * cell) / 2
    };
    let (left_eye_x, right_eye_x, eye_y): (usize, usize, usize) = if urgent_count == 0 {
        (5, 11, 6) // ChetHead.tsx glance 帧（lookX = +1）
    } else {
        (4, 10, 6) // ChetHead.tsx rest 帧（正视，右眼右上角距角标圆心 > 13.2px，零遮挡）
    };

    let disc = build_chet_disc_mask();
    for (gy, row) in disc.iter().enumerate() {
        for (gx, &in_disc) in row.iter().enumerate() {
            if !in_disc {
                continue;
            }
            let in_left_eye =
                gx >= left_eye_x && gx < left_eye_x + 2 && gy >= eye_y && gy < eye_y + 2;
            let in_right_eye =
                gx >= right_eye_x && gx < right_eye_x + 2 && gy >= eye_y && gy < eye_y + 2;
            if in_left_eye || in_right_eye {
                continue;
            }
            canvas.fill_rect(
                origin_x + gx * cell,
                origin_y + gy * cell,
                cell,
                cell,
                [ink_rgb[0], ink_rgb[1], ink_rgb[2], 255],
            );
        }
    }

    // 2. 若有待处理计数，在右上角切出顺滑透明隔离月牙并绘制 #007AFF 抗锯齿圆形/胶囊角标 + 纯白粗体数字
    if urgent_count > 0 {
        let label = format_badge_label(urgent_count);
        draw_blue_badge(&mut canvas.buf, w, h, &label);
    }

    (canvas.buf, w_u32, h_u32)
}

fn build_chet_disc_mask() -> [[bool; 16]; 16] {
    let mut mask = [[false; 16]; 16];
    let r = 8.0_f32;
    for (gy, row) in mask.iter_mut().enumerate() {
        for (gx, cell) in row.iter_mut().enumerate() {
            let dx = (gx as f32 + 0.5) - r;
            let dy = (gy as f32 + 0.5) - r;
            *cell = dx * dx + dy * dy <= r * r;
        }
    }
    mask
}

fn format_badge_label(count: usize) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

/// 在右上角绘制 4×4 超采样抗锯齿 `#007AFF` 圆形/胶囊角标（带 1.8px 透明外切口）及居中纯白数字。
fn draw_blue_badge(buf: &mut [u8], w: usize, h: usize, label: &str) {
    let badge_h = 22.0_f32;
    let radius = badge_h / 2.0; // 11.0px -> 直径 22px (11pt @2x)
    let badge_w = match label.len() {
        1 => badge_h,        // 正圆 22×22
        2 => badge_h + 6.0,  // 紧凑胶囊 28×22
        _ => badge_h + 12.0, // 三字符胶囊 34×22 (99+)
    };

    // 左端圆心固定在 x=37.5，右端自然随宽度延伸，保证 1/2/3 位数都与实心 Chet 保持一致的月牙切口且不碰右眼
    let left_cx = 37.5_f32;
    let right_cx = left_cx + (badge_w - badge_h);
    let left = left_cx - radius;
    let right = right_cx + radius;
    let top = 2.0_f32;
    let cy = top + radius;
    let cutout_pad = 1.8_f32;

    // 4×4 超采样 SDF：先用透明切口在实心 Chet 右上角切出清晰弧形呼吸缝，再叠加 #007AFF 鲜亮系统蓝
    for py in 0..h {
        for px in 0..w {
            let mut inside_badge = 0u32;
            let mut inside_cutout = 0u32;

            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = px as f32 + (sx as f32 + 0.5) / 4.0;
                    let fy = py as f32 + (sy as f32 + 0.5) / 4.0;
                    let clamped_x = fx.clamp(left_cx, right_cx);
                    let dx = fx - clamped_x;
                    let dy = fy - cy;
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist <= radius {
                        inside_badge += 1;
                    }
                    if dist <= radius + cutout_pad {
                        inside_cutout += 1;
                    }
                }
            }

            if inside_cutout == 0 {
                continue;
            }

            let idx = (py * w + px) * 4;
            // 切口区柔化擦除实心 Chet 底图，在浅/深菜单栏下均呈现通透干净的弧形隔离缝
            if inside_cutout == 16 {
                buf[idx + 3] = 0;
            } else {
                let keep = 1.0 - (inside_cutout as f32 / 16.0);
                buf[idx + 3] = ((buf[idx + 3] as f32) * keep).round() as u8;
            }

            if inside_badge > 0 {
                let alpha = inside_badge as f32 / 16.0;
                // macOS 系统蓝 #007AFF，顶部微亮增强精致感
                let t = ((py as f32 - top) / badge_h).clamp(0.0, 1.0);
                let br = (10.0 - 10.0 * t).round() as u8;
                let bg = (132.0 - 14.0 * t).round() as u8;
                let bb = 255u8;
                blend_over(buf, idx, [br, bg, bb], alpha);
            }
        }
    }

    draw_badge_text(buf, w, h, label, (left + right) / 2.0, cy);
}

fn draw_badge_text(buf: &mut [u8], w: usize, h: usize, label: &str, center_x: f32, center_y: f32) {
    let glyphs: Vec<&[&str]> = label.chars().map(glyph_for_char).collect();
    let spacing = if label.len() >= 3 { 1usize } else { 2usize };
    let total_w: usize = glyphs.iter().map(|g| g[0].len()).sum::<usize>()
        + spacing.saturating_mul(glyphs.len().saturating_sub(1));
    let glyph_h = glyphs.first().map(|g| g.len()).unwrap_or(0);

    let start_x = (center_x - total_w as f32 / 2.0).round().max(0.0) as usize;
    let start_y = (center_y - glyph_h as f32 / 2.0).round().max(0.0) as usize;

    let mut cursor_x = start_x;
    for glyph in glyphs {
        for (ry, row) in glyph.iter().enumerate() {
            for (rx, ch) in row.chars().enumerate() {
                if ch == '#' {
                    let px = cursor_x + rx;
                    let py = start_y + ry;
                    if px < w && py < h {
                        let idx = (py * w + px) * 4;
                        blend_over(buf, idx, [255, 255, 255], 1.0);
                    }
                } else if ch == '.' {
                    let px = cursor_x + rx;
                    let py = start_y + ry;
                    if px < w && py < h {
                        let idx = (py * w + px) * 4;
                        blend_over(buf, idx, [255, 255, 255], 0.45);
                    }
                }
            }
        }
        cursor_x += glyph[0].len() + spacing;
    }
}

/// 精调 12px 高（6pt @2x）圆润粗体数字点阵，`#` 为实白，`.` 为 45% 柔边抗锯齿。
fn glyph_for_char(ch: char) -> &'static [&'static str] {
    match ch {
        '0' => &[
            ".#####.",
            "##...##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##...##",
            ".#####.",
        ],
        '1' => &[
            "..###.",
            ".####.",
            "##.##.",
            "#..##.",
            "   ##.",
            "   ##.",
            "   ##.",
            "   ##.",
            "   ##.",
            "   ##.",
            "   ##.",
            "   ##.",
        ],
        '2' => &[
            ".#####.",
            "##...##",
            "##   ##",
            "     ##",
            "    .##",
            "   .##.",
            "  .##. ",
            " .##.  ",
            ".##.   ",
            "##.    ",
            "#######",
            "#######",
        ],
        '3' => &[
            ".#####.",
            "##...##",
            "     ##",
            "     ##",
            "  ####.",
            "  ####.",
            "     ##",
            "     ##",
            "     ##",
            "##   ##",
            "##...##",
            ".#####.",
        ],
        '4' => &[
            "   .##.",
            "  .###.",
            " .####.",
            ".##.##.",
            "##..##.",
            "##  ##.",
            "#######",
            "#######",
            "    ##.",
            "    ##.",
            "    ##.",
            "    ##.",
        ],
        '5' => &[
            "#######",
            "#######",
            "##     ",
            "##     ",
            "######.",
            "##...##",
            "     ##",
            "     ##",
            "     ##",
            "##   ##",
            "##...##",
            ".#####.",
        ],
        '6' => &[
            ".#####.",
            "##...##",
            "##     ",
            "##     ",
            "######.",
            "##...##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##...##",
            ".#####.",
        ],
        '7' => &[
            "#######",
            "#######",
            "    .##",
            "    ##.",
            "   .## ",
            "   ##. ",
            "  .##  ",
            "  ##.  ",
            "  ##   ",
            "  ##   ",
            "  ##   ",
            "  ##   ",
        ],
        '8' => &[
            ".#####.",
            "##...##",
            "##   ##",
            "##   ##",
            ".#####.",
            ".#####.",
            "##   ##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##...##",
            ".#####.",
        ],
        '9' => &[
            ".#####.",
            "##...##",
            "##   ##",
            "##   ##",
            "##   ##",
            "##...##",
            ".######",
            "     ##",
            "     ##",
            "##   ##",
            "##...##",
            ".#####.",
        ],
        '+' => &[
            "       ",
            "       ",
            "  ##   ",
            "  ##   ",
            "###### ",
            "###### ",
            "  ##   ",
            "  ##   ",
            "       ",
            "       ",
            "       ",
            "       ",
        ],
        _ => &[
            "  ", "  ", "  ", "  ", "  ", "  ", "  ", "  ", "  ", "  ", "  ", "  ",
        ],
    }
}

struct RgbaCanvas {
    buf: Vec<u8>,
    w: usize,
    h: usize,
}

impl RgbaCanvas {
    fn new(w: usize, h: usize) -> Self {
        Self {
            buf: vec![0u8; w * h * 4],
            w,
            h,
        }
    }

    fn fill_rect(&mut self, x0: usize, y0: usize, rw: usize, rh: usize, rgba: [u8; 4]) {
        for dy in 0..rh {
            let y = y0 + dy;
            if y >= self.h {
                break;
            }
            for dx in 0..rw {
                let x = x0 + dx;
                if x >= self.w {
                    break;
                }
                let idx = (y * self.w + x) * 4;
                self.buf[idx] = rgba[0];
                self.buf[idx + 1] = rgba[1];
                self.buf[idx + 2] = rgba[2];
                self.buf[idx + 3] = rgba[3];
            }
        }
    }
}

fn blend_over(buf: &mut [u8], idx: usize, fg: [u8; 3], fg_alpha: f32) {
    let dst_a = buf[idx + 3] as f32 / 255.0;
    let out_a = fg_alpha + dst_a * (1.0 - fg_alpha);
    if out_a <= 0.0001 {
        buf[idx + 3] = 0;
        return;
    }
    for c in 0..3 {
        let src = fg[c] as f32;
        let dst = buf[idx + c] as f32;
        let blended = (src * fg_alpha + dst * dst_a * (1.0 - fg_alpha)) / out_a;
        buf[idx + c] = blended.clamp(0.0, 255.0).round() as u8;
    }
    buf[idx + 3] = (out_a * 255.0).clamp(0.0, 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_count_renders_solid_chet_with_cutout_eyes_and_template() {
        let rendered = render_tray_icon(0, false);
        assert!(rendered.is_template);
        let (rgba, w, h) = render_tray_rgba(0, false);
        assert_eq!((w, h), (TRAY_IDLE_WIDTH, TRAY_CANVAS_HEIGHT));
        assert_eq!(rgba.len(), (w * h * 4) as usize);

        // 实心圆盘（16×16 约 200 格减去 8 格双眼 ≈ 192 格 × 4px = ~768 实心像素）
        let solid_pixels = rgba.chunks_exact(4).filter(|px| px[3] == 255).count();
        assert!(
            solid_pixels > 700,
            "expected solid Chet disc, got only {solid_pixels} opaque pixels"
        );

        // 双眼中心必须完全透明镂空（origin_x=4, origin_y=6, glance 眼位 gx=5..7 & 11..13, gy=6..8）
        for &(ex, ey) in &[(4 + 5 * 2, 6 + 6 * 2), (4 + 11 * 2, 6 + 6 * 2)] {
            let idx = (ey * w as usize + ex) * 4;
            assert_eq!(rgba[idx + 3], 0, "expected cutout eye at ({ex}, {ey})");
        }

        // 确认没有任何亮蓝色像素
        let blue_pixels = rgba
            .chunks_exact(4)
            .filter(|px| px[3] > 200 && px[2] > 220 && px[0] < 40)
            .count();
        assert_eq!(blue_pixels, 0);
    }

    #[test]
    fn urgent_count_renders_solid_chet_and_blue_badge_without_covering_eyes() {
        for count in [1usize, 5, 12, 120] {
            let rendered = render_tray_icon(count, false);
            assert!(!rendered.is_template);
            let (rgba, w, _h) = render_tray_rgba(count, false);

            let blue_pixels = rgba
                .chunks_exact(4)
                .filter(|px| px[3] > 200 && px[2] > 220 && px[0] < 40)
                .count();
            assert!(
                blue_pixels > 150,
                "expected visible blue badge for count={count}, got {blue_pixels}"
            );

            let white_pixels = rgba
                .chunks_exact(4)
                .filter(|px| px[3] > 200 && px[0] > 240 && px[1] > 240 && px[2] > 240)
                .count();
            assert!(
                white_pixels > 20,
                "expected white numeral inside badge for count={count}, got {white_pixels}"
            );

            // rest 双眼区域（origin_x=3, origin_y=9, gx=4..6 & 10..12, gy=6..8）必须全部保持透明镂空，绝不被蓝标或墨色覆盖
            for &(eye_x0, eye_y0) in &[(3 + 4 * 2, 9 + 6 * 2), (3 + 10 * 2, 9 + 6 * 2)] {
                for dy in 0..4 {
                    for dx in 0..4 {
                        let idx = ((eye_y0 + dy) * w as usize + (eye_x0 + dx)) * 4;
                        assert_eq!(
                            rgba[idx + 3],
                            0,
                            "eye pixel ({}, {}) covered for count={count}",
                            eye_x0 + dx,
                            eye_y0 + dy
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn dark_menu_bar_uses_light_solid_ink_for_chet() {
        let (rgba, w, h) = render_tray_rgba(1, true);
        // 实心 Chet 中心脸颊区（x=12..24, y=28..36）应为亮白实心墨水
        let mut light_ink = 0usize;
        for y in 28..(h as usize).min(36) {
            for x in 12..24 {
                let idx = (y * w as usize + x) * 4;
                if rgba[idx + 3] == 255
                    && rgba[idx] > 235
                    && rgba[idx + 1] > 235
                    && rgba[idx + 2] > 235
                {
                    light_ink += 1;
                }
            }
        }
        assert!(
            light_ink > 70,
            "expected solid light ink fill on dark menu bar, got {light_ink}"
        );
    }
}
