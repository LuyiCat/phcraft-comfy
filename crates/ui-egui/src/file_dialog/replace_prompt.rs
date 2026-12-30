//! A save asks before replacing a file that the save dialog did not ask about. The dialog asks
//! only about the name it answers, and the app can change that name afterwards: it gives a name
//! without an extension the suggested file's (#5039), and lowercases the extension when
//! Preferences ▸ File Handling › Lowercase Extension is on. When a file exists under the changed
//! name, Replace writes over it and Cancel ends the save like the save dialog's Cancel.
//!
//! The prompt is a `StandardPrompt` on the dialog host: `ui.dialog.confirm` replaces the file and
//! `ui.dialog.cancel` keeps it. The file dialog stays open until it is answered
//! ([`PhotocraftApp::file_dialog_open`]).

use craft::ui::dialog::{PromptAnswer, PromptChoice, StandardPrompt};

use crate::PhotocraftApp;
use crate::dialogs::alerts;
use crate::file_open::display_name;

/// The save the prompt holds back, so `answer` takes only this prompt's answer.
struct HeldReplace;

/// Opens the prompt about `path`, the file a save writes to for `answered`, the save dialog's
/// answer.
pub(crate) fn open(app: &mut PhotocraftApp, answered: &str, path: &str) {
    let message = crate::i18n::fmt(tl!("“{name}” already exists. Replace it?"), &[("name", display_name(path).as_str())]);
    // A platform with no dialog of its own (`save_dialog_unconfirmed`, the iPad) answered the
    // path itself: there is no second name to explain, only what the two buttons do.
    let detail = if answered == path {
        tl!("Replace writes over the existing file; Cancel keeps it.").to_string()
    } else {
        crate::i18n::fmt(tl!("The name in the save dialog was “{name}”."), &[("name", display_name(answered).as_str())])
    };
    let prompt = StandardPrompt::custom(message)
        .title(tl!("Save"))
        .paragraph(detail)
        .button(PromptChoice::Proceed, tl!("Replace"))
        .button(PromptChoice::Cancel, tl!("Cancel"))
        .tag(HeldReplace);
    let _ = alerts::open_prompt(app, prompt);
}

/// Whether the replace prompt is still open.
pub(crate) fn pending(app: &PhotocraftApp) -> bool {
    alerts::prompt_tagged::<HeldReplace>(app).is_some()
}

/// The `PROMPTS` entry: Replace writes the held file, Cancel ends the save. `false` for another
/// family's answer.
pub(crate) fn answer(app: &mut PhotocraftApp, _ctx: &egui::Context, answer: &mut PromptAnswer) -> bool {
    if answer.take_tag::<HeldReplace>().is_none() {
        return false;
    }
    let replace = answer.choice == PromptChoice::Proceed;
    if let Err(error) = app.answer_replace(replace) {
        crate::dialogs::alerts::report_error(app, error);
    }
    true
}
