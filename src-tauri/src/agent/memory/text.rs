//! Words of a memory as NOVA compares them, and what never goes into the memory.
//!
//! There is no embedding model here (only the chat model is guaranteed, and the user
//! doesn't want a local model): "semantic" recall comes from the model widening the
//! query with synonyms, and from this side matching word stems instead of exact words.

use std::collections::BTreeSet;

/// Words that say nothing about the topic, folded like `fold` does (German and English).
const STOPWORDS: &[&str] = &[
    "der", "die", "das", "den", "dem", "des", "ein", "eine", "einer", "eines", "einem", "einen", "und", "oder", "aber", "ich", "du", "er", "sie", "es", "wir",
    "ihr", "mein", "meine", "meinen", "meinem", "meiner", "meines", "dein", "deine", "deinen", "deinem", "deiner", "sein", "seine", "seinen", "unser",
    "unsere", "unseren", "unserem", "unserer", "euer", "eure", "ist", "sind", "war", "waren", "bin", "bist", "hat", "habe", "hast", "haben", "hatte",
    "hatten", "wird", "werden", "wurde", "wurden", "soll", "sollte", "sollen", "will", "wollte", "wollen", "mochte", "mochten", "kann", "konnen", "konnte",
    "muss", "mussen", "musste", "darf", "durfen", "mit", "fur", "von", "zu", "zum", "zur", "im", "in", "am", "an", "auf", "aus", "bei", "nach", "uber",
    "unter", "vor", "noch", "auch", "nur", "schon", "jetzt", "immer", "nicht", "kein", "keine", "keinen", "sehr", "mal", "was", "wie", "wo", "wer",
    "wann", "warum", "dass", "da", "hier", "dort", "so", "als", "wenn", "dann", "denn", "doch", "alles", "alle", "viel", "mehr", "dir", "mir", "mich",
    "dich", "uns", "euch", "ihm", "ihn", "ihnen", "man", "sich", "etwas", "welche", "welcher", "welches", "bitte", "gerade", "eigentlich", "nochmal",
    "letztes", "letzte", "letzten", "erzahlt", "gesagt", "gemeint", "weisst", "sowie", "ohne", "sowas", "heute", "dieser", "diese", "dieses", "diesen", "gibt", "geht", "mag",
    "the", "and", "or", "of", "to", "in", "on", "for", "is", "are", "was", "were", "be", "been", "it", "this", "that", "my", "your", "our", "you", "we",
    "with", "not", "what", "which", "about", "from", "have", "has", "had", "will", "would", "should", "can", "could", "do", "does", "did", "me", "us",
    "user", "nutzer",
];

/// Common endings, longest first. Stripping them lets "einbauen", "eingebaut" stay
/// apart but makes "Funktionen"/"Funktion" and "Wünsche"/"Wunsch" the same word.
const ENDINGS: &[&str] = &["ungen", "ung", "en", "er", "es", "em", "e", "n", "s"];

/// Lowercase without accents, like the full-text index (`remove_diacritics`): ä → a, ß → ss.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' | 'à' | 'á' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ò' | 'ó' | 'ô' | 'õ' => out.push('o'),
            'ü' | 'ù' | 'ú' | 'û' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'ß' => out.push_str("ss"),
            other => out.push(other),
        }
    }
    out
}

/// A crude German stem: one common ending off, as long as four letters stay.
pub fn stem(word: &str) -> String {
    for ending in ENDINGS {
        if let Some(rest) = word.strip_suffix(ending) {
            if rest.chars().count() >= 4 {
                return rest.to_string();
            }
        }
    }
    word.to_string()
}

/// The topic words of a text: folded, without stopwords and very short words, stemmed.
pub fn terms(text: &str) -> BTreeSet<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            let digits = w.chars().all(|c| c.is_ascii_digit());
            if digits { w.len() >= 2 } else { w.chars().count() >= 3 }
        })
        .filter(|w| !STOPWORDS.contains(w))
        .map(stem)
        .collect()
}

