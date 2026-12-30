use std::borrow::Cow;

use super::{AppearanceMode, Color32, PhotocraftApp, json, prefs};
use crate::theme::AppTheme;
use craft::menu::{Node, ThemeChoice, ThemeLabels, ThemeMenu};
use craft::theme::{Mode, ModeChoice, Selection, ThemeDef, ThemeId, ThemePair, Variants};
use craft::ui::runtime::env::system_appearance;
use photocraft_engine::prefs::PasteboardSlot;

/// The GPU canvas's gamut warning colours from Preferences › Transparency & Gamut.
pub fn canvas_style(app: &PhotocraftApp) -> crate::gpu_canvas::CanvasStyle {
    let t = &app.session.prefs().transparency_and_gamut;
    let f = |c: [u8; 3]| c.map(|v| v as f32 / 255.0);
    let g = t.gamut_color();
    crate::gpu_canvas::CanvasStyle { gamut_color: f(g), gamut_opacity: t.gamut_warning_opacity as f32 / 100.0 }
}

/// The pasteboard colour slot a document draws and the pasteboard menu writes: Artboards for a document with at least
/// one artboard, whatever the tool, else the slot of the screen mode. Focus and Immersive show the body only, like Full
/// Screen, and share its slot.
pub fn pasteboard_slot(app: &PhotocraftApp, doc: Option<&photocraft_doc::Document>) -> PasteboardSlot {
    use craft::ui::shell::ScreenMode;
    if doc.is_some_and(photocraft_doc::Document::has_artboards) {
        return PasteboardSlot::Artboards;
    }
    match app.ui.view.screen_mode {
        ScreenMode::Standard => PasteboardSlot::Standard,
        ScreenMode::FullScreenWithMenuBar => PasteboardSlot::FullScreenWithMenus,
        mode if mode.body_only() => PasteboardSlot::FullScreen,
        _ => PasteboardSlot::Standard,
    }
}

/// The pasteboard slot of the active document.
pub fn active_pasteboard_slot(app: &PhotocraftApp) -> PasteboardSlot {
    pasteboard_slot(app, app.session.active().map(|st| &*st.doc))
}

/// The colour pasteboard `slot` holds in Preferences › Interface (`None` = the theme's default canvas).
pub fn slot_color(app: &PhotocraftApp, slot: PasteboardSlot) -> Option<Color32> {
    use prefs::CanvasColor;
    let (color, custom) = app.session.prefs().interface.pasteboard(slot);
    Some(match color {
        CanvasColor::Default => return None,
        CanvasColor::Black => Color32::BLACK,
        CanvasColor::DarkGray => Color32::from_gray(51),
        CanvasColor::MediumGray => Color32::from_gray(98),
        CanvasColor::LightGray => Color32::from_gray(191),
        CanvasColor::Custom => prefs::parse_hex(custom).map_or(Color32::GRAY, |c| Color32::from_rgb(c[0], c[1], c[2])),
    })
}

/// Pasteboard colour of the active document's slot (`None` = the theme's default canvas).
pub fn pasteboard_color(app: &PhotocraftApp) -> Option<Color32> {
    slot_color(app, active_pasteboard_slot(app))
}

/// The suite theme and mode the preferences show: the slot of the appearance mode, which `Auto`
/// takes from the system.
pub(super) fn selected_theme(interface: &prefs::Interface, system: Option<egui::Theme>) -> (ThemeId, bool) {
    let (slot, dark) = selected_slot(interface, system);
    (ThemeId::parse(slot).unwrap_or_else(|_| ThemeId::suite_default()), dark)
}

/// The theme id the mode shows, as the preferences hold it, and whether that mode is dark.
fn selected_slot(interface: &prefs::Interface, system: Option<egui::Theme>) -> (&str, bool) {
    let light = match interface.appearance_mode {
        AppearanceMode::Light => true,
        AppearanceMode::Dark => false,
        AppearanceMode::Auto => system == Some(egui::Theme::Light),
    };
    (if light { &interface.light_theme } else { &interface.dark_theme }, !light)
}

pub(crate) fn cycle_appearance(app: &mut PhotocraftApp, ctx: &egui::Context) {
    let next = match app.session.prefs().interface.appearance_mode {
        AppearanceMode::Auto => AppearanceMode::Light,
        AppearanceMode::Light => AppearanceMode::Dark,
        AppearanceMode::Dark => AppearanceMode::Auto,
    };
    if let Err(e) = app.run("prefs.set", json!({"path": "interface.appearanceMode", "value": next.name()})) {
        app.ui.status = e;
        return;
    }
    sync_appearance(app, ctx);
}

