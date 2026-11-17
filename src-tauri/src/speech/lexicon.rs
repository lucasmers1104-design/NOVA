//! The user's own pronunciations ("Willow Ziraptor" said the way they say it),
//! spliced into the phonemes NOVA's voices speak. The text itself never
//! changes: eSpeak NG phonemizes everything around a dictionary word as
//! always, and the word's stored IPA goes in at its place. eSpeak's output has
//! no word positions, so the text is cut at the dictionary words first and each
//! piece is phonemized on its own; sentences are put back together the way
//! eSpeak would have made them.

use serde::{Deserialize, Serialize};

/// A word and how to say it, as the speech process gets it with a sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pronunciation {
    pub word: String,
    /// IPA as eSpeak NG writes it, accents composed ("ç").
    pub ipa: String,
}

/// A dictionary word found in a text: its byte range and which entry it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    pub start: usize,
    pub end: usize,
    pub entry: usize,
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric()
}

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Where `word` ends if it stands in `chars` at `at` (any case; a space in
/// `word` stands for any run of whitespace).
fn match_at(chars: &[(usize, char)], at: usize, word: &str) -> Option<usize> {
    let mut i = at;
    let mut pattern = word.chars().peekable();
    while let Some(p) = pattern.next() {
        if p.is_whitespace() {
            while pattern.peek().is_some_and(|c| c.is_whitespace()) {
                pattern.next();
            }
            let begin = i;
            while chars.get(i).is_some_and(|(_, c)| c.is_whitespace()) {
                i += 1;
            }
            if i == begin {
                return None;
            }
        } else {
            let (_, c) = chars.get(i)?;
            if !same(p, *c) {
                return None;
            }
            i += 1;
        }
    }
    Some(i)
}

/// The dictionary `words` in `text`: whole words only, in any case, and where
/// several fit at one place the longest ("Willow Ziraptor" before "Willow").
pub fn find<S: AsRef<str>>(text: &str, words: &[S]) -> Vec<Found> {
    let mut order: Vec<usize> = (0..words.len()).filter(|&i| !words[i].as_ref().trim().is_empty()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(words[i].as_ref().trim().chars().count()));
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let byte = |i: usize| chars.get(i).map_or(text.len(), |(b, _)| *b);
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let after_word = i > 0 && word_char(chars[i - 1].1);
        let hit = order.iter().find_map(|&entry| {
            let word = words[entry].as_ref().trim();
            // A word that starts or ends with a letter must not continue one ("Ana" isn't in "Banane").
            if after_word && word.starts_with(word_char) {
                return None;
            }
            let end = match_at(&chars, i, word)?;
            let runs_on = word.ends_with(word_char) && chars.get(end).is_some_and(|(_, c)| word_char(*c));
            (end > i && !runs_on).then_some((entry, end))
        });
        match hit {
            Some((entry, end)) => {
                found.push(Found { start: byte(i), end: byte(end), entry });
                i = end;
            }
            None => i += 1,
        }
    }
    found
}

const SENTENCE_END: &[char] = &['.', '!', '?', '…'];
const CLAUSE_END: &[char] = &[',', ';', ':'];

/// Punctuation that eSpeak doesn't speak, only pauses on (or not even that).
fn is_mark(c: char) -> bool {
    SENTENCE_END.contains(&c) || CLAUSE_END.contains(&c) || matches!(c, '"' | '\'' | '„' | '“' | '”' | '‚' | '‘' | '’' | '«' | '»' | '‹' | '›' | '(' | ')' | '[' | ']' | '-' | '–' | '—' | '/')
}

/// Whether a piece of text ends a sentence ("da." or "„Wirklich?“").
fn ends_sentence(text: &str) -> bool {
    text.trim_end().trim_end_matches(['"', '\'', '“', '”', '’', '»', '›', ')', ']']).ends_with(SENTENCE_END)
}

/// Sentences of phonemes, put together as eSpeak's would be.
#[derive(Default)]
struct Builder {
    out: Vec<String>,
    current: String,
    /// The text had a space here.
    space: bool,
}

