//! Fonts the user imports into the Type tool. Unlike the bundled and served catalogs, these
//! files live in the app's own data directory and are registered again at startup. The shared
//! font database does the parsing; this module handles picking, durable copies, and waking text
//! layers that were laid out before a face arrived.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::PhotocraftApp;

/// Source formats the document picker offers. iOS's picker is intentionally unfiltered, and the
/// extension is checked again after reading, so files from iCloud and Files behave identically.
pub const FONT_EXTS: &[&str] = &["ttf", "otf", "ttc", "otc"];
/// Internal blob suffix: content addressing makes the source name irrelevant and avoids path
/// traversal, collisions, and a second copy when the same bytes are picked under another name.
const STORE_EXT: &str = "pcfont";
const MAX_FONT_BYTES: usize = 256 << 20;

/// Content digest → family names already registered in this process.
static KNOWN: Mutex<Option<HashMap<[u8; 32], Vec<String>>>> = Mutex::new(None);

fn known() -> std::sync::MutexGuard<'static, Option<HashMap<[u8; 32], Vec<String>>>> {
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn cached(hash: &[u8; 32]) -> Option<Vec<String>> {
    known().as_ref()?.get(hash).cloned()
}

fn remember(hash: [u8; 32], families: &[String]) {
    known().get_or_insert_with(HashMap::new).entry(hash).or_insert_with(|| families.to_vec());
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    *blake3::hash(bytes).as_bytes()
}

fn hex_digest(hash: &[u8; 32]) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

fn supported_name(name: &str) -> bool {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    FONT_EXTS.contains(&ext.as_str())
}

/// Register and persist one picked font. `dir` is the platform's `Fonts` directory. Returns the
/// family names read from the file; an already-known family is still a successful import because
/// the file may add another weight or style to it.
pub fn import_bytes(app: &mut PhotocraftApp, name: &str, bytes: Vec<u8>, dir: &Path) -> Result<Vec<String>, String> {
    if !supported_name(name) {
        return Err(crate::i18n::t("Choose a TrueType, OpenType or font collection file (.ttf, .otf, .ttc, .otc).").to_string());
    }
    if bytes.len() > MAX_FONT_BYTES {
        return Err(crate::i18n::t("This font is larger than 256 MB and can't be imported.").to_string());
    }
    let hash = digest(&bytes);
    if let Some(families) = cached(&hash) {
        // Another window may have imported the same bytes before this one; still make sure this
        // app's store has a copy, but don't append the same faces to the shared database again.
        store(dir, hash, &bytes)?;
        refresh_layers(app, &families);
        report(app, name, &families);
        return Ok(families);
    }
    // `register_font_data` sanitizes collections and returns no family for malformed data;
    // validate before creating the persistent store, so a broken picker selection leaves no file
    // for every later launch to retry. A later write error is reported and keeps this session's
    // registered face, but does not claim that the import will survive a restart.
    let families = {
        let mut engine = photocraft_text::shared().lock().unwrap_or_else(|e| e.into_inner());
        engine.fonts.register_font_data(bytes.clone())
    };
    if families.is_empty() {
        return Err(crate::i18n::t("This file is not a readable TrueType or OpenType font.").to_string());
    }
    store(dir, hash, &bytes)?;
    remember(hash, &families);
    refresh_layers(app, &families);
    report(app, name, &families);
    Ok(families)
}

fn report(app: &mut PhotocraftApp, name: &str, families: &[String]) {
    app.ui.status_error = false;
    let file = Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string());
    let template = crate::i18n::t("Imported {font} from {file}");
    app.ui.status = crate::i18n::fmt(template, &[("font", &families.join(", ")), ("file", &file)]);
}

/// Copy a valid font into the app store. Returns false when those bytes were already saved.
fn store(dir: &Path, hash: [u8; 32], bytes: &[u8]) -> Result<bool, String> {
    let digest = hex_digest(&hash);
    let path = dir.join(format!("{digest}.{STORE_EXT}"));
    if path.is_file() {
        return Ok(false);
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".{digest}.{STORE_EXT}.tmp"));
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    match std::fs::rename(&tmp, &path) {
        Ok(()) => Ok(true),
        // Another instance won the same name; its bytes have the same hash.
        Err(_) if path.is_file() => {
            let _ = std::fs::remove_file(&tmp);
            Ok(false)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e.to_string())
        }
    }
}