/// Darken Interface (⇧⌘F1, `lighter` false) and Lighten Interface (⇧⌘F2): the next of
/// Photoshop's four brightnesses from the theme on screen ([`saved_look`]), stopping at either end, as in
/// Photoshop. Another theme steps from the nearest brightness: Medium Gray for a dark one, Light
/// Gray for a light one. The choice is saved like picking it in Preferences › Interface.
pub(crate) fn step_brightness(app: &mut PhotocraftApp, ctx: &egui::Context, lighter: bool) -> Result<(), String> {
    let brightnesses = AppTheme::brightnesses();
    let current = saved_look(app, ctx);
    let at = brightnesses.iter().position(|k| *k == current).unwrap_or(if current.is_dark() { 1 } else { 2 });
    let next = if lighter { (at + 1).min(brightnesses.len() - 1) } else { at.saturating_sub(1) };
    let Some(theme) = brightnesses.get(next) else { return Ok(()) };
    if *theme == current {
        return Ok(());
    }
    app.save_theme(theme)?;
    sync_appearance(app, ctx);
    Ok(())
}

/// The Appearance menu over PhotoCraft's themes (its palettes, in its Light Theme and Dark Theme orders), the saved
/// mode and slots, and the favourites.
fn theme_menu(app: &PhotocraftApp) -> ThemeMenu {
    let interface = &app.session.prefs().interface;
    let (light, dark) = (AppTheme::light_row(), AppTheme::dark_row());
    let ids = |row: &[AppTheme]| row.iter().map(|theme| theme.id().clone()).collect::<Vec<_>>();
    let themes: Vec<ThemeDef> = merged_rows(&ids(&light), &ids(&dark))
        .into_iter()
        .filter_map(|(id, variants)| {
            // Each row's name is PhotoCraft's for the theme in that mode (`photocraft_rows`).
            let mut def = app.framework.suite().theme(&id)?;
            def.variants = variants;
            Some(def)
        })
        .collect();
    let slot = |value: &str| ThemeId::parse(value).unwrap_or_else(|_| ThemeId::suite_default());
    let shown = Selection {
        theme: ThemePair { light: slot(&interface.light_theme), dark: slot(&interface.dark_theme) },
        mode: match interface.appearance_mode {
            AppearanceMode::Auto => ModeChoice::System,
            AppearanceMode::Light => ModeChoice::Light,
            AppearanceMode::Dark => ModeChoice::Dark,
        },
        contrast: Default::default(),
        motion: Default::default(),
        size: Default::default(),
        text_size: Default::default(),
        set: Default::default(),
    };
    let favorites: Vec<ThemeId> = interface.favorite_themes.iter().filter_map(|f| ThemeId::parse(f).ok()).collect();
    ThemeMenu::of(&themes, &shown).favorites(&favorites)
}

/// The themes of the Light Theme row `light` and the Dark Theme row `dark` as one list, each once with the modes it is
/// offered in, ordered so that its light themes keep `light`'s order and its dark themes `dark`'s where the two agree.
fn merged_rows(light: &[ThemeId], dark: &[ThemeId]) -> Vec<(ThemeId, Variants)> {
    let mut out: Vec<(ThemeId, Variants)> = Vec::new();
    let mut push = |id: &ThemeId| {
        let variants = match (light.contains(id), dark.contains(id)) {
            (true, true) => Variants::Both,
            (true, false) => Variants::LightOnly,
            _ => Variants::DarkOnly,
        };
        if !out.iter().any(|(listed, _)| listed == id) {
            out.push((id.clone(), variants));
        }
    };
    let mut rest = light.iter();
    for id in dark {
        // The light themes before a theme both rows have come first.
        if light.contains(id) {
            for before in rest.by_ref() {
                push(before);
                if before == id {
                    break;
                }
            }
        }
        push(id);
    }
    rest.for_each(&mut push);
    out
}

/// PhotoCraft's Appearance menu rows: the shared menu's, with PhotoCraft's name for each theme in its mode, and
/// Import Theme… greyed, as PhotoCraft has no theme import yet.
fn photocraft_rows(nodes: &mut [Node], app: &PhotocraftApp) {
    for node in nodes {
        match node {
            Node::Item(item) => match ThemeChoice::from_command(&item.command) {
                Some(ThemeChoice::Theme { id, dark, .. }) => item.label = app.framework.theme_name(&id, dark),
                Some(ThemeChoice::Import) => item.enabled = false,
                _ => {}
            },
            Node::Submenu { children, .. } => photocraft_rows(children, app),
            _ => {}
        }
    }
}