impl Builder {
    fn push(&mut self, phonemes: &str) {
        if phonemes.is_empty() {
            return;
        }
        let starts_with_mark = phonemes.starts_with(SENTENCE_END) || phonemes.starts_with(CLAUSE_END);
        if self.space && !self.current.is_empty() && !self.current.ends_with(' ') && !starts_with_mark {
            self.current.push(' ');
        }
        self.space = false;
        self.current.push_str(phonemes);
    }

    fn close(&mut self) {
        let sentence = std::mem::take(&mut self.current);
        if !sentence.trim().is_empty() {
            self.out.push(sentence);
        }
        self.space = false;
    }

    /// A punctuation mark of the text, as eSpeak marks it in the phonemes.
    fn mark(&mut self, c: char) {
        if self.current.trim().is_empty() {
            return;
        }
        self.current.truncate(self.current.trim_end().len());
        if SENTENCE_END.contains(&c) {
            self.current.push(if c == '…' { '.' } else { c });
            self.close();
        } else if CLAUSE_END.contains(&c) {
            self.current.push(c);
            self.current.push(' ');
        }
    }

    /// The last sentence ends as the text does (eSpeak NG adds no full stop either).
    fn finish(mut self) -> Vec<String> {
        self.close();
        self.out
    }
}

/// What eSpeak made of a piece that goes on after it: without a full stop it
/// may have put at the end (the piece ends where the text doesn't).
fn open_end(phonemes: &str) -> String {
    let trimmed = phonemes.trim_end();
    let mut out = trimmed.strip_suffix('.').unwrap_or(trimmed).trim_end().to_string();
    if out.ends_with(CLAUSE_END) {
        out.push(' ');
    }
    out
}

fn add_text(builder: &mut Builder, piece: &str, phonemize: &mut impl FnMut(&str) -> Result<Vec<String>, String>) -> Result<(), String> {
    // Spaces and punctuation right after a word are placed here: alone, eSpeak
    // would make a sentence of its own of a "." and speak a pause.
    let lead = piece.find(|c: char| !(c.is_whitespace() || is_mark(c))).unwrap_or(piece.len());
    for c in piece[..lead].chars() {
        if c.is_whitespace() {
            builder.space = true;
        } else {
            builder.mark(c);
        }
    }
    let rest = &piece[lead..];
    if rest.is_empty() {
        return Ok(());
    }
    let open = !ends_sentence(rest);
    let mut sentences: Vec<String> = phonemize(rest)?.into_iter().filter(|s| !s.trim().is_empty()).collect();
    if open {
        if let Some(last) = sentences.last_mut() {
            *last = open_end(last);
        }
    }
    let count = sentences.len();
    for (index, sentence) in sentences.iter().enumerate() {
        if index > 0 {
            builder.close();
        }
        builder.push(sentence);
    }
    if !open && count > 0 {
        builder.close();
    }
    if rest.ends_with(char::is_whitespace) {
        builder.space = true;
    }
    Ok(())
}

/// The phonemes of each sentence of `text`, as `phonemize` (eSpeak) makes
/// them, with the words of `lexicon` said as stored. Without a dictionary word
/// in the text this is exactly `phonemize(text)`.
pub fn phonemes_with(text: &str, lexicon: &[Pronunciation], mut phonemize: impl FnMut(&str) -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    let usable: Vec<&Pronunciation> = lexicon.iter().filter(|p| !p.ipa.trim().is_empty()).collect();
    let found = find(text, &usable.iter().map(|p| p.word.as_str()).collect::<Vec<_>>());
    if found.is_empty() {
        return phonemize(text);
    }
    let mut builder = Builder::default();
    let mut cursor = 0;
    for hit in found {
        add_text(&mut builder, &text[cursor..hit.start], &mut phonemize)?;
        builder.push(usable[hit.entry].ipa.trim());
        cursor = hit.end;
    }
    add_text(&mut builder, &text[cursor..], &mut phonemize)?;
    Ok(builder.finish())
}

/// Only the entries `text` contains: what goes along with a sentence.
pub fn relevant(text: &str, lexicon: &[Pronunciation]) -> Vec<Pronunciation> {
    let found = find(text, &lexicon.iter().map(|p| p.word.as_str()).collect::<Vec<_>>());
    let mut out: Vec<Pronunciation> = Vec::new();
    for hit in found {
        let entry = &lexicon[hit.entry];
        if !out.contains(entry) {
            out.push(entry.clone());
        }
    }
    out
}

