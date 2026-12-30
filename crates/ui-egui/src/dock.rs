//! The remembered workspace: what `prefs.panelLayout` and a saved workspace hold, the chrome flags (`panels`) and the
//! dock's workspace (`docking`), and loading one back.
//!
//! The layout is saved when it changes: `panel_docking::apply`, the one path of every change (the dock pass's
//! included), calls [`persist`] while Remember Workspace Changes is on. The arrangement itself is `app.ui.docking`
//! (`panel_docking`); a save from before the workspace migrates once when it loads.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::PhotocraftApp;
use crate::state::{DockTabs, Panels};

/// What a saved layout holds: the chrome flags and the workspace.
pub fn snapshot(app: &PhotocraftApp) -> Value {
    crate::panel_docking::snapshot(app)
}

/// Remembers the layout in the preferences while Remember Workspace Changes is on, when it differs from the one
/// remembered.
pub fn persist(app: &mut PhotocraftApp) {
    if !app.session.prefs().workspace.remember_workspace_changes {
        return;
    }
    let now = snapshot(app);
    if app.session.prefs().panel_layout != now {
        app.session.prefs.remember(|prefs| prefs.panel_layout = now);
    }
}

/// Remembers the contextual task bar's two states, hidden and its place (pinned or not), in the remembered layout
/// while Remember Workspace Changes is on, as [`persist`] does for the rest of the layout (#19762). Hiding, pinning
/// and resetting the bar change no dock layout, so nothing saved them; the app calls this when it quits. Only those
/// two fields change: the rest of the remembered layout stays as its own saves left it. With no layout remembered
/// yet, a bar that is shown at automatic placement needs nothing saved, and nothing is; a hidden or pinned one is
/// saved as a `panels` object that holds only the bar's two fields (#20163). Remembering the whole layout there would
/// keep the default workspace and the other chrome flags as they are now, so a later release's default would never
/// reach the user: a launch reads a save with no workspace as the default one, and missing chrome flags as shown.
pub fn persist_task_bar(app: &mut PhotocraftApp) {
    if !app.session.prefs().workspace.remember_workspace_changes {
        return;
    }
    let mut saved = app.session.prefs().panel_layout.clone();
    let untouched = app.ui.panels.context_task_bar && app.ui.panels.task_bar == crate::state::TaskBarPlace::default();
    if saved.get("panels").and_then(Value::as_object).is_none() {
        if untouched {
            return;
        }
        if !saved.is_object() {
            saved = Value::Object(Map::new());
        }
        if let Some(layout) = saved.as_object_mut() {
            layout.insert("panels".into(), Value::Object(Map::new()));
        }
    }
    if let Some(panels) = saved.get_mut("panels").and_then(Value::as_object_mut) {
        panels.insert("context_task_bar".into(), Value::Bool(app.ui.panels.context_task_bar));
        match serde_json::to_value(app.ui.panels.task_bar) {
            Ok(place) => {
                panels.insert("task_bar".into(), place);
            }
            Err(err) => log::warn!("Preferences: could not save the task bar's place: {err}"),
        }
    }
    if app.session.prefs().panel_layout != saved {
        app.session.prefs.remember(|prefs| prefs.panel_layout = saved);
    }
}

/// Restores the remembered layout at launch. Unreadable parts keep their defaults.
pub fn restore(app: &mut PhotocraftApp) {
    if !app.session.prefs().workspace.remember_workspace_changes {
        return;
    }
    if app.session.prefs().panel_layout.is_null() {
        return;
    }
    let saved = app.session.prefs().panel_layout.clone();
    // Brush Settings is a transient window: a remembered workspace does not open it on a fresh launch, especially
    // with no document. A workspace switch keeps it as the workspace saved it.
    crate::panel_docking::load_at_launch(app, &saved);
    apply_panels(app, &saved);
}

/// Applies a saved layout (a workspace or `panelLayout`): its workspace, and its chrome flags when they read.
pub fn apply(app: &mut PhotocraftApp, v: &Value) {
    crate::panel_docking::load(app, v);
    apply_panels(app, v);
}