/// The "Appearance" submenu: the mode radios, the favourites, the Light Theme and Dark Theme submenus, Next Mode,
/// Import Theme… (greyed) and Appearance Settings….
pub fn theme_submenu(app: &PhotocraftApp, labels: &ThemeLabels) -> Node {
    let mut submenu = theme_menu(app).submenu(labels);
    photocraft_rows(std::slice::from_mut(&mut submenu), app);
    submenu
}

/// The OS's light or dark mode, `None` where it gives no answer.
pub(super) fn system_theme(_app: &PhotocraftApp, ctx: &egui::Context) -> Option<egui::Theme> {
    system_appearance(ctx).appearance.mode.map(|mode| match mode {
        Mode::Dark => egui::Theme::Dark,
        _ => egui::Theme::Light,
    })
}

/// Resolve an absolute pixels-per-point preference without multiplying the OS DPI twice.
/// Monitor dimensions are physical pixels, independent of window size and UI zoom.
pub(super) fn display_scale(pref: prefs::UiScale, native: Option<f32>) -> f32 {
    let native = native.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    match pref {
        // The system's scale, fractional ones included (125%, 150%, 175%: #1072), and 100% on a
        // large 4K display run unscaled (#1278); 200% there is a fixed choice.
        prefs::UiScale::Auto => native,
        fixed => fixed.name().parse::<f32>().map_or(1.0, |pct| pct / 100.0),
    }
}

pub(super) fn sync_display_scale(app: &mut PhotocraftApp, ctx: &egui::Context) {
    // The zoom factor must be recomputed only when there is a new frame to measure: hidden
    // logic ticks replay the last shown frame's input (same time), and re-measuring into that
    // stale input — with the pending zoom applications that run between the ticks — is what
    // let the factor chase its own tail at the tick rate. One recompute per fresh input.
    let at = ctx.input(|i| i.time);
    if app.prefs_rt.touch_synced_at.is_some_and(|t| t == at) {
        return;
    }
    app.prefs_rt.touch_synced_at = Some(at);
    let native = ctx.native_pixels_per_point();
    let native_scale = native.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    let base = display_scale(app.session.prefs().interface.ui_scale, native);
    // Touch Interface magnifies everything: finger targets want ~40% more than a pointer's
    // density. The canvas image is unaffected (View::zoom is device pixels per document
    // pixel), exactly like a UI Scale choice. Capped so the magnified desktop layout still
    // fits: an 11-inch iPad in portrait is 834 pt wide, and at the full touch factor the
    // design space left (595 pt) is under the desktop minimum window (760 pt), where dialogs
    // and the dock stop fitting — so the factor shrinks to the room there is.
    let scale = base * touch_scale(app, ctx, base);
    ctx.set_zoom_factor(scale / native_scale);
    sync_touch_scroll(app, ctx);
}

