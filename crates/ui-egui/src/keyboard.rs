//! Hardware-keyboard support for the touch shells.
//!
//! The desktop already has a complete shortcut and focus system. The iPad shell additionally needs
//! to know when a hardware keyboard is attached, keep Tab in the widget focus order instead of
//! treating it as Photoshop's Hide Panels shortcut, and make that focus visible on a touch-first
//! interface. Nothing here changes desktop or Android behaviour unless a host explicitly enables
//! the mode through [`HardwareKeyboard::set_connected`].

use serde_json::json;

use crate::{PhotocraftApp, shortcuts};

/// Runtime state, kept out of the persisted UI state: disconnecting a keyboard restores the
/// ordinary desktop shortcut behaviour immediately.
#[derive(Clone, Debug, Default)]
pub struct HardwareKeyboard {
    connected: bool,
    pub help_open: bool,
}

impl HardwareKeyboard {
    pub fn connected(&self) -> bool {
        self.connected
    }

    pub fn set_connected(&mut self, connected: bool) {
        if self.connected != connected {
            self.connected = connected;
            if !connected {
                self.help_open = false;
            }
        }
    }

    pub fn set_help_open(&mut self, open: bool) {
        self.help_open = open;
    }

    pub fn toggle_help(&mut self) {
        self.help_open = !self.help_open;
    }
}

/// Remove the two bare panel-visibility bindings while keyboard navigation is active. egui reads
/// Tab before the shortcut dispatcher, and `Focus::allows` deliberately keeps it away from tools;
/// consuming the command here lets Tab/Shift+Tab perform their native focus traversal. Ctrl+Tab
/// (next document) and all modified shortcuts are untouched.
pub fn filter_shortcuts(app: &PhotocraftApp, bindings: &mut Vec<(String, egui::KeyboardShortcut)>) {
    if !app.keyboard.connected() {
        return;
    }
    bindings.retain(|(id, sc)| {
        let bare_tab = sc.logical_key == egui::Key::Tab && !sc.modifiers.command && !sc.modifiers.ctrl && !sc.modifiers.alt;
        !(bare_tab && !sc.modifiers.shift && id == "window.togglePanels") && !(bare_tab && sc.modifiers.shift && id == "window.toggle.dock")
    });
}

/// Draw a visible ring around every focused custom click target. Stock buttons, text fields and
/// many controls already paint their own focus; this covers the canvas-drawn Home cards, tool
/// slots and rail buttons without modifying each widget separately. Call after the UI has been
/// laid out, before the frame is presented.
pub fn paint_focus_rings(ctx: &egui::Context) {
    if !is_active(ctx) {
        return;
    }
    let Some(focused) = ctx.memory(|m| m.focused()) else { return };
    let Some(response) = ctx.read_response(focused) else { return };
    if !response.enabled() || !response.sense.is_focusable() || response.rect.width() <= 0.0 || response.rect.height() <= 0.0 {
        return;
    }
    // Text editors and stock controls have suitable selection/focus visuals already. A second
    // ring around the exact text-entry rect is unnecessary and can look doubled.
    if ctx.text_edit_focused() {
        return;
    }
    let color = ctx.global_style().visuals.selection.stroke.color;
    let stroke = egui::Stroke::new(2.0, color);
    let rect = response.rect.expand(2.0);
    let painter = ctx.layer_painter(response.layer_id);
    painter.rect_stroke(rect, 5.0, stroke, egui::StrokeKind::Outside);
}

/// Bring the focused widget into view after Tab or an arrow-key focus change. The response's
/// interaction rect is clipped by its scroll area; scrolling only when it was actually clipped
/// avoids recentring the whole panel on every unrelated frame.
pub fn reveal_focused(ctx: &egui::Context) {
    if !is_active(ctx) || ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
        return;
    }
    let focused = ctx.memory(|m| m.focused());
    let changed = ctx.data_mut(|d| {
        let id = egui::Id::unique("pc-hardware-keyboard-revealed-focus");
        let previous = d.get_temp::<Option<egui::Id>>(id).flatten();
        d.insert_temp(id, focused);
        previous != focused
    });
    if !changed {
        return;
    }
    if let Some(response) = focused.and_then(|id| ctx.read_response(id)) {
        response.scroll_to_me(Some(egui::Align::Center));
        ctx.request_repaint();
    }
}

fn is_active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("pc-hardware-keyboard-active"))).unwrap_or(false)
}

/// Publish the connection flag for helpers that only receive `Context` (focus painting).
pub fn begin_frame(app: &PhotocraftApp, ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("pc-hardware-keyboard-active"), app.keyboard.connected()));
    if app.keyboard.help_open {
        ctx.request_repaint();
    }
}

/// Shortcut text that never depends on optional Mac symbol glyphs in an embedding shell.
fn key_text(app: &PhotocraftApp, id: &str) -> String {
    shortcuts::effective_shortcut(app, id, shortcuts::default_shortcut(id).as_deref())
        .map(|s| s.replace('+', " + ").replace("Alt", "Option"))
        .unwrap_or_else(|| "—".into())
}

