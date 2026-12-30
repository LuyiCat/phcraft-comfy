//! Persistent WebAssembly plug-ins for sandboxed shells whose picker returns file contents.
//!
//! Desktop keeps its existing per-process `plugin.install` and preference-folder workflow. A
//! shell with `Services::plugin_import_dir` instead owns one `<manifest id>.wasm` per import in
//! its container; the folder is restored after preferences load on every launch.

use serde_json::{Value, json};

use crate::PhotocraftApp;

/// Restore the container's plug-ins without changing the user's separate preference folder.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn restore(app: &mut PhotocraftApp) {
    let Some(dir) = app.services.plugin_import_dir.clone().filter(|dir| dir.is_dir()) else { return };
    match app.session.execute("plugin.reload", json!({"path": dir.to_string_lossy()})) {
        Ok(report) => {
            if let Some(failed) = report.get("failed").and_then(Value::as_array).and_then(|failed| failed.first()) {
                app.ui.status = failed.get("error").and_then(Value::as_str).unwrap_or("A saved plug-in could not be loaded").to_string();
                app.ui.status_error = true;
            }
        }
        Err(e) => {
            app.ui.status = format!("Saved plug-ins could not be loaded: {e}");
            app.ui.status_error = true;
        }
    }
}