/// `text` with each `(word, replacement)` put in where the word stands, for
/// engines that only take text (piper.exe, online and Windows voices).
pub fn replace_words(text: &str, words: &[(String, String)]) -> String {
    let found = find(text, &words.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>());
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for hit in found {
        out.push_str(&text[cursor..hit.start]);
        out.push_str(&words[hit.entry].1);
        cursor = hit.end;
    }
    out.push_str(&text[cursor..]);
    out
}

/// Accented letters IPA may contain and their parts (Unicode NFD): Piper's
/// phoneme tables want them apart ("c" + "̧"), Kokoro's and the store whole.
const ACCENTED: &[(char, char, char)] = &[
    ('ç', 'c', '\u{327}'),
    ('ã', 'a', '\u{303}'),
    ('ẽ', 'e', '\u{303}'),
    ('ĩ', 'i', '\u{303}'),
    ('õ', 'o', '\u{303}'),
    ('ũ', 'u', '\u{303}'),
    ('ỹ', 'y', '\u{303}'),
    ('ñ', 'n', '\u{303}'),
    ('á', 'a', '\u{301}'),
    ('é', 'e', '\u{301}'),
    ('í', 'i', '\u{301}'),
    ('ó', 'o', '\u{301}'),
    ('ú', 'u', '\u{301}'),
    ('ý', 'y', '\u{301}'),
    ('à', 'a', '\u{300}'),
    ('è', 'e', '\u{300}'),
    ('ì', 'i', '\u{300}'),
    ('ò', 'o', '\u{300}'),
    ('ù', 'u', '\u{300}'),
    ('â', 'a', '\u{302}'),
    ('ê', 'e', '\u{302}'),
    ('î', 'i', '\u{302}'),
    ('ô', 'o', '\u{302}'),
    ('û', 'u', '\u{302}'),
    ('ä', 'a', '\u{308}'),
    ('ë', 'e', '\u{308}'),
    ('ï', 'i', '\u{308}'),
    ('ö', 'o', '\u{308}'),
    ('ü', 'u', '\u{308}'),
    ('ÿ', 'y', '\u{308}'),
    ('ā', 'a', '\u{304}'),
    ('ē', 'e', '\u{304}'),
    ('ī', 'i', '\u{304}'),
    ('ō', 'o', '\u{304}'),
    ('ū', 'u', '\u{304}'),
    ('ǎ', 'a', '\u{30c}'),
    ('ě', 'e', '\u{30c}'),
    ('ǐ', 'i', '\u{30c}'),
    ('ǒ', 'o', '\u{30c}'),
    ('ǔ', 'u', '\u{30c}'),
    ('å', 'a', '\u{30a}'),
];

/// IPA with accented letters taken apart, as Piper's phoneme ids need it.
pub fn decomposed(ipa: &str) -> String {
    let mut out = String::with_capacity(ipa.len() + 4);
    for c in ipa.chars() {
        match ACCENTED.iter().find(|(whole, _, _)| *whole == c) {
            Some((_, base, mark)) => {
                out.push(*base);
                out.push(*mark);
            }
            None => out.push(c),
        }
    }
    out
}

/// IPA with accented letters whole, as eSpeak writes it without decomposing.
pub fn composed(ipa: &str) -> String {
    let mut out = String::with_capacity(ipa.len());
    let mut chars = ipa.chars().peekable();
    while let Some(c) = chars.next() {
        let whole = chars.peek().and_then(|next| ACCENTED.iter().find(|(_, base, mark)| *base == c && mark == next).map(|(whole, _, _)| *whole));
        match whole {
            Some(whole) => {
                out.push(whole);
                chars.next();
            }
            None => out.push(c),
        }
    }
    out
}

