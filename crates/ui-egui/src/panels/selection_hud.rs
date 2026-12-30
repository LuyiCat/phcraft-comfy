//! The touch selection-mode HUD: with the Touch Interface on, a selection tool shows a small
//! floating New / Add / Subtract switch pinned above the canvas' bottom-left corner. ⇧ add and
//! ⌥ subtract need a keyboard a touch screen doesn't have; the HUD writes the same
//! `UiState::selection_mode` the options bar's buttons do, so every selection tool (and the
//! Object Selection tool's pen-only iPad gestures) can combine regions with a finger tap
//! between strokes. The desktop keeps its options bar and needs no HUD.

use crate::PhotocraftApp;

pub(crate) fn hud_id() -> egui::Id {
    egui::Id::unique("canvas-selection-mode-hud")
}

/// The HUD's height before the first frame has measured it, for placing its bottom edge above
/// the canvas' corner: three 28 pt icon buttons plus the card's inner margin.
const HEIGHT: f32 = 40.0;

/// The three modes the HUD switches. Index is `UiState::selection_mode`.
const MODES: [(&str, &str); 3] = [("square", "New selection"), ("plus", "Add to selection"), ("minus", "Subtract from selection")];

/// Show the HUD for this frame. Called once a frame from `document_area`, after the canvas.
pub fn show(app: &mut PhotocraftApp, ctx: &egui::Context) {
    // Quick Selection always adds (⌥ subtracts) and ignores the mode, so the HUD would promise
    // a New it cannot deliver; every other selection tool reads it.
    if !crate::touch::on(app)
        || !crate::tool_feedback::is_selection_tool(app.ui.tool)
        || app.ui.tool == crate::state::Tool::QuickSelection
        || app.session.active().is_none()
    {
        return;
    }
    let canvas = app.last_canvas_rect;
    if canvas.width() < 40.0 || canvas.height() < 40.0 {
        return;
    }
    // Bottom-left of the canvas work area: under the thumb of the hand holding the (pen-only)
    // selection, clear of the desktop's side toolbar and the touch layout's bottom row.
    let height = ctx.memory(|m| m.area_rect(hud_id())).map_or(HEIGHT, |r| r.height());
    let pos = egui::pos2(canvas.left() + 16.0, canvas.bottom() - height - 16.0);
    let t = crate::theme::Tokens::get(ctx);
    let frame = egui::Frame::NONE
        .fill(t.card)
        .stroke(egui::Stroke::new(1.0, t.card_border))
        .corner_radius(egui::CornerRadius::same(t.radius_lg as u8))
        .shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: t.shadow })
        .inner_margin(egui::Margin::same(6));
    egui::Area::new(hud_id()).order(egui::Order::Middle).fixed_pos(pos).show(ctx, |ui| {
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (i, (icon, tip)) in MODES.iter().enumerate() {
                    if crate::icons::button(ui, icon, 28.0, app.ui.selection_mode() == i as u8, tip).clicked() {
                        app.ui.set_selection_mode(i as u8);
                    }
                }
            });
        });
    });
}