/// One term matches another the way the index's prefix search does ("steuer" finds
/// "steuerung"), both ways round as long as the shorter one has four letters.
pub fn term_matches(a: &str, b: &str) -> bool {
    a == b || (a.len().min(b.len()) >= 4 && (a.starts_with(b) || b.starts_with(a)))
}

/// How many of `wanted` turn up in `among`.
pub fn matched(wanted: &BTreeSet<String>, among: &BTreeSet<String>) -> usize {
    wanted.iter().filter(|w| among.iter().any(|a| term_matches(w, a))).count()
}

/// How close two memories are, 0 to 1: shared terms over all terms (Jaccard).
pub fn similarity(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = matched(a, b).min(matched(b, a));
    let union = a.len() + b.len() - shared;
    shared as f64 / union as f64
}

/// The same thing said again ("Am liebsten spiele ich Fortnite" / "Ich spiele am liebsten Fortnite").
pub const SAME: f64 = 0.85;
/// The same topic with something else said about it ("Mein Hauptspiel ist Fortnite" /
/// "Mein Hauptspiel ist jetzt Valorant"): maybe outdated or a contradiction.
pub const RELATED: f64 = 0.3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closeness {
    Same,
    Related,
    Apart,
}

pub fn closeness(a: &BTreeSet<String>, b: &BTreeSet<String>) -> Closeness {
    let score = similarity(a, b);
    let shared = matched(a, b).min(matched(b, a));
    if score >= SAME {
        Closeness::Same
    } else if score >= RELATED || (shared >= 3 && shared as f64 / a.len().min(b.len()) as f64 >= 0.6) {
        Closeness::Related
    } else {
        Closeness::Apart
    }
}

// ---------------------------------------------------------------------------
// Sensitive content
// ---------------------------------------------------------------------------

const SECRET_WORDS: &[&str] = &["passwort", "password", "kennwort", "passwd", "pin", "pincode", "puk", "zugangscode", "sicherheitscode", "cvv", "cvc", "tan"];

/// Why a text must not be remembered, if so. Checked for everything that goes into the
/// memory, from the model and from the page alike: what is in there is sent to the AI provider.
pub fn sensitive(text: &str) -> Option<&'static str> {
    if names_a_secret(text) {
        return Some("Das sieht nach einem Passwort, einer PIN oder einem Code aus. So etwas speichert NOVA nicht im Gedächtnis; dafür gibt es einen Passwort-Manager.");
    }
    if text.split_whitespace().any(looks_like_key) {
        return Some("Das sieht nach einem API-Schlüssel oder Zugangs-Token aus. So etwas speichert NOVA nicht im Gedächtnis.");
    }
    if has_iban(text) {
        return Some("Das enthält eine IBAN. Bankdaten speichert NOVA nicht im Gedächtnis.");
    }
    if has_card_number(text) {
        return Some("Das sieht nach einer Kreditkartennummer aus. Zahlungsdaten speichert NOVA nicht im Gedächtnis.");
    }
    None
}

/// "Mein Passwort ist …", "PIN: 1234", "die PIN fürs Handy lautet 0000".
fn names_a_secret(text: &str) -> bool {
    let folded = fold(text);
    for (end, word) in words_with_ends(&folded) {
        let secret = SECRET_WORDS.iter().any(|w| word == *w || (word.ends_with(w) && w.len() >= 6) || word == format!("{w}s"));
        if !secret {
            continue;
        }
        let after: String = folded[end..].chars().take(40).collect();
        if after.trim_start().starts_with([':', '=']) {
            return true;
        }
        let following: Vec<&str> = after.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(6).collect();
        if following.iter().any(|w| matches!(*w, "ist" | "lautet" | "heisst" | "is" | "lauten" | "sind")) && following.len() >= 2 {
            return true;
        }
        if following.iter().take(3).any(|w| w.len() >= 4 && w.chars().all(|c| c.is_ascii_digit())) {
            return true;
        }
    }
    false
}

/// The words of a text with the byte offset where each ends.
fn words_with_ends(text: &str) -> Vec<(usize, &str)> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                words.push((at, &text[from..at]));
                start = None;
            }
            _ => {}
        }
    }
    words
}