/// Applies the chrome flags of a saved layout, when they read.
fn apply_panels(app: &mut PhotocraftApp, v: &Value) {
    if let Some(saved) = v.get("panels")
        && let Ok(mut panels) = serde_json::from_value::<Panels>(saved.clone())
    {
        // The embedding host owns this flag, including for layouts that serialize it.
        panels.menu_bar = app.ui.panels.menu_bar;
        app.ui.panels = panels;
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "task_bar_persist_restart_tests.rs"]
mod task_bar_persist_restart_tests;

/// A dock panel group (one tab strip).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Group {
    /// Color | Swatches | Gradients | Patterns.
    Color,
    /// Properties | Adjustments.
    Properties,
    /// Character | Paragraph (not in the default workspace; Window › Character opens it, #150).
    Character,
    /// Navigator | Histogram | Info.
    Navigator,
    /// History | Actions | Layer Comps.
    History,
    /// Layers | Channels | Paths.
    Layers,
    /// Brushes presets.
    Brushes,
    /// ComfyUI Generation (Window › ComfyUI Generation; not in the default layout).
    Comfy,
}

impl Group {
    /// Photoshop Essentials order, top to bottom.
    pub const ALL: [Group; 8] =
        [Group::Color, Group::Properties, Group::Character, Group::Navigator, Group::History, Group::Layers, Group::Brushes, Group::Comfy];

    pub fn key(self) -> &'static str {
        match self {
            Group::Color => "color",
            Group::Properties => "properties",
            Group::Character => "character",
            Group::Navigator => "navigator",
            Group::History => "history",
            Group::Layers => "layers",
            Group::Brushes => "brushes",
            Group::Comfy => "comfy",
        }
    }

    /// Height (points, tab strip included) a group gets until the user resizes it, when the
    /// column has room.
    pub fn default_height(self) -> f32 {
        match self {
            Group::Color => 190.0,
            Group::Properties => 250.0,
            Group::Character => 270.0,
            Group::Navigator => 210.0,
            Group::History => 200.0,
            Group::Layers => 320.0,
            Group::Brushes => 200.0,
            Group::Comfy => 340.0,
        }
    }

    /// What a group left at its default height gives way down to so the filler (Layers) keeps
    /// [`Group::preferred_fill`] in a short column (#147). Content taller than this scrolls.
    pub fn compact_height(self) -> f32 {
        match self {
            Group::Color => 130.0,
            Group::Properties => 160.0,
            Group::Character => 160.0,
            Group::Navigator => 140.0,
            Group::History => 130.0,
            Group::Layers => 200.0,
            Group::Brushes => 150.0,
            Group::Comfy => 240.0,
        }
    }

    /// The height the filling group asks for before default-sized groups above it get their
    /// full defaults: Layers wants room for about ten rows at 900 pt (#147).
    pub fn preferred_fill(self) -> f32 {
        match self {
            Group::Layers => 500.0,
            Group::Brushes => 100.0,
            g => g.min_height(),
        }
    }

    /// The smallest height an expanded group can be dragged or squeezed to.
    pub fn min_height(self) -> f32 {
        match self {
            Group::Layers => 140.0,
            Group::Brushes => 100.0,
            _ => 80.0,
        }
    }

    pub fn tabs(self, pro: bool) -> &'static [&'static str] {
        match self {
            // Photoshop Essentials: Color | Swatches | Gradients | Patterns.
            Group::Color if pro => &["Color", "Swatches", "Gradients", "Patterns"],
            Group::Color => &["Swatches", "Color", "Gradients", "Patterns"],
            Group::Properties => &["Properties", "Adjustments"],
            Group::Character => &["Character", "Paragraph"],
            Group::Navigator => &["Navigator", "Histogram", "Info"],
            Group::History => &["History", "Actions", "Layer Comps"],
            Group::Layers => &["Layers", "Channels", "Paths"],
            Group::Brushes => &["Brushes"],
            Group::Comfy => &["Generate"],
        }
    }

    /// Tabs that lay out their own scrolling list and footer, or size themselves to the group
    /// (the Navigator's preview grows with it, as in Photoshop: #2726). Channels and Paths are
    /// Layers' siblings and do the same: wrapped in the dock's scroll area as well, the two nested
    /// areas shared the wheel, and where the outer content overflowed by one physical pixel (at
    /// 125 % scaling for some window heights) the footer and list moved a pixel as you scrolled (#6238).
    pub fn scrolls_itself(self, tab: usize) -> bool {
        matches!((self, tab), (Group::Layers, 0..=2) | (Group::History, 0) | (Group::History, 1) | (Group::Navigator, 0))
    }

    pub(crate) fn tab_mut(self, tabs: &mut DockTabs) -> &mut usize {
        match self {
            Group::Color => &mut tabs.color,
            Group::Properties => &mut tabs.properties,
            Group::Character => &mut tabs.character,
            Group::Navigator => &mut tabs.navigator,
            Group::History => &mut tabs.history,
            Group::Layers => &mut tabs.layers,
            Group::Brushes => &mut tabs.brushes,
            Group::Comfy => &mut tabs.comfy,
        }
    }

    /// The group for a `panels` / `dockTabs` key ("color", "properties", …).
    pub fn from_key(key: &str) -> Option<Group> {
        Group::ALL.into_iter().find(|g| g.key() == key)
    }
}