/// The Touch Interface factor for this frame's screen: [`crate::theme::TOUCH_UI_SCALE`] when the
/// magnified desktop minimum still fits, shrinking towards 1 as the screen narrows below that.
/// Measured in design points — the screen at the chosen UI Scale before the touch factor is
/// applied — never in egui points: `content_rect` shrinks as the UI zooms (`pixels_per_point` =
/// zoom × native), so a factor read off it feeds back on itself (zoom up → screen smaller →
/// factor down → screen larger → …) and never settles; the whole UI then oscillates between two
/// zooms every frame, which on an iPad reads as the page zooming endlessly by itself (no iPad is
/// wide enough at ×1.4 for the shrunken rest to still fit, so every device lands in the cycle).
///
/// The measurement is the screen's physical size over the chosen scale. The platform's rects
/// arrive divided by an unknown zoom generation — egui-winit takes the raw input with the
/// previously applied zoom and egui applies the pending zoom in `begin_pass`, so within one
/// pass `content_rect` and `pixels_per_point` are a generation apart, and multiplying them
/// divides the screen by the wrong factor: the requested factor then chases its own tail
/// (delayed feedback — frozen at the wrong zoom, or oscillating, depending on where it lands;
/// a wide screen's clamp absorbs the error and hides it, a portrait screen shows it). The
/// physical size is constant across generations, so it is what gets remembered: every recent
/// request is a candidate for the zoom that divided the rects, and a candidate that
/// reconstructs the remembered size confirms it; only a genuine resize (rotation, split view)
/// reconstructs nothing, and re-measures with the generation the platform had at its take.
fn touch_scale(app: &mut PhotocraftApp, ctx: &egui::Context, base: f32) -> f32 {
    if !app.session.prefs().interface.touch_ui {
        app.prefs_rt.touch_zoom = None;
        app.prefs_rt.touch_zoom_prev = None;
        app.prefs_rt.touch_screen = None;
        app.prefs_rt.touch_screen_misses = 0;
        return 1.0;
    }
    let content = ctx.input(|i| i.content_rect());
    let insets = ctx.input(|i| i.safe_area_insets().0);
    let native = ctx.input(|i| i.viewport().native_pixels_per_point).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    let full = content.size() + egui::vec2(insets.left + insets.right, insets.top + insets.bottom);
    let remembered = app.prefs_rt.touch_screen.filter(|s| {
        [1.0f32, ctx.zoom_factor(), app.prefs_rt.touch_zoom.unwrap_or(1.0), app.prefs_rt.touch_zoom_prev.unwrap_or(1.0)].iter().any(|z| {
            let d = full * *z;
            (d.x - s.x).abs() < s.x.max(1.0) * 0.03 && (d.y - s.y).abs() < s.y.max(1.0) * 0.03
        })
    });
    // First frames (or a genuine resize): the platform took its metrics before this pass's
    // pending application, so the generation that divided the rects is the older request. A
    // resize is the only case that reaches here in normal running — hidden logic passes can
    // leave the rects a generation the candidates above don't name for a few frames, and
    // re-measuring into that gap is what froze the zoom at the wrong value; the gap heals by
    // itself once the requests are constant again, so the re-measure waits out a run of
    // misses instead of trusting a single one.
    const RESIZE_AFTER_MISSES: u32 = 30;
    let screen = match remembered {
        Some(s) => {
            app.prefs_rt.touch_screen_misses = 0;
            s
        }
        None => {
            app.prefs_rt.touch_screen_misses += 1;
            match app.prefs_rt.touch_screen {
                Some(s) if app.prefs_rt.touch_screen_misses < RESIZE_AFTER_MISSES => s,
                _ => full * app.prefs_rt.touch_zoom_prev.unwrap_or_else(|| ctx.zoom_factor()),
            }
        }
    };
    app.prefs_rt.touch_screen = Some(screen);
    let design = screen * native / base;
    let fit = (design.x / crate::touch::MIN_DESIGN_WIDTH).min(design.y / crate::touch::MIN_DESIGN_HEIGHT);
    let scale = fit.clamp(1.0, crate::theme::TOUCH_UI_SCALE);
    app.prefs_rt.touch_zoom_prev = app.prefs_rt.touch_zoom;
    app.prefs_rt.touch_zoom = Some(scale);
    scale
}

/// Interface › Touch Interface: scroll bars a finger can grab without hover — wide and always
/// visible, not the thin floating ones that appear under a pointer. Written only on change, so
/// a theme rebuild (which resets the style) re-syncs on the next frame.
pub(super) fn sync_touch_scroll(app: &PhotocraftApp, ctx: &egui::Context) {
    let t = crate::theme::Tokens::get(ctx);
    let mut want = crate::theme::scroll_style(&t);
    if app.session.prefs().interface.touch_ui && !t.bevel {
        want = egui::style::ScrollStyle::solid();
        want.bar_width = crate::theme::TOUCH_SCROLL_BAR_WIDTH;
    }
    ctx.global_style_mut(|s| {
        if s.spacing.scroll != want {
            s.spacing.scroll = want;
        }
    });
}

/// The zoom factor over the native pixels per point that gives `pref`'s scale. The craft runtime
/// sets the same one before each frame (`app/framework.rs`).
pub(crate) fn interface_zoom(pref: prefs::UiScale, ctx: &egui::Context) -> f32 {
    let native = ctx.native_pixels_per_point();
    let native_scale = native.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    display_scale(pref, native) / native_scale
}

/// The one Tooltips switch on the Notifications page (#17388): egui never shows a tooltip whose
/// delay is infinite. Re-checked every frame because a theme change
/// rebuilds the style; that's one style read, and a write only when it differs.
pub(super) fn sync_tooltips(app: &PhotocraftApp, ctx: &egui::Context) {
    let p = app.session.prefs();
    let delay = if p.tooltips_on() { crate::theme::TOOLTIP_DELAY } else { f32::INFINITY };
    if ctx.global_style().interaction.tooltip_delay != delay {
        ctx.global_style_mut(|s| s.interaction.tooltip_delay = delay);
    }
}

