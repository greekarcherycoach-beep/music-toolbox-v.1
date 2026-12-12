//! Εμφάνιση: παλέτες, γραμματοσειρές εικονιδίων, στυλ egui.
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub card_hi: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub teal: Color32,
    pub green: Color32,
    pub amber: Color32,
    pub red: Color32,
    pub violet: Color32,
}

impl Palette {
    pub fn of(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                bg: Color32::from_rgb(14, 16, 22),
                panel: Color32::from_rgb(19, 22, 30),
                card: Color32::from_rgb(26, 30, 42),
                card_hi: Color32::from_rgb(34, 40, 56),
                border: Color32::from_rgb(44, 51, 70),
                text: Color32::from_rgb(232, 235, 244),
                muted: Color32::from_rgb(140, 148, 170),
                accent: Color32::from_rgb(108, 140, 255),
                accent_soft: Color32::from_rgba_unmultiplied(108, 140, 255, 38),
                teal: Color32::from_rgb(53, 208, 186),
                green: Color32::from_rgb(86, 211, 124),
                amber: Color32::from_rgb(255, 180, 84),
                red: Color32::from_rgb(255, 107, 120),
                violet: Color32::from_rgb(176, 124, 255),
            }
        } else {
            Self {
                dark,
                bg: Color32::from_rgb(242, 244, 249),
                panel: Color32::from_rgb(250, 251, 254),
                card: Color32::from_rgb(255, 255, 255),
                card_hi: Color32::from_rgb(238, 241, 250),
                border: Color32::from_rgb(220, 225, 238),
                text: Color32::from_rgb(28, 32, 46),
                muted: Color32::from_rgb(105, 113, 135),
                accent: Color32::from_rgb(70, 104, 240),
                accent_soft: Color32::from_rgba_unmultiplied(70, 104, 240, 28),
                teal: Color32::from_rgb(14, 165, 148),
                green: Color32::from_rgb(34, 160, 80),
                amber: Color32::from_rgb(222, 140, 30),
                red: Color32::from_rgb(222, 64, 80),
                violet: Color32::from_rgb(130, 80, 220),
            }
        }
    }
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // (προαιρετικό) αν υπάρχει γραμματοσειρά συστήματος με ελληνικά, οι προεπιλεγμένες του egui αρκούν
    let _ = FontData::from_static(&[]);
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.override_text_color = Some(p.text);
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.extreme_bg_color = p.panel;
    v.faint_bg_color = if p.dark { Color32::from_rgba_unmultiplied(255, 255, 255, 6) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 7) };
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(10);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    let r = CornerRadius::same(8);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.inactive.bg_fill = p.card_hi;
    v.widgets.inactive.weak_bg_fill = p.card_hi;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.bg_fill = p.accent_soft;
    v.widgets.hovered.weak_bg_fill = p.accent_soft;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, p.text);
    // προσοχή: το strong()/heading() παίρνει το χρώμα από το fg_stroke των ενεργών widgets
    v.widgets.active.bg_fill = p.accent_soft;
    v.widgets.active.weak_bg_fill = p.accent_soft;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.5, p.text);
    v.widgets.open.fg_stroke = Stroke::new(1.0, p.text);
    ctx.set_visuals(v);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 9.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.window_margin = egui::Margin::same(18);
    style.spacing.scroll.bar_width = 8.0;
    style.text_styles = [
        (TextStyle::Heading, FontId::new(24.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(14.5, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();
    ctx.set_global_style(style);
}

/// Εικονίδιο εφαρμογής (παραγόμενο στον κώδικα): στρογγυλεμένο τετράγωνο με «ισοσταθμιστή».
pub fn app_icon() -> egui::IconData {
    let n = 128usize;
    let mut rgba = vec![0u8; n * n * 4];
    let inside = |x: f32, y: f32| {
        let (cx, cy, h, r) = (n as f32 / 2.0, n as f32 / 2.0, n as f32 / 2.0 - 4.0, 28.0);
        let (dx, dy) = ((x - cx).abs() - (h - r), (y - cy).abs() - (h - r));
        let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
        d < 0.0
    };
    let bars = [(26.0, 0.40), (44.0, 0.70), (62.0, 0.95), (80.0, 0.55), (98.0, 0.30)];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            if !inside(fx, fy) {
                continue;
            }
            let t = (fx + fy) / (2.0 * n as f32);
            let mut c = [(70.0 + 70.0 * t) as u8, (96.0 + 40.0 * t) as u8, (240.0 - 20.0 * t) as u8];
            for (bx, hgt) in bars {
                let bh = hgt * 78.0;
                if (fx - bx).abs() < 6.0 && fy > 64.0 + bh / 2.0 - bh && fy < 64.0 + bh / 2.0 {
                    c = [255, 255, 255];
                }
            }
            let i = (y * n + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    egui::IconData { rgba, width: n as u32, height: n as u32 }
}