/// The keyboard shortcuts cheat sheet. Rows are generated from the effective bindings, so user
/// overrides and imported shortcut sets are shown accurately rather than a fixed list.
pub fn help_window(app: &mut PhotocraftApp, ctx: &egui::Context) {
    if !app.keyboard.help_open {
        return;
    }
    let mut open = true;
    let title = tl!("Keyboard Shortcuts");
    egui::Window::new(title)
        .id(egui::Id::unique("pc-hardware-keyboard-help"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(560.0)
        .default_height(560.0)
        .max_width(920.0)
        .max_height(ctx.content_rect().height() - 40.0)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(tl!("Use Tab and Shift+Tab to move between controls. Enter or Space activates the focused control."));
            });
            ui.add_space(8.0);
            let rows: &[(&str, &str)] = &[
                ("file.new", "New document"),
                ("file.open", "Open…"),
                ("file.save", "Save"),
                ("edit.undo", "Undo"),
                ("edit.redo", "Redo"),
                ("edit.cut", "Cut"),
                ("edit.copy", "Copy"),
                ("edit.paste", "Paste"),
                ("select.all", "Select All"),
                ("select.deselect", "Deselect"),
                ("edit.freeTransform", "Free Transform"),
                ("view.zoomIn", "Zoom In"),
                ("view.zoomOut", "Zoom Out"),
                ("view.fitOnScreen", "Fit on Screen"),
                ("view.actualPixels", "Actual Pixels"),
                ("window.nextDocument", "Next Document"),
                ("window.previousDocument", "Previous Document"),
                ("edit.search", "Search commands"),
                ("edit.keyboardShortcuts", "Keyboard Shortcuts…"),
            ];
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("pc-hardware-keyboard-help-grid").num_columns(2).spacing([24.0, 7.0]).striped(true).show(ui, |ui| {
                    for (id, fallback) in rows {
                        let label = crate::menus::UI_COMMANDS.iter().find(|c| c.0 == *id).map(|c| c.1).unwrap_or(fallback);
                        let label = photocraft_engine::commands::find(id).map(|c| c.label).unwrap_or(label);
                        ui.label(tl!(label));
                        let shortcut = key_text(app, id);
                        ui.label(egui::RichText::new(shortcut).family(egui::FontFamily::Proportional));
                        ui.end_row();
                    }
                    for tool in [
                        crate::state::Tool::Move,
                        crate::state::Tool::Brush,
                        crate::state::Tool::Eraser,
                        crate::state::Tool::Type,
                        crate::state::Tool::Zoom,
                        crate::state::Tool::Hand,
                    ] {
                        let id = crate::input::tool_shortcuts::id(tool);
                        ui.label(tl!(tool.label()));
                        let key = key_text(app, &id);
                        ui.label(egui::RichText::new(key).family(egui::FontFamily::Proportional));
                        ui.end_row();
                    }
                });
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(tl!("Arrow keys nudge a selection or layer. Space-drag pans the canvas. Hold Option while using a painting tool to sample a colour."));
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tl!("Keyboard Shortcuts…")).clicked() {
                    if let Err(error) = crate::menus::invoke(app, ctx, "edit.keyboardShortcuts", json!({})) {
                        app.ui.status = error;
                        app.ui.status_error = true;
                    } else {
                        app.keyboard.help_open = false;
                    }
                }
                if ui.button(tl!("Done")).clicked() {
                    app.keyboard.help_open = false;
                }
            });
        });
    if !open {
        app.keyboard.help_open = false;
    }
}

/// The toolbar entry is only shown while a hardware keyboard is connected, preserving the compact
/// touch chrome when no keyboard is present.
pub fn toolbar_button(app: &mut PhotocraftApp, ui: &mut egui::Ui) {
    if !app.keyboard.connected() {
        return;
    }
    let response = crate::icons::button(ui, "keyboard", 28.0, app.keyboard.help_open, tl!("Keyboard Shortcuts"));
    if response.clicked() {
        app.keyboard.toggle_help();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, KeyboardShortcut, Modifiers};
    use egui_kittest::kittest::Queryable;

    #[test]
    fn help_window_draws_effective_shortcuts_and_closes() {
        let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
        app.keyboard.set_connected(true);
        app.keyboard.set_help_open(true);
        let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1100.0, 760.0)).build_ui_state(
            |ui, app: &mut Box<PhotocraftApp>| {
                crate::i18n::set_current(crate::i18n::Lang::EN);
                help_window(app, ui.ctx());
            },
            app,
        );
        h.run_steps(4);
        assert!(h.query_by_label("Keyboard Shortcuts").is_some());
        assert!(h.query_by_label("Done").is_some());
        assert!(h.query_by_label("Undo").is_some(), "current shortcut rows are drawn");
        h.get_by_label("Done").click();
        h.run_steps(3);
        assert!(!h.state().keyboard.help_open);
    }

    #[test]
    fn tab_is_focus_navigation_only_while_connected() {
        let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
        let tab = KeyboardShortcut::new(Modifiers::NONE, Key::Tab);
        let backtab = KeyboardShortcut::new(Modifiers::SHIFT, Key::Tab);
        let mut bindings = vec![("window.togglePanels".to_string(), tab), ("window.toggle.dock".to_string(), backtab)];
        filter_shortcuts(&app, &mut bindings);
        assert_eq!(bindings.len(), 2);
        app.keyboard.set_connected(true);
        filter_shortcuts(&app, &mut bindings);
        assert!(bindings.is_empty());
    }
}