/// Order, heights, collapsed state and visibility of individual dock tabs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockLayout {
    /// Top-to-bottom order; a group missing here (say one added after the layout was saved)
    /// goes just below the nearest group that precedes it by default (or last).
    pub order: Vec<Group>,
    /// Heights the user dragged groups to (points, tab strip included). Unset = default.
    pub heights: BTreeMap<Group, f32>,
    /// Groups collapsed to their tab strip.
    pub collapsed: Vec<Group>,
    /// Names of tabs hidden by Close (not positions: Color/Swatches swap with the theme).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub hidden_tabs: BTreeMap<Group, Vec<String>>,
    /// Tab order per group, left to right, by name like `hidden_tabs` (#2272). A group missing
    /// here keeps its default order; unknown names are ignored and tabs missing from a list
    /// follow it in their default order. Anything unreadable falls back to the defaults.
    #[serde(rename = "tabOrder", alias = "tab_order", deserialize_with = "lenient_tab_order")]
    pub tab_order: BTreeMap<Group, Vec<String>>,
}

/// Read `tabOrder` keeping what makes sense: unknown groups, non-list values and non-string names
/// are dropped instead of failing the whole saved layout.
fn lenient_tab_order<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<Group, Vec<String>>, D::Error> {
    let v = Value::deserialize(d)?;
    let mut out = BTreeMap::new();
    for (k, names) in v.as_object().into_iter().flatten() {
        let (Some(g), Some(names)) = (Group::from_key(k), names.as_array()) else { continue };
        out.insert(g, names.iter().filter_map(Value::as_str).take(16).map(str::to_owned).collect());
    }
    Ok(out)
}

/// Upper bound on a stored height (guards against absurd values from `ui.set`).
const MAX_HEIGHT: f32 = 4000.0;