/// IPA as it is stored: composed, without the sentence marks eSpeak adds or
/// the slashes and brackets people write around IPA, on one line.
pub fn clean_ipa(raw: &str) -> String {
    let kept: String = composed(raw).chars().map(|c| if c.is_control() || (is_mark(c) && c != '\'') { ' ' } else { c }).collect();
    // eSpeak writes the main stress as "ˈ"; people type an apostrophe.
    kept.replace('\'', "ˈ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The symbols of `ipa` a voice has no sound for (it leaves them out), each once.
pub fn unknown(ipa: &str, known: impl Fn(char) -> bool) -> Vec<char> {
    let mut out = Vec::new();
    for c in ipa.chars().filter(|c| !c.is_whitespace() && !known(*c)) {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(found: &[Found], text: &str) -> Vec<String> {
        found.iter().map(|f| text[f.start..f.end].to_string()).collect()
    }

    #[test]
    fn finds_whole_words_in_any_case() {
        let text = "willow kam. WILLOW ZIRAPTOR auch, Willowbaum nicht und Ziraptor-Fan doch.";
        let found = find(text, &["Willow", "Willow Ziraptor", "Ziraptor"]);
        assert_eq!(words(&found, text), vec!["willow", "WILLOW ZIRAPTOR", "Ziraptor"]);
        assert_eq!(found[1].entry, 1, "the longer entry wins where both fit");
        assert!(find("Banane", &["Ana"]).is_empty(), "never inside a word");
        assert!(find("Ana", &["  "]).is_empty(), "empty entries match nothing");
    }

    #[test]
    fn spaces_in_an_entry_match_any_whitespace() {
        let text = "Hallo Willow  \nZiraptor!";
        assert_eq!(words(&find(text, &["Willow Ziraptor"]), text), vec!["Willow  \nZiraptor"]);
        assert!(find("WillowZiraptor", &["Willow Ziraptor"]).is_empty());
    }

    #[test]
    fn umlauts_count_as_letters() {
        let text = "Grüße an Jürgen und Jürgens Bruder, ÖZIL spielt.";
        assert_eq!(words(&find(text, &["Jürgen", "Özil"]), text), vec!["Jürgen", "ÖZIL"]);
        // "ä" is a letter: "Bär" isn't found in "Bären".
        assert!(find("Bären", &["Bär"]).is_empty());
        assert_eq!(find("Straße", &["STRASSE"]), Vec::new(), "no ß folding, by design");
    }

    #[test]
    fn entries_that_end_in_a_sign_still_match() {
        let text = "Ich mag C# und C++.";
        assert_eq!(words(&find(text, &["C#", "C++"]), text), vec!["C#", "C++"]);
    }

    /// A stand-in for eSpeak: each word in brackets, sentences split at . ! ?,
    /// and like eSpeak NG nothing added at the end of a text without punctuation.
    fn fake(text: &str) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        let mut current = String::new();
        for token in text.split_whitespace() {
            let word = token.trim_end_matches(['.', '!', '?', ',']);
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(&format!("[{}]", word.to_lowercase()));
            let end = &token[word.len()..];
            if end.starts_with(',') {
                current.push(',');
            } else if let Some(c) = end.chars().next() {
                current.push(c);
                out.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            out.push(current);
        }
        Ok(out)
    }

    fn lexicon() -> Vec<Pronunciation> {
        vec![
            Pronunciation { word: "Willow Ziraptor".into(), ipa: "vˈɪloː tsiːʁˈaptoːɐ".into() },
            Pronunciation { word: "Willow".into(), ipa: "wˈɪloʊ".into() },
        ]
    }

    #[test]
    fn without_a_dictionary_word_it_is_the_old_path() {
        let mut calls = Vec::new();
        let sentences = phonemes_with("Hallo du. Wie geht's?", &lexicon(), |piece| {
            calls.push(piece.to_string());
            fake(piece)
        })
        .unwrap();
        assert_eq!(calls, vec!["Hallo du. Wie geht's?"], "one call with the whole text");
        assert_eq!(sentences, fake("Hallo du. Wie geht's?").unwrap());
        assert_eq!(phonemes_with("Hallo", &[], fake).unwrap(), vec!["[hallo]"]);
    }

    #[test]
    fn splices_the_stored_ipa_in_at_the_word() {
        let sentences = phonemes_with("Ich heiße Willow Ziraptor, und du?", &lexicon(), fake).unwrap();
        assert_eq!(sentences, vec!["[ich] [heiße] vˈɪloː tsiːʁˈaptoːɐ, [und] [du]?"]);
        let sentences = phonemes_with("Das ist Willow.", &lexicon(), fake).unwrap();
        assert_eq!(sentences, vec!["[das] [ist] wˈɪloʊ."]);
    }

    #[test]
    fn keeps_sentences_where_the_text_has_them() {
        let text = "Gut. Willow Ziraptor kommt gleich! Dann spielen wir mit willow";
        let sentences = phonemes_with(text, &lexicon(), fake).unwrap();
        assert_eq!(sentences, vec!["[gut].", "vˈɪloː tsiːʁˈaptoːɐ [kommt] [gleich]!", "[dann] [spielen] [wir] [mit] wˈɪloʊ"]);
    }

    #[test]
    fn a_word_alone_and_words_side_by_side() {
        assert_eq!(phonemes_with("Willow", &lexicon(), fake).unwrap(), vec!["wˈɪloʊ"]);
        assert_eq!(phonemes_with("„Willow“?", &lexicon(), fake).unwrap(), vec!["wˈɪloʊ?"]);
        assert_eq!(phonemes_with("Willow, Willow.", &lexicon(), fake).unwrap(), vec!["wˈɪloʊ, wˈɪloʊ."]);
        // No space in the text, none in the phonemes: "Willow-Fan" is one word.
        assert_eq!(phonemes_with("Willow-Fan", &lexicon(), fake).unwrap(), vec!["wˈɪloʊ[fan]"]);
    }

    #[test]
    fn entries_without_ipa_are_left_to_espeak() {
        let lexicon = vec![Pronunciation { word: "Willow".into(), ipa: " ".into() }];
        let mut calls = 0;
        phonemes_with("Willow kommt", &lexicon, |piece| {
            calls += 1;
            fake(piece)
        })
        .unwrap();
        assert_eq!(calls, 1);
    }

    #[test]
    fn phonemizer_failures_are_passed_on() {
        assert!(phonemes_with("Hallo Willow", &lexicon(), |_| Err("nova-phonemize didn't answer".to_string())).is_err());
    }

    #[test]
    fn only_entries_in_the_text_go_along() {
        let relevant = relevant("Hi Willow!", &lexicon());
        assert_eq!(relevant, vec![lexicon()[1].clone()]);
        assert!(super::relevant("Hallo", &lexicon()).is_empty());
    }

    #[test]
    fn replaces_words_for_text_only_engines() {
        let words = vec![("Willow Ziraptor".to_string(), "Willo Zieraptor".to_string()), ("NOVA".to_string(), "Nowa".to_string())];
        assert_eq!(replace_words("Hallo willow ziraptor, ich bin NOVA. NOVAS nicht.", &words), "Hallo Willo Zieraptor, ich bin Nowa. NOVAS nicht.");
        assert_eq!(replace_words("nichts", &words), "nichts");
    }

    #[test]
    fn accents_come_apart_for_piper_and_back_together() {
        assert_eq!(decomposed("ɪç"), "ɪc\u{327}");
        assert_eq!(composed("ɪc\u{327}"), "ɪç");
        assert_eq!(composed(&decomposed("ʃãtˈe ç")), "ʃãtˈe ç");
        assert_eq!(decomposed("vˈɪloː"), "vˈɪloː", "plain IPA stays as it is");
    }

    #[test]
    fn names_the_symbols_a_voice_lacks() {
        let known = |c: char| "vˈɪloː".contains(c);
        assert_eq!(unknown("vˈɪloː ʁʁ x", known), vec!['ʁ', 'x']);
        assert!(unknown("vˈɪloː", known).is_empty());
    }

    #[test]
    fn stored_ipa_is_clean() {
        assert_eq!(clean_ipa("/vˈɪloː  tsiːʁˈaptoːɐ./"), "vˈɪloː tsiːʁˈaptoːɐ");
        assert_eq!(clean_ipa("[ɪc\u{327}]"), "ɪç");
        assert_eq!(clean_ipa("'vɪlo"), "ˈvɪlo");
        assert_eq!(clean_ipa("a,b;c?\n"), "a b c");
    }
}
