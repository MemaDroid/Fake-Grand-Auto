//! Render-only neon menu chrome. Timing, input, and hitbox registration stay with Game.

use crate::gfx::ui::{Align, UiRenderer, UiVertex, FONT_BOLD, FONT_LOGO, FONT_UI, LOGICAL_H, LOGICAL_W};

pub const TITLE_DOSSIER_RECT: [f32; 4] = [742.0, 78.0, 470.0, 568.0];
const CYAN: [f32; 4] = [0.20, 0.94, 0.85, 1.0];
const VIOLET: [f32; 4] = [0.58, 0.29, 1.0, 1.0];
const PAPER: [f32; 4] = [0.88, 0.94, 1.0, 1.0];
const MUTED: [f32; 4] = [0.41, 0.54, 0.68, 1.0];
const INK: [f32; 4] = [0.008, 0.013, 0.029, 1.0];
const EDGE: [f32; 4] = [0.086, 0.18, 0.27, 1.0];
const TIP_SECONDS: f32 = 5.0;
const TIPS: [&str; 5] = [
    "Откройте карту, чтобы найти магазины и работу в городе.",
    "Щёлкните по карте, чтобы поставить личную метку.",
    "Линия на мини-карте указывает направление к метке или цели задания.",
    "Точки такси, курьера и перегона обозначены разными значками.",
    "На мини-карте направление камеры всегда сверху.",
];

/// Matches the base title menu. Use the same rectangle for drawing and Game hit tests.
pub const fn title_button_rect(index: usize) -> [f32; 4] {
    [72.0, 292.0 + index as f32 * 42.0, 320.0, 36.0]
}

/// Paint the title and background over the current scene, before drawing the menu rows and dossier.
pub fn draw_title(ui: &mut UiRenderer, city: &str, elapsed_secs: f32) {
    ui.grad_rect(0.0, 0.0, LOGICAL_W, LOGICAL_H, [0.016, 0.014, 0.045, 0.58], alpha(INK, 0.90));
    grad_horizontal(ui, [0.0, 0.0, 820.0, LOGICAL_H], alpha(INK, 0.99), alpha(INK, 0.0));
    grad_horizontal(ui, [820.0, 0.0, 460.0, LOGICAL_H], alpha(VIOLET, 0.0), alpha(VIOLET, 0.15));
    ui.rect(0.0, 0.0, LOGICAL_W, 2.0, alpha(CYAN, 0.54));
    ui.rect(72.0, 50.0, 22.0, 2.0, CYAN);
    ui.text(FONT_BOLD, 102.0, 40.0, 15.0, CYAN, Align::Left, "FGA / НОЧНОЙ ГОРОД");

    let pulse = 0.82 + 0.18 * (time(elapsed_secs).rem_euclid(4.0) * std::f32::consts::FRAC_PI_2).cos();
    ui.text(FONT_LOGO, 70.0, 77.0, 168.0, alpha(VIOLET, 0.65 * pulse), Align::Left, "FGA");
    ui.text(FONT_LOGO, 64.0, 71.0, 168.0, PAPER, Align::Left, "FGA");
    ui.text(FONT_BOLD, 72.0, 232.0, 24.0, CYAN, Align::Left, "FAKE GRAND AUTO");
    ui.text(FONT_UI, 72.0, 264.0, 16.0, MUTED, Align::Left, city);
    grad_horizontal(ui, [72.0, 291.0, 320.0, 2.0], CYAN, alpha(VIOLET, 0.22));

    // Soft technical framing for the existing dossier placement. No photos/assets are required.
    let [x, y, w, h] = TITLE_DOSSIER_RECT;
    draw_panel(ui, [x - 8.0, y - 8.0, w + 16.0, h + 16.0]);
}

/// Scrim for pause/settings/controls overlays. Draw panels after this.
pub fn draw_overlay(ui: &mut UiRenderer) {
    ui.grad_rect(0.0, 0.0, LOGICAL_W, LOGICAL_H, [0.019, 0.018, 0.046, 0.62], alpha(INK, 0.85));
}

