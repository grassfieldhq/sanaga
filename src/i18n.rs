//! Interface languages. French is written in the code; the other languages are
//! tables in `assets/i18n/<code>.tsv` (one line per text: French, then the
//! translation, separated by a tab). A missing translation shows the English
//! one, then the French one.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// (code, name in its own language)
pub const LANGUAGES: [(&str, &str); 5] = [("fr", "Français"), ("en", "English"), ("es", "Español"), ("pt", "Português"), ("de", "Deutsch")];

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static TABLES: OnceLock<Vec<HashMap<&'static str, &'static str>>> = OnceLock::new();

fn parse(text: &'static str) -> HashMap<&'static str, &'static str> {
    let mut m = HashMap::new();
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('\t') {
            if !v.trim().is_empty() {
                // "\n" in the file stands for a line break
                let k: &'static str = if k.contains("\\n") { Box::leak(k.replace("\\n", "\n").into_boxed_str()) } else { k };
                let v: &'static str = if v.contains("\\n") { Box::leak(v.replace("\\n", "\n").into_boxed_str()) } else { v };
                m.insert(k, v);
            }
        }
    }
    m
}

fn tables() -> &'static Vec<HashMap<&'static str, &'static str>> {
    TABLES.get_or_init(|| {
        let mut all = vec![
            HashMap::new(),
            parse(include_str!("../assets/i18n/en.tsv")),
            parse(include_str!("../assets/i18n/es.tsv")),
            parse(include_str!("../assets/i18n/pt.tsv")),
            parse(include_str!("../assets/i18n/de.tsv")),
        ];
        if crate::system_look::grassfield() {
            say_vault(&mut all);
        }
        all
    })
}

/// In a Grassfield session the place where passwords are kept has the name
/// the system gives it (its Vault, "Coffre"), not "the system keyring".
fn say_vault(all: &mut [HashMap<&'static str, &'static str>]) {
    const FRENCH: [(&str, &str); 3] = [("Coffre du système (Secret Service)", "Coffre"), ("Coffre du système", "Coffre"), ("Coffre de votre système", "Coffre")];
    const ENGLISH: [(&str, &str); 7] = [
        ("The system keyring (Secret Service)", "Your Vault"),
        ("the system keyring (Secret Service)", "your Vault"),
        ("The system keyring", "Your Vault"),
        ("the system keyring", "your Vault"),
        ("your system's keyring", "your Vault"),
        ("your keyring", "your Vault"),
        ("the keyring", "your Vault"),
    ];
    let named = |text: &str, names: &[(&str, &str)]| -> Option<&'static str> {
        names.iter().any(|(from, _)| text.contains(from)).then(|| {
            let said = names.iter().fold(text.to_string(), |t, (from, to)| t.replace(from, to));
            &*Box::leak(said.into_boxed_str())
        })
    };
    // (the French texts are the keys of every table)
    let french = all[1].keys().filter_map(|k| Some((*k, named(k, &FRENCH)?))).collect();
    all[0] = french;
    for text in all[1].values_mut() {
        if let Some(said) = named(text, &ENGLISH) {
            *text = said;
        }
    }
}

/// The setting of a person who has chosen no language: the computer's, asked
/// again at every start (a computer switched to another language takes
/// Sanaga along; a language chosen in Sanaga stays).
pub const AUTO: &str = "auto";

/// The language of the computer, if Sanaga speaks it (else English). Read
/// once: Sanaga writes its own language in the environment afterwards, for
/// the web engine.
pub fn system_language() -> &'static str {
    static SYSTEM: OnceLock<&'static str> = OnceLock::new();
    SYSTEM.get_or_init(|| language_in(|var| std::env::var(var).ok()))
}

fn language_in(env: impl Fn(&str) -> Option<String>) -> &'static str {
    for var in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(v) = env(var) {
            for part in v.split(':') {
                let code = part.split(['_', '.', '@']).next().unwrap_or("").to_ascii_lowercase();
                if let Some((c, _)) = LANGUAGES.iter().find(|(c, _)| *c == code) {
                    return c;
                }
            }
        }
    }
    "en"
}

/// The languages to choose from: the computer's (named), then each.
pub fn choices() -> Vec<(&'static str, String)> {
    let own = LANGUAGES.iter().find(|(c, _)| *c == system_language()).map_or("", |(_, n)| n);
    std::iter::once((AUTO, tf("Celle de l’ordinateur ({})", &[&own]))).chain(LANGUAGES.iter().map(|(c, n)| (*c, n.to_string()))).collect()
}