/// Register every readable file in the app's font directory. Invalid or partially written files
/// are skipped and left untouched: startup must not fail because one imported file was damaged.
/// Called each frame until the shared database is ready, so a slow desktop system-font scan does
/// not block app creation.
pub fn restore(app: &mut PhotocraftApp) {
    if app.custom_fonts_loaded {
        return;
    }
    let Some(dir) = app.services.font_import_dir.clone() else {
        app.custom_fonts_loaded = true;
        return;
    };
    if photocraft_text::try_shared().is_none() {
        return;
    }
    app.custom_fonts_loaded = true;
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(STORE_EXT)))
        .collect();
    files.sort();
    let mut restored = Vec::new();
    for path in files {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if bytes.len() > MAX_FONT_BYTES {
            continue;
        }
        let hash = digest(&bytes);
        if let Some(families) = cached(&hash) {
            restored.extend(families);
            continue;
        }
        let mut engine = photocraft_text::shared().lock().unwrap_or_else(|e| e.into_inner());
        let families = engine.fonts.register_font_data(bytes);
        if !families.is_empty() {
            remember(hash, &families);
            restored.extend(families);
        }
    }
    if !restored.is_empty() {
        refresh_layers(app, &restored);
    }
}

/// Ask the platform picker for one font and import it into `dir`. `salt` identifies the font
/// control that opened the picker so only that control selects the imported family afterwards.
pub fn pick(app: &mut PhotocraftApp, salt: &str, dir: PathBuf) -> Result<(), String> {
    app.font_import_target = Some(salt.to_string());
    app.pick_file_bytes_filtered(FONT_EXTS, move |app, name, bytes| {
        let families = import_bytes(app, &name, bytes, &dir)?;
        app.font_import_result = Some(families);
        Ok(serde_json::Value::Null)
    })?;
    Ok(())
}

/// Take the family imported for this font control, if its file picker has completed.
pub fn take_result(app: &mut PhotocraftApp, salt: &str) -> Option<String> {
    if app.font_import_target.as_deref() != Some(salt) {
        return None;
    }
    let families = app.font_import_result.take()?;
    app.font_import_target = None;
    families.into_iter().next()
}

/// Re-render existing text that uses an imported family. The served-font helper also covers the
/// first History snapshot and documents busy with a background job; a busy document is retried by
/// the next edit rather than moved under the job.
fn refresh_layers(app: &mut PhotocraftApp, families: &[String]) {
    let mut layers = Vec::new();
    super::served_fonts::pick(&app.session, families, &mut layers);
    if !layers.is_empty() {
        let _ = app.session.refresh_type_layers(&layers);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn stored_fonts_restore_into_a_new_app() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("photocraft-font-restore-{}-{unique}", std::process::id()));
        let mut first = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
        import_bytes(&mut first, "Restore.ttf", photocraft_text::fonts::INTER_REGULAR.to_vec(), &dir).unwrap();
        drop(first);
        let mut restored = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services { font_import_dir: Some(dir.clone()), ..Default::default() });
        restored.custom_fonts_loaded = false;
        restore(&mut restored);
        assert!(restored.custom_fonts_loaded);
        assert!(photocraft_text::shared().lock().unwrap_or_else(|e| e.into_inner()).fonts.has_family("Inter"));
        // A missing directory is harmless and only attempted once per app instance.
        let mut missing =
            PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services { font_import_dir: Some(dir.join("missing")), ..Default::default() });
        restore(&mut missing);
        assert!(missing.custom_fonts_loaded);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_validates_name_and_data_before_saving() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("photocraft-custom-fonts-{}-{unique}", std::process::id()));
        let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
        assert!(import_bytes(&mut app, "not-a-font.ttf", b"not a font".to_vec(), &dir).is_err());
        assert!(!dir.exists(), "invalid data creates no persistent store");
        assert!(import_bytes(&mut app, "photo.png", photocraft_text::fonts::INTER_REGULAR.to_vec(), &dir).is_err());
        let families = import_bytes(&mut app, "My Font.ttf", photocraft_text::fonts::INTER_REGULAR.to_vec(), &dir).unwrap();
        assert!(families.iter().any(|f| f == "Inter"), "{families:?}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(!app.ui.status_error);
        // Same bytes under another name are already stored; no second file is created.
        import_bytes(&mut app, "Copy.otf", photocraft_text::fonts::INTER_REGULAR.to_vec(), &dir).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