/// A token that looks generated: a known key prefix, or long and random.
fn looks_like_key(token: &str) -> bool {
    let token = token.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | ',' | ';' | '(' | ')' | '<' | '>' | '[' | ']'));
    const PREFIXES: &[&str] = &["sk-", "sk_live_", "sk_test_", "pk_live_", "rk_live_", "ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "akia", "aiza", "hf_", "npm_"];
    let lower = token.to_ascii_lowercase();
    if token.len() >= 20 && PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    // A JSON web token: three base64 parts.
    if token.starts_with("eyJ") && token.matches('.').count() == 2 && token.len() >= 30 {
        return true;
    }
    if token.len() < 28 || token.contains("://") || token.contains('\\') {
        return false;
    }
    if !token.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '=' | '.')) {
        return false;
    }
    let digits = token.chars().filter(char::is_ascii_digit).count();
    let upper = token.chars().filter(char::is_ascii_uppercase).count();
    let lower = token.chars().filter(char::is_ascii_lowercase).count();
    let distinct = token.chars().collect::<BTreeSet<_>>().len();
    digits >= 2 && lower + upper >= 8 && (upper >= 2 || digits >= 6) && distinct >= 14
}

/// IBAN lengths of the countries NOVA's users most likely bank in.
const IBAN_LENGTHS: &[(&str, usize)] = &[("DE", 22), ("AT", 20), ("CH", 21), ("LI", 21), ("LU", 20), ("NL", 18), ("BE", 16), ("FR", 27), ("IT", 27), ("ES", 24), ("GB", 22), ("PL", 28), ("DK", 18), ("SE", 24), ("NO", 15), ("FI", 18), ("IE", 22), ("PT", 25), ("CZ", 24)];

fn has_iban(text: &str) -> bool {
    let compact: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_uppercase).collect();
    for start in 0..compact.len() {
        let Some(&(_, length)) = IBAN_LENGTHS.iter().find(|(country, _)| compact[start..].starts_with(&country.chars().collect::<Vec<_>>())) else { continue };
        if start + length > compact.len() {
            continue;
        }
        let candidate: String = compact[start..start + length].iter().collect();
        if candidate.chars().all(|c| c.is_ascii_alphanumeric()) && candidate[2..4].chars().all(|c| c.is_ascii_digit()) && iban_checksum_ok(&candidate) {
            return true;
        }
    }
    false
}

/// ISO 13616: the country and check digits move to the end, letters become numbers, mod 97 is 1.
fn iban_checksum_ok(iban: &str) -> bool {
    let moved = format!("{}{}", &iban[4..], &iban[..4]);
    let mut rest: u32 = 0;
    for c in moved.chars() {
        let value = match c.to_digit(36) {
            Some(v) => v,
            None => return false,
        };
        for digit in value.to_string().chars() {
            rest = (rest * 10 + digit.to_digit(10).unwrap_or(0)) % 97;
        }
    }
    rest == 1
}

/// 13 to 19 digits, maybe in groups with spaces or dashes, that pass the Luhn check.
fn has_card_number(text: &str) -> bool {
    let mut digits = String::new();
    let mut gap = false;
    let check = |digits: &str| (13..=19).contains(&digits.len()) && luhn(digits);
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            gap = false;
        } else if (c == ' ' || c == '-') && !digits.is_empty() && !gap {
            gap = true;
        } else {
            if check(&digits) {
                return true;
            }
            digits.clear();
            gap = false;
        }
    }
    check(&digits)
}

