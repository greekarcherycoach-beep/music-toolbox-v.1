//! Επαναχρησιμοποιήσιμα γραφικά στοιχεία: κάρτες, δακτύλιοι, μπάρες, pills.
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2};

use crate::theme::Palette;

pub fn card<R>(ui: &mut egui::Ui, p: &Palette, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Κενή κατάσταση: μεγάλο εικονίδιο + υπόδειξη.
pub fn empty_state(ui: &mut egui::Ui, p: &Palette, icon: &str, text: &str) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(icon).size(46.0).color(p.border));
        ui.add_space(6.0);
        ui.label(RichText::new(text).color(p.muted));
    });
}

pub fn title(ui: &mut egui::Ui, p: &Palette, icon: &str, text: &str, sub: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).size(28.0).color(p.accent));
        ui.vertical(|ui| {
            ui.label(RichText::new(text).heading().strong());
            if !sub.is_empty() {
                ui.label(RichText::new(sub).color(p.muted));
            }
        });
    });
    ui.add_space(6.0);
}

pub fn primary_button(ui: &mut egui::Ui, p: &Palette, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(Color32::WHITE).strong())
            .fill(p.accent)
            .stroke(Stroke::NONE)
            .min_size(Vec2::new(0.0, 34.0)),
    )
}

pub fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.0), color);
    let size = galley.size() + Vec2::new(16.0, 6.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), color.gamma_multiply(0.18));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// Κάρτα στατιστικού: μεγάλος αριθμός + περιγραφή.
pub fn stat_card(ui: &mut egui::Ui, p: &Palette, icon: &str, value: &str, label: &str, color: Color32) {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_min_width(150.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(10), color.gamma_multiply(0.18));
                ui.painter().text(r.center(), Align2::CENTER_CENTER, icon, FontId::proportional(22.0), color);
                ui.vertical(|ui| {
                    ui.label(RichText::new(value).size(22.0).strong());
                    ui.label(RichText::new(label).color(p.muted).small());
                });
            });
        });
}

/// Δακτύλιος προόδου (0..1) με ετικέτα στο κέντρο.
pub fn ring(ui: &mut egui::Ui, p: &Palette, frac: f32, color: Color32, label: &str, size: f32) {
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        let (c, r, w) = (rect.center(), size / 2.0 - 5.0, 7.0);
        let painter = ui.painter();
        painter.circle_stroke(c, r, Stroke::new(w, p.card_hi));
        let frac = frac.clamp(0.0, 1.0);
        if frac > 0.0 {
            let steps = (96.0 * frac).ceil().max(2.0) as usize;
            let pts: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac * i as f32 / steps as f32;
                    c + Vec2::new(a.cos(), a.sin()) * r
                })
                .collect();
            painter.add(Shape::line(pts, Stroke::new(w, color)));
        }
        painter.text(c, Align2::CENTER_CENTER, format!("{:.0}%", frac * 100.0), FontId::proportional(size * 0.24), p.text);
        ui.label(RichText::new(label).small().color(p.muted));
    });
}

/// Οριζόντια μπάρα με ετικέτα και τιμή.
pub fn bar_row(ui: &mut egui::Ui, p: &Palette, label: &str, value: usize, max: usize, color: Color32) {
    ui.horizontal(|ui| {
        ui.add_sized([70.0, 18.0], egui::Label::new(RichText::new(label).strong()));
        let avail = (ui.available_width() - 70.0).max(60.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(avail, 14.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(7), p.card_hi);
        let w = rect.width() * (value as f32 / max.max(1) as f32).clamp(0.0, 1.0);
        if w > 0.5 {
            ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(w.max(8.0), rect.height())), CornerRadius::same(7), color);
        }
        ui.label(RichText::new(value.to_string()).color(p.muted));
    });
}

pub fn hint(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).color(p.muted).small());
}