/// Draw panel chrome without changing its logical content bounds or scissor.
pub fn draw_panel(ui: &mut UiRenderer, rect: [f32; 4]) {
    let [x, y, w, h] = rect;
    ui.rect(x + 5.0, y + 8.0, w, h, [0.0, 0.0, 0.0, 0.44]);
    ui.grad_rect(x, y, w, h, [0.033, 0.054, 0.093, 0.98], alpha(INK, 0.98));
    ui.rect_outline(x, y, w, h, 1.0, EDGE);
    grad_horizontal(ui, [x, y, w, 2.0], alpha(CYAN, 0.90), alpha(VIOLET, 0.46));
    ui.rect(x + w - 24.0, y + h - 2.0, 24.0, 2.0, alpha(VIOLET, 0.68));
}

/// Header within a panel; reserve the first 80 logical pixels for it.
pub fn draw_header(ui: &mut UiRenderer, rect: [f32; 4], kicker: &str, title: &str) {
    let [x, y, w, _] = rect;
    ui.text(FONT_BOLD, x + 36.0, y + 11.0, 13.0, CYAN, Align::Left, kicker);
    ui.text(FONT_BOLD, x + 36.0, y + 27.0, 36.0, PAPER, Align::Left, title);
    grad_horizontal(ui, [x + 36.0, y + 76.0, (w - 72.0).max(0.0), 1.0], EDGE, alpha(EDGE, 0.0));
}

/// Render a button in the caller's exact hit rectangle. Selection and hover can coexist.
pub fn draw_button(ui: &mut UiRenderer, rect: [f32; 4], label: &str, selected: bool, hovered: bool) {
    let [x, y, w, h] = rect;
    let (top, bottom, edge, text) = if selected {
        ([0.046, 0.19, 0.23, 1.0], [0.017, 0.054, 0.090, 1.0], alpha(CYAN, 0.75), PAPER)
    } else if hovered {
        ([0.082, 0.056, 0.16, 1.0], [0.027, 0.026, 0.072, 1.0], alpha(VIOLET, 0.75), PAPER)
    } else {
        ([0.022, 0.036, 0.062, 0.96], alpha(INK, 0.89), EDGE, [0.66, 0.75, 0.86, 1.0])
    };
    ui.grad_rect(x, y, w, h, top, bottom);
    ui.rect_outline(x, y, w, h, 1.0, edge);
    if selected || hovered {
        ui.rect(x, y, 3.0, h, if selected { CYAN } else { VIOLET });
    }

    let right = x + w - 17.0;
    let mid = y + h * 0.5;
    let chevron = if hovered { PAPER } else { edge };
    ui.line(right - 4.0, mid - 4.0, right, mid, 1.6, chevron);
    ui.line(right, mid, right - 4.0, mid + 4.0, 1.6, chevron);
    let preferred = 22.0_f32.min(h * 0.54);
    let measured = ui.fonts[FONT_BOLD].measure(label, preferred);
    let size = preferred * ((w - 46.0).max(0.0) / measured.max(1.0)).min(1.0);
    if size > 0.0 {
        ui.text(FONT_BOLD, x + 18.0, mid - size * 0.57, size, text, Align::Left, label);
    }
}

/// Paint over the current screen with eased coverage in [0, 1].
/// Drive both timing and mode changes in Game; this function does not block or consume input.
pub fn draw_transition(ui: &mut UiRenderer, coverage: f32) {
    let t = ease(unit(coverage));
    if t > 0.0 {
        ui.grad_rect(0.0, 0.0, LOGICAL_W, LOGICAL_H, alpha([0.021, 0.012, 0.043, 1.0], t), alpha(INK, t));
        let glow = 0.55 * 4.0 * t * (1.0 - t);
        grad_horizontal(ui, [0.0, 0.0, LOGICAL_W, 2.0], alpha(CYAN, glow), alpha(VIOLET, glow));
    }
}