/// The Interface settings the theme on screen follows: the saved ones, with the mode and themes picked in the open
/// Preferences window over them, which show before OK or Apply saves them and are gone after Cancel (#25942).
fn shown_interface(app: &PhotocraftApp) -> Cow<'_, prefs::Interface> {
    let saved = &app.session.prefs().interface;
    match super::dialogs::theme_preview(app) {
        Some(preview) => Cow::Owned(preview.over(saved)),
        None => Cow::Borrowed(saved),
    }
}

/// The Highlight Color on screen: the open Preferences window's pick, else the saved one (#25950).
pub(crate) fn shown_highlight(app: &PhotocraftApp) -> prefs::HighlightColor {
    shown_interface(app).highlight_color
}

/// The theme to derive a saved choice from: the one on screen, or the saved one while the screen shows an unsaved pick
/// of the open Preferences window, which must not reach the saved settings before OK or Apply (#25942).
pub(crate) fn saved_look(app: &PhotocraftApp, ctx: &egui::Context) -> AppTheme {
    if !app.framework.preview_shown {
        return app.ui.theme.clone();
    }
    let (id, dark) = selected_theme(&app.session.prefs().interface, system_theme(app, ctx));
    app.framework.theme_for(&id, dark, ctx)
}

/// Whether `shown` ([`shown_interface`]) selects another theme or mode than the saved appearance does, so what is on
/// screen is a pick of the open Preferences window. Compared with the saved preferences, not with the window's own
/// baseline: a pick that matches what was saved meanwhile, or a mode set back to the saved one with a pick left in the
/// slot not in use, shows the saved look and is no preview.
fn shows_pick(app: &PhotocraftApp, shown: &prefs::Interface, system: Option<egui::Theme>) -> bool {
    selected_slot(shown, system) != selected_slot(&app.session.prefs().interface, system)
}

/// Shows the theme the saved appearance mode and slots select, or the open Preferences window's
/// pick over them ([`shown_interface`]), without changing them, when it isn't the one on screen.
/// Runs every frame, so it only compares the slot's id and the mode; a slot the suite can't
/// resolve, shown as the mode's default, resolves again only when
/// `Framework::sync_theme` reports a change.
pub(crate) fn sync_appearance(app: &mut PhotocraftApp, ctx: &egui::Context) {
    // A restored or embedding-supplied pin must not suppress native appearance events.
    ctx.set_theme(egui::ThemePreference::System);
    // The native service also covers Wayland sessions where winit has no system theme.
    let system = system_theme(app, ctx);
    let interface = shown_interface(app);
    let (slot, dark) = selected_slot(&interface, system);
    let picked = shows_pick(app, &interface, system);
    let shown = &app.ui.theme;
    let on_screen = dark == shown.is_dark() && (slot == shown.id().as_str() || app.framework.shows_fallback_for(slot, shown));
    drop(interface);
    if on_screen {
        // The look stays, but whether it is still a pick may have changed: the saved appearance can have come to select
        // it (an outside write, or the desktop's mode), and Cancel can have ended the window's pick.
        app.framework.preview_shown = picked;
        return;
    }
    show_selected_theme(app, ctx);
}

/// Resolves the theme the appearance mode and slots select ([`shown_interface`]) and shows it when it differs
/// from the one on screen: also after the suite moved (`Framework::sync_theme`), when a library
/// theme's definition may have changed under the same id.
pub(crate) fn show_selected_theme(app: &mut PhotocraftApp, ctx: &egui::Context) {
    let system = system_theme(app, ctx);
    let interface = shown_interface(app);
    let (id, dark) = selected_theme(&interface, system);
    let previewing = shows_pick(app, &interface, system);
    drop(interface);
    let loading = app.framework.theme_availability(&id) == Err(crate::app::framework::ThemeUnavailable::Loading);
    // A saved library theme the suite is loading: a saved look stays until the suite's read shows it. A Preferences pick
    // shows at once, and a look that was a pick does not stay when the selection has left it (Cancel, the mode set back,
    // another pick or slot): then the theme shows as far as the suite has it.
    if loading && !previewing && !app.framework.preview_shown {
        return;
    }
    let selected = app.framework.theme_for(&id, dark, ctx);
    if app.ui.theme != selected {
        app.apply_theme(ctx, selected);
    }
    app.framework.preview_shown = previewing;
}

#[cfg(test)]
#[path = "canvas_gray_entries_tests.rs"]
mod canvas_gray_entries_tests;
