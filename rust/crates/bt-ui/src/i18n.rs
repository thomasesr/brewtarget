// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/i18n.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/Localization.cpp

//! What the interface says, in the language the brewer reads.
//!
//! Fluent rather than a table of strings: twenty-three languages bring plurals and genders
//! that a table cannot express, and Fluent is the one format that lets a translator write
//! `{ $count ->` without the interface having to know the rule for their language.
//!
//! English is compiled in and every other language is fetched.  That way a label is never a
//! bare message key -- the worst a failed fetch can do is leave the screen in English, which
//! is what it would have been anyway.

use std::borrow::Cow;

use dioxus::prelude::*;
pub use fluent_bundle::FluentArgs;
use fluent_bundle::{FluentBundle, FluentResource};
use unic_langid::LanguageIdentifier;

/// The English catalogue, which is always there.
const ENGLISH: &str = include_str!("../assets/i18n/en.ftl");

/// One language the interface can be read in.
///
/// `Localization::languageInfo` in the Qt application, less the flag: a flag is a country and
/// several of these are spoken in a dozen of them.  The native name is new here -- Qt shows
/// each name translated into the *current* language, which is no help to someone who has set
/// Greek by accident and is looking for the way back.
pub struct Language {
    /// The ISO 639-1 code, which is also the catalogue's file name.
    pub code: &'static str,
    pub english: &'static str,
    pub native: &'static str,
}

/// Every language the Qt application offers, in its order: alphabetical by English name.
pub const LANGUAGES: &[Language] = &[
    Language { code: "eu", english: "Basque", native: "Euskara" },
    Language { code: "ca", english: "Catalan", native: "Català" },
    Language { code: "zh", english: "Chinese", native: "中文" },
    Language { code: "cs", english: "Czech", native: "Čeština" },
    Language { code: "da", english: "Danish", native: "Dansk" },
    Language { code: "nl", english: "Dutch", native: "Nederlands" },
    Language { code: "en", english: "English", native: "English" },
    Language { code: "et", english: "Estonian", native: "Eesti" },
    Language { code: "fr", english: "French", native: "Français" },
    Language { code: "gl", english: "Galician", native: "Galego" },
    Language { code: "de", english: "German", native: "Deutsch" },
    Language { code: "el", english: "Greek", native: "Ελληνικά" },
    Language { code: "hu", english: "Hungarian", native: "Magyar" },
    Language { code: "it", english: "Italian", native: "Italiano" },
    Language { code: "lv", english: "Latvian", native: "Latviešu" },
    Language { code: "nb", english: "Norwegian Bokmål", native: "Norsk bokmål" },
    Language { code: "pl", english: "Polish", native: "Polski" },
    Language { code: "pt", english: "Portuguese", native: "Português" },
    Language { code: "ru", english: "Russian", native: "Русский" },
    Language { code: "sr", english: "Serbian", native: "Српски" },
    Language { code: "es", english: "Spanish", native: "Español" },
    Language { code: "sv", english: "Swedish", native: "Svenska" },
    Language { code: "tr", english: "Turkish", native: "Türkçe" },
];

/// Which languages have a catalogue to read.
///
/// Only English so far.  A language appears in the selector as soon as its catalogue is in
/// `assets/i18n/`, so adding one is adding a file and naming it here -- there is no third
/// place that has to agree.
pub const TRANSLATED: &[&str] = &["en"];

/// The language on screen, and the messages that go with it.
pub struct Catalogue {
    code: String,
    bundle: FluentBundle<FluentResource>,
}

impl Catalogue {
    /// The compiled-in English, which is what the interface starts in and falls back to.
    fn english() -> Self {
        Self::parse("en", ENGLISH).expect("the compiled-in English catalogue parses")
    }