/// Non-blocking loading/intro screen. `None` shows activity, `Some(0..=1)` shows actual progress.
/// Call once per frame with elapsed seconds since entering the loading screen.
pub fn draw_loading(ui: &mut UiRenderer, elapsed_secs: f32, progress: Option<f32>) {
    let elapsed = time(elapsed_secs);
    ui.grad_rect(0.0, 0.0, LOGICAL_W, LOGICAL_H, [0.030, 0.025, 0.077, 1.0], INK);
    grad_horizontal(ui, [0.0, 0.0, LOGICAL_W, 2.0], CYAN, VIOLET);
    let center = LOGICAL_W * 0.5;
    ui.text(FONT_LOGO, center + 4.0, 144.0, 124.0, alpha(VIOLET, 0.64), Align::Center, "FGA");
    ui.text(FONT_LOGO, center, 140.0, 124.0, PAPER, Align::Center, "FGA");
    ui.text(FONT_BOLD, center, 276.0, 23.0, CYAN, Align::Center, "ЗАГРУЗКА ГОРОДА");

    let [x, y, w, h] = [360.0, 335.0, 560.0, 7.0];
    ui.rect(x, y, w, h, EDGE);
    if let Some(fraction) = progress {
        let fraction = unit(fraction);
        grad_horizontal(ui, [x, y, w * fraction, h], CYAN, VIOLET);
        ui.text(FONT_BOLD, x + w, y + 15.0, 14.0, MUTED, Align::Right, &format!("{:.0}%", fraction * 100.0));
    } else {
        let segment = w * 0.20;
        let phase = (elapsed / 1.35).rem_euclid(2.0);
        let offset = ease(1.0 - (phase - 1.0).abs()) * (w - segment);
        grad_horizontal(ui, [x + offset, y, segment, h], CYAN, VIOLET);
    }

    let tip = tip_index(elapsed);
    draw_panel(ui, [300.0, 432.0, 680.0, 124.0]);
    ui.text(FONT_BOLD, 332.0, 450.0, 15.0, CYAN, Align::Left, "СОВЕТ");
    ui.text(FONT_UI, 332.0, 485.0, 18.0, PAPER, Align::Left, TIPS[tip]);
    for i in 0..TIPS.len() {
        ui.rect(332.0 + i as f32 * 15.0, 532.0, 9.0, 2.0, if i == tip { CYAN } else { EDGE });
    }
}

fn tip_index(elapsed: f32) -> usize {
    ((elapsed / TIP_SECONDS).rem_euclid(TIPS.len() as f32)) as usize
}

fn time(seconds: f32) -> f32 {
    if seconds.is_finite() { seconds.max(0.0) } else { 0.0 }
}

fn unit(value: f32) -> f32 {
    if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) }
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn alpha(col: [f32; 4], a: f32) -> [f32; 4] {
    [col[0], col[1], col[2], a]
}

fn grad_horizontal(ui: &mut UiRenderer, rect: [f32; 4], left: [f32; 4], right: [f32; 4]) {
    let [x, y, w, h] = rect;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let uv = [0.5, 0.5];
    ui.quad([
        UiVertex { pos: [x, y], uv, col: left },
        UiVertex { pos: [x + w, y], uv, col: right },
        UiVertex { pos: [x + w, y + h], uv, col: right },
        UiVertex { pos: [x, y + h], uv, col: left },
    ], ui.white);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_button_rows_match_existing_hitboxes() {
        assert_eq!(title_button_rect(0), [72.0, 292.0, 320.0, 36.0]);
        assert_eq!(title_button_rect(7), [72.0, 586.0, 320.0, 36.0]);
    }

    #[test]
    fn tips_cycle_and_transition_has_exact_endpoints() {
        assert_eq!(tip_index(0.0), 0);
        assert_eq!(tip_index(TIP_SECONDS), 1);
        assert_eq!(tip_index(TIP_SECONDS * TIPS.len() as f32), 0);
        assert_eq!(ease(unit(f32::NAN)), 0.0);
        assert_eq!(ease(unit(0.5)), 0.5);
        assert_eq!(ease(unit(2.0)), 1.0);
    }
}
