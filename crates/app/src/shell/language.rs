// Port of KiCad 10.0.8 common/pgm_base.cpp (PGM_BASE::SetLanguage, SetLanguageIdentifier) and common/eda_base_frame.cpp (EDA_BASE_FRAME::AddMenuLanguageList).

use kelvin_engine::i18n::{DEFAULT_LABEL, LANGUAGES_LIST, Translations, language_by_label, locale_data_path, system_locale};

pub const PARTLY_TRANSLATED: &str = "Partly translated: untranslated text appears in English";
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::common_settings::new_common_settings;

use super::State;
use crate::dialogs::{app_settings, session_only};
use crate::shell::feedback::Kind;

const FULL_WIDTH_COLON: u32 = 0xff1a;

pub fn languages() -> impl Iterator<Item = (usize, &'static str)> {
    LANGUAGES_LIST.iter().take_while(|language| !language.label.is_empty()).map(|language| language.label).enumerate()
}

pub fn load() -> Translations {
    let mut translations = Translations::english();
    if !session_only() {
        let label = app_settings(new_common_settings).system_language;
        let roots: Vec<_> = locale_data_path().into_iter().collect();
        let _ = translations.set_language(&label, &roots, system_locale().as_deref());
    }
    translations
}

fn save_language(label: &str) {
    let Some(dir) = user_settings_dir() else { return };
    let mut common = new_common_settings();
    let _ = common.load_from_file(Some(&dir));
    common.values.system_language = label.to_owned();
    common.values.fill_session_values();
    common.save_to_file(Some(&dir), false);
}

impl State {
    pub fn tr<'a>(&'a self, text: &'a str) -> &'a str {
        self.translations.gettext(text)
    }

    pub fn tr_as<'a>(&'a self, own: &'a str, message: &'a str) -> &'a str {
        let translated = self.tr(message);
        if translated == message { own } else { translated.trim_end_matches(|last: char| last == ':' || last as u32 == FULL_WIDTH_COLON || last.is_whitespace()) }
    }

    pub fn tr_with(&self, template: &str, words: &[&str]) -> String {
        let mut parts = self.tr(template).split("%s");
        let first = parts.next().unwrap_or_default().to_owned();
        parts.zip(words).fold(first, |text, (part, word)| text + word + part)
    }

    pub fn action_name(&self, action: super::keymap::Action) -> String {
        self.tr(&self.keymap.binding(action).name).to_owned()
    }

    pub fn select_language(&mut self, index: usize) {
        let Some((_, label)) = languages().nth(index) else { return };
        let roots: Vec<_> = locale_data_path().into_iter().collect();
        let outcome = self.translations.set_language(label, &roots, system_locale().as_deref());
        if !session_only() {
            save_language(label);
        }
        if let Err(error) = outcome {
            self.say(Kind::Refusal { near: None }, "Language", error.to_string());
        }
        if let Some(mut form) = self.palette.form.take() {
            form.retranslate(self);
            self.palette.form = Some(form);
        }
    }

    pub fn is_selected_language(&self, label: &str) -> bool {
        language_by_label(label).is_some() && self.translations.language_label() == label
    }

    pub fn partly_translated(&self) -> bool {
        let label = self.translations.language_label();
        label != DEFAULT_LABEL && language_by_label(label).is_some_and(|language| language.canonical_name != "en")
    }
}