impl DockLayout {
    /// Every tab of `group` in the user's order (#2272), with its original index (the one
    /// `dockTabs`, commands and panel bodies use).
    pub fn ordered_tabs(&self, group: Group, pro: bool) -> Vec<(usize, &'static str)> {
        let all: Vec<(usize, &'static str)> = group.tabs(pro).iter().copied().enumerate().collect();
        let mut out: Vec<(usize, &'static str)> = Vec::with_capacity(all.len());
        for name in self.tab_order.get(&group).into_iter().flatten() {
            if let Some(&tab) = all.iter().find(|(_, n)| *n == name.as_str())
                && !out.contains(&tab)
            {
                out.push(tab);
            }
        }
        for tab in all {
            if !out.contains(&tab) {
                out.push(tab);
            }
        }
        out
    }

    /// Visible tabs in display order, retaining their original indices for commands and panel
    /// bodies.
    pub fn visible_tabs(&self, group: Group, pro: bool) -> Vec<(usize, &'static str)> {
        let hidden = self.hidden_tabs.get(&group);
        self.ordered_tabs(group, pro).into_iter().filter(|(_, name)| !hidden.is_some_and(|xs| xs.iter().any(|x| x.as_str() == *name))).collect()
    }

    /// Hide one tab; it can be reopened through Window › Panel.
    pub fn hide_tab(&mut self, group: Group, tab: usize, pro: bool) {
        let Some(&name) = group.tabs(pro).get(tab) else { return };
        let hidden = self.hidden_tabs.entry(group).or_default();
        if !hidden.iter().any(|x| x.as_str() == name) {
            hidden.push(name.to_owned());
        }
    }

    /// Restore the tab requested by the Window menu or icon rail.
    pub fn show_tab(&mut self, group: Group, tab: usize, pro: bool) {
        let Some(&name) = group.tabs(pro).get(tab) else { return };
        if let Some(hidden) = self.hidden_tabs.get_mut(&group) {
            hidden.retain(|n| n != name);
            if hidden.is_empty() {
                self.hidden_tabs.remove(&group);
            }
        }
    }

    /// Every group once, in display order.
    pub fn order(&self) -> Vec<Group> {
        let mut out: Vec<Group> = Vec::with_capacity(Group::ALL.len());
        for g in &self.order {
            if !out.contains(g) {
                out.push(*g);
            }
        }
        // Missing groups slot in below their default predecessor, so a group new to an old
        // saved layout (Character) never lands below Layers and takes over as the filler.
        for (i, g) in Group::ALL.iter().enumerate() {
            if out.contains(g) {
                continue;
            }
            let prev = Group::ALL.iter().take(i).rev().find_map(|p| out.iter().position(|x| x == p));
            match prev {
                Some(at) => out.insert(at + 1, *g),
                None => out.push(*g),
            }
        }
        out
    }

    pub fn is_collapsed(&self, g: Group) -> bool {
        self.collapsed.contains(&g)
    }

    pub fn set_collapsed(&mut self, g: Group, on: bool) {
        self.collapsed.retain(|c| *c != g);
        if on {
            self.collapsed.push(g);
        }
    }

    /// The stored (or default) height, sanitised.
    pub fn height(&self, g: Group) -> f32 {
        match self.heights.get(&g) {
            Some(h) if h.is_finite() => h.clamp(g.min_height(), MAX_HEIGHT),
            _ => g.default_height(),
        }
    }
}

// ----------------------------------------------------------------------------- portrait touch drawer

/// The panels and the canvas in the space left by the menus, bars and toolbar. Portrait Touch
/// Interface replaces the framework dock with the canvas alone, the tool strip on top and the
/// group drawer below (craft-ui docks only to a screen's side edges, and a portrait iPad has no
/// side to give); desktop docking is `crate::panel_docking::show`.
pub fn dock_area(app: &mut PhotocraftApp, ui: &mut egui::Ui) {
    use crate::theme::Tokens;
    let t = Tokens::get(ui.ctx());
    // The drag-summoned layer tray strip runs before the panels draw, so on the release frame it
    // still sees the drag the Layers panel clears later in the same pass (layer_tray.rs).
    crate::panels::layer_tray::drag_strip(app, ui);
    if crate::touch::portrait(app, ui.ctx()) {
        // All side panels before the central one (egui's panel order), the drawer under the
        // canvas (the tool strip is a top panel now; egui stacks bottom panels above whatever
        // bottom chrome was declared before them, so the drawer lands directly below the canvas).
        touch_drawer(app, ui);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(crate::prefs_ui::pasteboard_color(app).unwrap_or(t.canvas)))
            .show(ui, |ui| crate::canvas::document_area(app, ui));
        return;
    }
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| crate::panel_docking::show(app, ui, false));
}

/// The panel drawer below the portrait canvas: one button per panel group (the side rail's
/// icons), the picked group's tabs and body over the canvas, closed by tapping it again. The
/// bodies are the dock's own (`crate::panels::dock_body`), and the selected tab is remembered
/// per group like the desktop dock's.
fn touch_drawer(app: &mut PhotocraftApp, ui: &mut egui::Ui) {
    use crate::theme::Tokens;
    let t = Tokens::get(ui.ctx());
    let open = app.touch_drawer;
    let pro = t.pro;
    let entries = drawer_entries(app);
    let bar = 52.0;
    let body = if open.is_some() { (ui.ctx().input(|i| i.content_rect()).height() * 0.4).clamp(220.0, 360.0) } else { 0.0 };
    egui::Panel::bottom("touch_panels")
        .resizable(false)
        .exact_size(bar + body)
        .frame(egui::Frame::NONE.fill(t.chrome).inner_margin(egui::Margin::symmetric(6, 4)))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("touch-drawer-groups").auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(3.0, 2.0);
                    for (group, _icon, name) in entries {
                        if ui.selectable_label(open == Some(group), tl!(name)).clicked() {
                            app.touch_drawer = (open != Some(group)).then_some(group);
                        }
                    }
                    ui.separator();
                    crate::panels::layer_tray::footer_button(app, ui, None, &mut Vec::new());
                });
            });
            let Some(group) = open else { return };
            let tabs = group.tabs(pro);
            let tab = *group.tab_mut(&mut app.ui.dock_tabs);
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
                for (index, label) in tabs.iter().enumerate() {
                    if ui.selectable_label(index == tab, egui::RichText::new(tl!(label)).text_style(egui::TextStyle::Small)).clicked() {
                        *group.tab_mut(&mut app.ui.dock_tabs) = index;
                    }
                }
            });
            ui.add_space(2.0);
            let tab = *group.tab_mut(&mut app.ui.dock_tabs);
            egui::ScrollArea::vertical()
                .id_salt(("touch-drawer-body", group.key()))
                .auto_shrink([false, false])
                .max_height(ui.available_height())
                .min_scrolled_height(ui.available_height())
                .show(ui, |ui| crate::panels::dock_body(app, ui, group, tab));
        });
}

