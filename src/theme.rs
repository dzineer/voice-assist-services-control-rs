use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

// ── Color palette — smart home dashboard inspired ──

pub const BG_PRIMARY: Color32 = Color32::from_rgb(15, 15, 20);
pub const BG_SECONDARY: Color32 = Color32::from_rgb(24, 24, 32);
pub const BG_CARD: Color32 = Color32::from_rgb(26, 26, 36);
pub const BG_CARD_HOVER: Color32 = Color32::from_rgb(34, 34, 46);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(245, 245, 250);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(140, 140, 165);
pub const TEXT_DIM: Color32 = Color32::from_rgb(80, 80, 105);
pub const ACCENT: Color32 = Color32::from_rgb(60, 165, 250); // bright blue
pub const ACCENT_BRIGHT: Color32 = Color32::from_rgb(100, 190, 255);
pub const ORANGE: Color32 = Color32::from_rgb(255, 140, 50); // warm orange for active
pub const ORANGE_DIM: Color32 = Color32::from_rgb(60, 35, 15);
pub const SUCCESS: Color32 = Color32::from_rgb(72, 220, 160); // mint green
pub const SUCCESS_DIM: Color32 = Color32::from_rgb(18, 50, 38);
pub const SUCCESS_BTN: Color32 = Color32::from_rgb(14, 62, 42); // dark green fill for buttons
pub const SUCCESS_BTN_HOVER: Color32 = Color32::from_rgb(20, 80, 55);
pub const DANGER: Color32 = Color32::from_rgb(255, 95, 95); // soft red
pub const DANGER_DIM: Color32 = Color32::from_rgb(55, 20, 20);
pub const WARNING: Color32 = Color32::from_rgb(255, 200, 60);
pub const BORDER: Color32 = Color32::from_rgb(45, 45, 58);
pub const BORDER_BRIGHT: Color32 = Color32::from_rgb(60, 60, 78);

// Button fills — dark enough for light text contrast
pub const BTN_PRIMARY_BG: Color32 = Color32::from_rgb(20, 55, 85);
pub const BTN_PRIMARY_HOVER: Color32 = Color32::from_rgb(28, 70, 105);
pub const BTN_DANGER_BG: Color32 = Color32::from_rgb(45, 14, 14);
pub const BTN_DANGER_HOVER: Color32 = Color32::from_rgb(65, 20, 20);
pub const BTN_NEUTRAL_BG: Color32 = Color32::from_rgb(25, 25, 35);
pub const BTN_NEUTRAL_HOVER: Color32 = Color32::from_rgb(38, 38, 50);

/// Apply the dark dashboard theme to the egui context.
pub fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();

    style.text_styles = [
        (TextStyle::Heading, FontId::new(18.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
    ]
    .into();

    let rounding = CornerRadius::same(8);

    style.visuals.dark_mode = true;
    style.visuals.panel_fill = BG_PRIMARY;
    style.visuals.extreme_bg_color = BG_SECONDARY;
    style.visuals.faint_bg_color = BG_CARD;
    style.visuals.window_fill = BG_PRIMARY;
    style.visuals.override_text_color = Some(TEXT_PRIMARY);
    style.visuals.window_corner_radius = CornerRadius::same(14);

    // Non-interactive
    style.visuals.widgets.noninteractive.bg_fill = BG_SECONDARY;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(0.0, BORDER);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    style.visuals.widgets.noninteractive.corner_radius = rounding;

    // Inactive (buttons at rest)
    style.visuals.widgets.inactive.bg_fill = BG_CARD;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(0.0, BORDER);
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, ACCENT);
    style.visuals.widgets.inactive.corner_radius = rounding;

    // Hovered
    style.visuals.widgets.hovered.bg_fill = BG_CARD_HOVER;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    style.visuals.widgets.hovered.corner_radius = rounding;
    style.visuals.widgets.hovered.expansion = 0.0;

    // Active (clicked)
    style.visuals.widgets.active.bg_fill = ORANGE_DIM;
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.5, ORANGE);
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    style.visuals.widgets.active.corner_radius = rounding;

    // Selection
    style.visuals.selection.bg_fill = ORANGE_DIM;
    style.visuals.selection.stroke = Stroke::new(1.0, ORANGE);

    // Spacing — generous
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 6.0);

    ctx.set_style(style);
}