/// Speak the language `code`, or the computer's (`AUTO`).
pub fn set_language(code: &str) {
    let code = if code == AUTO { system_language() } else { code };
    let i = LANGUAGES.iter().position(|(c, _)| *c == code).unwrap_or(1);
    CURRENT.store(i, Ordering::Relaxed);
}

pub fn language() -> &'static str {
    LANGUAGES[CURRENT.load(Ordering::Relaxed)].0
}

/// Translate an interface text (written in French in the code).
pub fn tr(s: &str) -> &str {
    let i = CURRENT.load(Ordering::Relaxed);
    if i == 0 && !crate::system_look::grassfield() {
        return s;
    }
    let t = tables();
    if i == 0 {
        return t[0].get(s).copied().unwrap_or(s);
    }
    t[i].get(s).or_else(|| t[1].get(s)).copied().unwrap_or(s)
}

/// A text about `n` things: its form for one, or for several. (French says
/// "0 page", the others "0 pages".)
pub fn tn(n: usize, one: &str, several: &str, args: &[&dyn Display]) -> String {
    let single = if language() == "fr" { n < 2 } else { n == 1 };
    tf(if single { one } else { several }, args)
}

/// A number with a decimal part, written as the language does ("1,5").
pub fn decimal(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    if language() == "en" {
        s
    } else {
        s.replace('.', ",")
    }
}

/// Translate a text with `{}` slots, then fill them in order.
pub fn tf(template: &str, args: &[&dyn Display]) -> String {
    let t = tr(template);
    let mut out = String::with_capacity(t.len() + 16);
    let mut it = args.iter();
    let mut rest = t;
    while let Some(p) = rest.find("{}") {
        out.push_str(&rest[..p]);
        if let Some(a) = it.next() {
            out.push_str(&a.to_string());
        }
        rest = &rest[p + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_load_and_fill() {
        set_language("en");
        assert_eq!(tr("Nouvel onglet"), "New tab");
        assert_eq!(tf("Groupe {}", &[&3]), "Group 3");
        set_language("fr");
        assert_eq!(tr("Nouvel onglet"), "Nouvel onglet");
        // every table keeps the same number of slots as the French text
        for t in tables().iter().skip(1) {
            for (k, v) in t {
                assert_eq!(k.matches("{}").count(), v.matches("{}").count(), "{k} / {v}");
            }
        }
    }

    /// "A 'word'" and "a : b" are not how French is written.
    #[test]
    fn french_texts_have_their_typography() {
        for key in parse(include_str!("../assets/i18n/en.tsv")).keys() {
            let letters: Vec<char> = key.chars().collect();
            let straight = letters.windows(3).any(|w| w[0].is_alphabetic() && w[1] == '\'' && w[2].is_alphabetic());
            let plain_space = letters.windows(2).enumerate().any(|(i, w)| {
                let end = letters.get(i + 2).is_none_or(|c| c.is_whitespace() || *c == ')');
                (w[0] == ' ' && matches!(w[1], ':' | ';' | '?' | '!') && end) || w == ['«', ' '] || w == [' ', '»']
            });
            assert!(!straight && !plain_space, "{key}");
            assert!(!key.contains("(s)"), "{key}");
        }
    }

    #[test]
    fn grassfield_calls_it_the_vault() {
        let mut all = vec![HashMap::new(), parse(include_str!("../assets/i18n/en.tsv"))];
        say_vault(&mut all);
        let key = "Clé enregistrée dans le Coffre du système.";
        assert_eq!((all[0][key], all[1][key]), ("Clé enregistrée dans le Coffre.", "Key saved in your Vault."));
        assert!(all[1].values().all(|t| !t.contains("keyring")), "{:?}", all[1].values().find(|t| t.contains("keyring")));
        assert!(all[0].values().all(|t| !t.contains("système (Secret") && !t.contains("Coffre du système")));
    }

    #[test]
    fn the_computers_language_is_read_from_its_locale() {
        let with = |pairs: &'static [(&str, &str)]| language_in(move |v| pairs.iter().find(|(k, _)| *k == v).map(|(_, x)| x.to_string()));
        assert_eq!(with(&[("LANG", "fr_CM.UTF-8")]), "fr");
        assert_eq!(with(&[("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "de_DE")]), "de");
        assert_eq!(with(&[("LANGUAGE", "sw:es"), ("LANG", "fr_FR")]), "es");
        assert_eq!((with(&[]), with(&[("LANG", "ja_JP")])), ("en", "en"));
    }
}