/// The portrait drawer's buttons, in order: one per panel group. A build without image
/// generation (crate::generation) shows no Generate button.
pub(crate) fn drawer_entries(app: &PhotocraftApp) -> Vec<(Group, &'static str, &'static str)> {
    [
        (Group::Layers, "layers", tl!("Layers")),
        (Group::Properties, "sliders-horizontal", tl!("Properties")),
        (Group::Color, "palette", tl!("Color & Swatches")),
        (Group::Navigator, "navigation", tl!("Navigator")),
        (Group::History, "clock", tl!("History")),
        (Group::Brushes, "brush", tl!("Brushes")),
        (Group::Character, "type", tl!("Character")),
        (Group::Comfy, "sparkles", tl!("Generate")),
    ]
    .into_iter()
    .filter(|(group, _, _)| *group != Group::Comfy || app.generation.offered())
    .collect()
}

/// The docking layout's protected canvas panel: the document area beside the dock.
pub(crate) fn canvas_panel(app: &mut PhotocraftApp, ui: &mut egui::Ui) {
    use crate::theme::Tokens;
    let t = Tokens::get(ui.ctx());
    let backdrop = if app.ui.view.hides_chrome() { egui::Color32::BLACK } else { crate::prefs_ui::pasteboard_color(app).unwrap_or(t.canvas) };
    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(backdrop)).show(ui, |ui| crate::canvas::document_area(app, ui));
}

/// The dock's narrowest width (points).
pub(crate) const DOCK_MIN_WIDTH: f32 = 250.0;

/// What the dock leaves the toolbar and the canvas when it is widest (points).
const DOCK_LEAVES: f32 = 400.0;

/// The dock's width range (points) in a window `window_width` wide.
pub(crate) fn dock_width_range(window_width: f32) -> std::ops::RangeInclusive<f32> {
    let max = if window_width.is_finite() { (window_width - DOCK_LEAVES).max(520.0) } else { 520.0 };
    DOCK_MIN_WIDTH..=max
}

pub(crate) fn dock_width_id() -> egui::Id {
    egui::Id::unique("dock-width-request")
}

/// Set the right dock's width on the next frame (`ui.set {dockWidth}`); clamped to its range.
pub fn request_dock_width(ctx: &egui::Context, w: f32) {
    let range = dock_width_range(ctx.content_rect().width());
    let w = if w.is_finite() { w.clamp(*range.start(), *range.end()) } else { *range.start() };
    ctx.data_mut(|d| d.insert_temp(dock_width_id(), w));
}

/// One dock group's tab content, drawn by the framework panel registry (or the app's own
/// generation panel for `Group::Comfy`).
pub(crate) fn dock_body(app: &mut PhotocraftApp, ui: &mut egui::Ui, group: Group, tab: usize) {
    let pro = crate::theme::Tokens::get(ui.ctx()).pro;
    if group == Group::Comfy {
        if app.generation.offered() {
            crate::panels::comfy_panel::show(app, ui);
        }
        return;
    }
    let label = group.tabs(pro).get(tab).copied().unwrap_or("");
    let id = match (group, label) {
        (Group::Color, "Color") => "color",
        (Group::Color, "Swatches") => "swatches",
        (Group::Color, "Gradients") => "gradients",
        (Group::Color, "Patterns") => "patterns",
        (Group::Properties, "Properties") => "properties",
        (Group::Properties, "Adjustments") => "adjustments",
        (Group::Character, "Character") => "character",
        (Group::Character, "Paragraph") => "paragraph",
        (Group::Navigator, "Navigator") => "navigator",
        (Group::Navigator, "Histogram") => "histogram",
        (Group::Navigator, "Info") => "info",
        (Group::History, "History") => "history",
        (Group::History, "Actions") => "actions",
        (Group::History, "Layer Comps") => "layerComps",
        (Group::Layers, "Layers") => "layers",
        (Group::Layers, "Channels") => "channels",
        (Group::Layers, "Paths") => "paths",
        (Group::Brushes, _) => "brushes",
        _ => return,
    };
    crate::panel_docking::body(app, ui, id);
}