    /// A catalogue read from Fluent source.  `None` if the source will not parse at all.
    fn parse(code: &str, source: &str) -> Option<Self> {
        let identifier: LanguageIdentifier = code.parse().ok()?;
        // Fluent isolates interpolations with marks that read as rubbish in a browser, where
        // the surrounding text is already in the right direction.
        let mut bundle = FluentBundle::new(vec![identifier]);
        bundle.set_use_isolating(false);
        // A resource with errors in it still carries every message that did parse, which is
        // better for a translator than refusing the lot over one stray brace.
        // English goes in first and the chosen language over the top of it, so a message the
        // translator has not reached yet reads in English rather than as its own key.  The
        // plural rules stay the chosen language's, which is wrong only for the messages that
        // are not translated anyway.
        let english = FluentResource::try_new(ENGLISH.to_owned()).unwrap_or_else(|(partial, _)| partial);
        bundle.add_resource_overriding(english);
        if code != "en" {
            let resource = FluentResource::try_new(source.to_owned()).unwrap_or_else(|(partial, _)| partial);
            bundle.add_resource_overriding(resource);
        }
        Some(Self { code: code.to_owned(), bundle })
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    /// What one message says, with whatever it needs filled in.
    fn format(&self, key: &str, args: Option<&FluentArgs>) -> Option<String> {
        let pattern = self.bundle.get_message(key)?.value()?;
        let mut errors = Vec::new();
        let text = self.bundle.format_pattern(pattern, args, &mut errors);
        // Errors here are a translator's mistake -- a missing variable, say -- and what comes
        // back still reads, so it is shown rather than swallowed into a blank label.
        Some(match text {
            Cow::Borrowed(text) => text.to_owned(),
            Cow::Owned(text) => text,
        })
    }
}

/// The catalogue the whole interface reads from.
///
/// Global rather than a context: every label on every screen wants it, and a context that one
/// page forgot to provide would bring that page down rather than merely leave it in English.
/// Reading it subscribes the component, so choosing another language redraws the interface.
pub static CATALOGUE: GlobalSignal<Catalogue> = Signal::global(Catalogue::english);

/// Read one message in the language on screen.
///
/// A key with no message anywhere -- not even in English -- comes back as itself.  That is a
/// mistake in the interface rather than in a translation, and showing the key is how it gets
/// noticed.
pub fn message(key: &str) -> String {
    look_up(key, None).unwrap_or_else(|| key.to_owned())
}

/// Read one message with values filled into it.
pub fn message_with(key: &str, args: FluentArgs) -> String {
    look_up(key, Some(&args)).unwrap_or_else(|| key.to_owned())
}

/// Read a message, whether or not there is an interface running.
///
/// `CATALOGUE` is a Dioxus signal, and reading one outside a running interface panics.  A
/// label is always read inside one -- but the code that *writes* the label is ordinary Rust,
/// and a test that calls it has no interface around it.  Falling back to the compiled-in
/// English keeps such code callable rather than making it every caller's problem.
fn look_up(key: &str, args: Option<&FluentArgs>) -> Option<String> {
    if dioxus::core::Runtime::try_current().is_some() {
        return CATALOGUE.read().format(key, args);
    }
    thread_local! {
        static OUTSIDE: Catalogue = Catalogue::english();
    }
    OUTSIDE.with(|english| english.format(key, args))
}

/// Show the interface in another language.
///
/// English is compiled in, so it is immediate.  Anything else is a catalogue that has to be
/// fetched; until one exists there is nothing to fetch, and `TRANSLATED` says so.
pub fn set_language(code: &str) {
    if CATALOGUE.read().code() == code {
        return;
    }
    if code == "en" || !TRANSLATED.contains(&code) {
        *CATALOGUE.write() = Catalogue::english();
        return;
    }
    if let Some(catalogue) = Catalogue::parse(code, "") {
        *CATALOGUE.write() = catalogue;
    }
}

/// Which language to start in, given what the brewer chose and what the browser asks for.
///
/// `Localization::loadSettings` does the same: the setting wins, and "system" means whatever
/// the machine is set to, narrowed to a language the interface actually has.
pub fn resolve(chosen: &str) -> &'static str {
    let wanted = if chosen == "system" { system_language() } else { chosen.to_owned() };
    // `pt-BR` and `pt_PT` both mean the Portuguese catalogue here, as they do in Qt.
    let short = wanted.split(['-', '_']).next().unwrap_or("en").to_lowercase();
    TRANSLATED.iter().find(|code| **code == short).copied().unwrap_or("en")
}

/// What the machine is set to.
#[cfg(target_arch = "wasm32")]
fn system_language() -> String {
    web_sys::window().and_then(|window| window.navigator().language()).unwrap_or_else(|| "en".to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn system_language() -> String {
    "en".to_owned()
}

/// One message, by key: `t!("brewday-steps")`, or `t!("recipe-steps", count = 3)`.
#[macro_export]
macro_rules! t {
    ($key:literal) => { $crate::i18n::message($key) };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::i18n::FluentArgs::new();
        $(args.set(stringify!($name), $value);)+
        $crate::i18n::message_with($key, args)
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The catalogue the interface ships with has to parse, or every label on every screen is
    /// its own key.  `include_str!` would catch a missing file; only this catches a broken one.
    #[test]
    fn the_english_catalogue_parses_and_answers() {
        let english = Catalogue::english();
        assert_eq!(english.code(), "en");
        assert_eq!(english.format("options-language", None).as_deref(), Some("Language"));
    }

    #[test]
    fn a_message_takes_the_values_put_into_it() {
        let english = Catalogue::english();
        let mut args = FluentArgs::new();
        args.set("name", "Deutsch (German)");
        assert_eq!(
            english.format("options-language-untranslated", Some(&args)).as_deref(),
            Some("Deutsch (German) — not translated yet"),
        );
    }

    /// A label is usually read while the interface is drawing it, but the code that builds
    /// one -- `Which::title`, say -- is ordinary Rust that a test calls with no interface
    /// around it.  Reading a Dioxus signal there would panic, so it must not be reached.
    #[test]
    fn a_message_can_be_read_with_no_interface_running() {
        assert_eq!(message("options-language"), "Language");
        assert_eq!(message("kind-hops"), "Hops");
    }

    /// A key nothing defines comes back as itself rather than as an empty label.
    #[test]
    fn an_unknown_key_is_its_own_answer() {
        assert_eq!(Catalogue::english().format("no-such-message", None), None);
    }

    /// Only the languages with a catalogue are offered, and anything else falls back to
    /// English -- including the regional codes a browser sends, like `pt-BR`.
    #[test]
    fn the_language_asked_for_is_narrowed_to_one_there_is() {
        assert_eq!(resolve("en"), "en");
        assert_eq!(resolve("de"), "en", "no German catalogue yet");
        assert_eq!(resolve("pt-BR"), "en");
        assert_eq!(resolve("nonsense"), "en");
    }

    /// Every language the selector offers needs a code Fluent will accept, or choosing it
    /// would quietly do nothing.
    #[test]
    fn every_language_has_a_usable_code() {
        for language in LANGUAGES {
            assert!(
                language.code.parse::<LanguageIdentifier>().is_ok(),
                "{} is not a language identifier",
                language.code,
            );
            assert!(!language.native.is_empty(), "{} has no name of its own", language.english);
        }
        assert_eq!(LANGUAGES.len(), 23, "the languages Localization::languageInfo lists");
    }
}