fn luhn(digits: &str) -> bool {
    let sum: u32 = digits
        .chars()
        .rev()
        .filter_map(|c| c.to_digit(10))
        .enumerate()
        .map(|(i, d)| if i % 2 == 1 { if d * 2 > 9 { d * 2 - 9 } else { d * 2 } } else { d })
        .sum();
    sum % 10 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str) -> BTreeSet<String> {
        terms(text)
    }

    #[test]
    fn words_are_folded_and_stemmed() {
        assert_eq!(fold("Größe Übung"), "grosse ubung");
        assert_eq!(stem("funktionen"), "funktion");
        assert_eq!(stem("einbauen"), "einbau");
        assert_eq!(stem("ideen"), "idee");
        assert_eq!(stem("idee"), "idee");
        assert_eq!(stem("steuerung"), "steuer");
        assert_eq!(stem("steuern"), "steuer");
        assert_eq!(set("Was wollte ich noch alles in Nova einbauen?"), ["einbau", "nova"].iter().map(|s| s.to_string()).collect());
        assert!(set("Wünsche").contains("wunsch"));
    }

    #[test]
    fn the_same_thing_said_again_is_the_same() {
        let known = set("Am liebsten spiele ich Fortnite");
        assert_eq!(closeness(&set("Ich spiele am liebsten Fortnite."), &known), Closeness::Same);
        assert_eq!(closeness(&set("Mein Lieblingsspiel ist Fortnite"), &set("Lieblingsspiel: Fortnite")), Closeness::Same);
    }

    #[test]
    fn a_change_on_the_same_topic_is_related() {
        assert_eq!(closeness(&set("Mein Hauptspiel ist jetzt Valorant"), &set("Mein Hauptspiel ist Fortnite")), Closeness::Related);
        assert_eq!(closeness(&set("Das Minecraft-Projekt läuft auf Version 1.21 mit Fabric"), &set("Das Minecraft-Projekt läuft auf Version 1.20 mit Fabric")), Closeness::Related);
        assert_eq!(closeness(&set("Ich trinke morgens Kaffee ohne Zucker"), &set("Ich trinke morgens Tee ohne Zucker")), Closeness::Related);
    }

    #[test]
    fn different_topics_stay_apart() {
        assert_eq!(closeness(&set("Nova soll Minecraft steuern können"), &set("Mein Lieblingsspiel ist Minecraft")), Closeness::Apart);
        assert_eq!(closeness(&set("Das Minecraft-Projekt nutzt Fabric"), &set("Im Minecraft-Projekt bauen wir eine Burg am Meer")), Closeness::Apart);
        assert_eq!(closeness(&set("Ich mag Pizza"), &set("Meine Schwester heißt Lena")), Closeness::Apart);
    }

    #[test]
    fn secrets_are_refused() {
        for secret in [
            "Mein Passwort ist Sonne123!",
            "WLAN-Passwort: hallo1234",
            "Die PIN fürs Handy lautet 4711",
            "PIN 1234 für die Karte",
            "my password is hunter2",
            "Mein OpenAI-Key sk-proj-abcdefghijklmnopqrstuvwx1234",
            "Token ghp_16C7e42F292c6912E7710c838347Ae178B4a",
            "Nimm den Schlüssel AbC9dEf8GhI7jKl6MnO5pQr4StU3vWx2",
            "Meine IBAN ist DE89 3704 0044 0532 0130 00",
            "Karte 4111 1111 1111 1111 läuft 2027 ab",
            "Kreditkarte 5500-0000-0000-0004",
        ] {
            assert!(sensitive(secret).is_some(), "should refuse: {secret}");
        }
    }

    #[test]
    fn ordinary_notes_pass() {
        for fine in [
            "Ich habe mein Passwort vergessen und will einen Passwort-Manager",
            "Mein Lieblingsspiel ist Fortnite",
            "Das Minecraft-Projekt läuft auf Version 1.21.4",
            "Oma hat am 12.03.1950 Geburtstag",
            "Meine Handynummer endet auf 4711",
            "Die Pinsel liegen im Keller",
            "Nova soll https://github.com/example/nova-companion-relay-server-project verlinken",
            "Ruf 0171 2345678 an",
            "Die Bestellnummer ist 12345",
            "Ich höre beim Arbeiten Lo-Fi auf Spotify",
            "NOÖL ATÜ DEÄ",
        ] {
            assert_eq!(sensitive(fine), None, "should keep: {fine}");
        }
    }

    #[test]
    fn checksums_hold() {
        assert!(iban_checksum_ok("DE89370400440532013000"));
        assert!(!iban_checksum_ok("DE89370400440532013001"));
        assert!(luhn("4111111111111111"));
        assert!(!luhn("4111111111111112"));
    }
}
