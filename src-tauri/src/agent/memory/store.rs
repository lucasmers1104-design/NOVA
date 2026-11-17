//! The `memories` table (migration 7): adding with duplicate and contradiction checks,
//! changing, forgetting, and recall. Plain SQL on a connection, so tests need no app.

use std::collections::{BTreeSet, HashMap};

use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde::Serialize;

use super::text::{self, Closeness};
use crate::storage::{new_id, StorageError};

/// More would make recall slow to rank and the list hard to keep tidy.
pub const MOST: usize = 2000;
pub const LONGEST: usize = 600;
pub const KINDS: &[&str] = &["preference", "idea", "decision", "feature", "task", "project", "fact"];
/// What goes into every system prompt at most (pinned ones and preferences).
pub const IN_PROMPT: usize = 25;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub id: String,
    pub text: String,
    pub kind: String,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub pinned: bool,
    pub source: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub used_at: Option<i64>,
    pub uses: i64,
}

/// Something new to remember.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Draft {
    pub text: String,
    pub kind: String,
    pub project_id: Option<String>,
    /// A project to create first (the model asked for it, the user confirmed).
    pub new_project: Option<String>,
    pub pinned: bool,
    /// The user typed it on the page: then something similar is no reason to hold back.
    pub manual: bool,
    /// The model saw the similar memories and wants a separate one anyway.
    pub force_new: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Added {
    New(Memory),
    /// Said before in other words; nothing new was added.
    Known(Memory),
    /// The same topic with something else said about it: maybe outdated, maybe a
    /// contradiction. Nothing was added or overwritten; the model decides with the user.
    Similar(Vec<Memory>),
}

/// What to change about a memory; `None` keeps it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Change {
    pub id: String,
    pub text: Option<String>,
    pub kind: Option<String>,
    /// `Some(None)` takes it out of its project.
    pub project_id: Option<Option<String>>,
    pub pinned: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Filter {
    pub query: String,
    pub project_id: Option<String>,
    pub kind: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub memory: Memory,
    /// How well it fits the words asked for: matching terms, plus one for a project named
    /// in the question and a half for a kind named in it ("Ideen", "einbauen").
    pub relevance: f64,
    /// Relevance plus small boosts for pinned, recent and often used memories.
    pub score: f64,
}

const SELECT: &str = "SELECT m.id, m.text, m.kind, m.project_id, p.name, m.pinned, m.source, m.created_at, m.updated_at, m.used_at, m.uses
     FROM memories m LEFT JOIN projects p ON p.id = m.project_id";

fn from_row(r: &Row<'_>) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: r.get(0)?,
        text: r.get(1)?,
        kind: r.get(2)?,
        project_id: r.get(3)?,
        project_name: r.get(4)?,
        pinned: r.get::<_, i64>(5)? != 0,
        source: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
        used_at: r.get(9)?,
        uses: r.get(10)?,
    })
}

fn invalid<T>(message: impl Into<String>) -> Result<T, StorageError> {
    Err(StorageError::Invalid(message.into()))
}

/// The text as it is stored, or why it can't be.
pub fn checked_text(raw: &str) -> Result<String, StorageError> {
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return invalid("Sag, was NOVA sich merken soll.");
    }
    if text.chars().count() > LONGEST {
        return invalid(format!("Eine Erinnerung hat höchstens {LONGEST} Zeichen. Teil sie auf oder fass sie kürzer."));
    }
    if let Some(why) = text::sensitive(&text) {
        return invalid(why);
    }
    Ok(text)
}

pub fn checked_kind(raw: &str) -> Result<String, StorageError> {
    let kind = raw.trim().to_lowercase();
    if kind.is_empty() {
        return Ok("fact".into());
    }
    if KINDS.contains(&kind.as_str()) {
        Ok(kind)
    } else {
        invalid(format!("Unbekannte Art „{raw}“. Möglich: {}.", KINDS.join(", ")))
    }
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<Memory>, StorageError> {
    Ok(conn.query_row(&format!("{SELECT} WHERE m.id = ?1"), [id], from_row).optional()?)
}

pub fn count(conn: &Connection) -> Result<usize, StorageError> {
    Ok(conn.query_row("SELECT count(*) FROM memories", [], |r| r.get::<_, i64>(0))? as usize)
}

/// Everything, or one project's or kind's: pinned first, then the newest.
pub fn list(conn: &Connection, project_id: Option<&str>, kind: Option<&str>) -> Result<Vec<Memory>, StorageError> {
    let sql = format!("{SELECT} WHERE (?1 IS NULL OR m.project_id = ?1) AND (?2 IS NULL OR m.kind = ?2) ORDER BY m.pinned DESC, m.updated_at DESC");
    let rows = conn.prepare(&sql)?.query_map(params![project_id, kind], from_row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Project ids and names (archived ones too: their memories still belong to them).
pub fn projects(conn: &Connection) -> Result<Vec<(String, String, bool)>, StorageError> {
    let rows = conn.prepare("SELECT id, name, archived FROM projects ORDER BY created_at")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// A project by id or by name. Unknown names are an error that lists the projects, so the
/// model can pick one or ask whether to create it: memories of different projects stay apart.
pub fn find_project(conn: &Connection, wanted: &str) -> Result<Option<(String, String)>, StorageError> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return Ok(None);
    }
    let all = projects(conn)?;
    let folded = text::fold(wanted);
    if let Some((id, name, _)) = all.iter().find(|(id, name, _)| id == wanted || text::fold(name) == folded) {
        return Ok(Some((id.clone(), name.clone())));
    }
    let known = all.iter().filter(|(_, _, archived)| !archived).map(|(_, name, _)| name.as_str()).collect::<Vec<_>>().join(", ");
    invalid(format!(
        "Es gibt kein Projekt „{wanted}“. Projekte: {}. Nimm eines davon, lass project weg, oder frag den Nutzer, ob NOVA es anlegen soll (dann create_project: true).",
        if known.is_empty() { "noch keine" } else { &known }
    ))
}

fn create_project(conn: &mut Connection, name: &str) -> Result<String, StorageError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return invalid("Ein Projektname hat 1 bis 60 Zeichen.");
    }
    if let Some((id, _, _)) = projects(conn)?.into_iter().find(|(_, existing, _)| text::fold(existing) == text::fold(name)) {
        return Ok(id);
    }
    let project = crate::storage::productivity::Project { id: new_id("project"), name: name.to_string(), color: "#22d3ee".into(), archived: false, created_at: 0, updated_at: 0 };
    Ok(crate::storage::productivity::save_project(conn, &project)?.id)
}

/// `"term"*` per term, ORed; quotes doubled as FTS5 wants. The index keeps "ß", the terms
/// spell it "ss", so both go in.
fn fts_query(terms: &BTreeSet<String>) -> String {
    let mut parts = Vec::new();
    for term in terms {
        parts.push(format!("\"{}\"*", term.replace('"', "\"\"")));
        if term.contains("ss") {
            parts.push(format!("\"{}\"*", term.replace("ss", "ß").replace('"', "\"\"")));
        }
    }
    parts.join(" OR ")
}

/// Ids the full-text index finds for any of the terms, best (BM25) first.
fn fts_ids(conn: &Connection, terms: &BTreeSet<String>, limit: usize) -> Result<Vec<String>, StorageError> {
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let ids = conn
        .prepare("SELECT id FROM memories_fts WHERE memories_fts MATCH ?1 ORDER BY bm25(memories_fts) LIMIT ?2")?
        .query_map(params![fts_query(terms), limit as i64], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

fn by_ids(conn: &Connection, ids: &[String]) -> Result<Vec<Memory>, StorageError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let marks = vec!["?"; ids.len()].join(", ");
    let rows = conn.prepare(&format!("{SELECT} WHERE m.id IN ({marks})"))?.query_map(params_from_iter(ids), from_row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

fn terms_of(memory: &Memory) -> BTreeSet<String> {
    let mut terms = text::terms(&memory.text);
    if let Some(name) = &memory.project_name {
        terms.extend(text::terms(name));
    }
    terms
}

pub fn add(conn: &mut Connection, draft: &Draft, now: i64) -> Result<Added, StorageError> {
    let text = checked_text(&draft.text)?;
    let kind = checked_kind(&draft.kind)?;
    let project_id = match &draft.project_id {
        Some(wanted) => find_project(conn, wanted)?.map(|(id, _)| id),
        None => None,
    };

    let wanted = text::terms(&text);
    let candidates = by_ids(conn, &fts_ids(conn, &wanted, 50)?)?;
    let mut similar = Vec::new();
    for known in candidates {
        match text::closeness(&wanted, &text::terms(&known.text)) {
            Closeness::Same => {
                conn.execute("UPDATE memories SET updated_at = ?2, pinned = max(pinned, ?3) WHERE id = ?1", params![known.id, now, draft.pinned as i64])?;
                let known = get(conn, &known.id)?.unwrap_or(known);
                return Ok(Added::Known(known));
            }
            // Other projects' memories are about something else.
            Closeness::Related if known.project_id.is_none() || project_id.is_none() || known.project_id == project_id => similar.push(known),
            _ => {}
        }
    }
    if !similar.is_empty() && !draft.force_new && !draft.manual {
        similar.truncate(5);
        return Ok(Added::Similar(similar));
    }
    if count(conn)? >= MOST {
        return invalid(format!("NOVA merkt sich höchstens {MOST} Dinge. Lösch zuerst alte Erinnerungen (Einstellungen → Gedächtnis)."));
    }

    let project_id = match &draft.new_project {
        Some(name) if project_id.is_none() => Some(create_project(conn, name)?),
        _ => project_id,
    };
    let id = new_id("mem");
    conn.execute(
        "INSERT INTO memories (id, text, kind, project_id, pinned, source, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![id, text, kind, project_id, draft.pinned as i64, if draft.manual { "manual" } else { "chat" }, now],
    )?;
    Ok(Added::New(get(conn, &id)?.ok_or_else(|| StorageError::Invalid("Die Erinnerung ging verloren.".into()))?))
}

/// Returns the memory before and after, so the change can be shown as old → new.
pub fn update(conn: &mut Connection, change: &Change, now: i64) -> Result<(Memory, Memory), StorageError> {
    let Some(before) = get(conn, &change.id)? else {
        return invalid(format!("Keine Erinnerung mit der Id „{}“.", change.id));
    };
    let text = match &change.text {
        Some(text) => checked_text(text)?,
        None => before.text.clone(),
    };
    let kind = match &change.kind {
        Some(kind) => checked_kind(kind)?,
        None => before.kind.clone(),
    };
    let project_id = match &change.project_id {
        Some(Some(wanted)) => find_project(conn, wanted)?.map(|(id, _)| id),
        Some(None) => None,
        None => before.project_id.clone(),
    };
    let pinned = change.pinned.unwrap_or(before.pinned);
    conn.execute(
        "UPDATE memories SET text = ?2, kind = ?3, project_id = ?4, pinned = ?5, updated_at = ?6 WHERE id = ?1",
        params![before.id, text, kind, project_id, pinned as i64, now],
    )?;
    let after = get(conn, &before.id)?.unwrap_or_else(|| before.clone());
    Ok((before, after))
}

pub fn delete(conn: &Connection, ids: &[String]) -> Result<usize, StorageError> {
    let mut gone = 0;
    for id in ids {
        gone += conn.execute("DELETE FROM memories WHERE id = ?1", [id])?;
    }
    Ok(gone)
}

/// Memories whose id is `wanted`, or whose text contains it.
pub fn matching(conn: &Connection, wanted: &str) -> Result<Vec<Memory>, StorageError> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(memory) = get(conn, wanted)? {
        return Ok(vec![memory]);
    }
    let folded = text::fold(wanted);
    Ok(list(conn, None, None)?.into_iter().filter(|m| text::fold(&m.text).contains(&folded)).collect())
}

/// Words that point at a kind ("Welche Ideen hatte ich?", "was wollte ich einbauen").
const KIND_WORDS: &[(&str, &[&str])] = &[
    ("preference", &["vorlieb", "lieblings", "bevorzug", "favorit", "prefer", "gern", "geschmack"]),
    ("idea", &["idee", "idea", "einfall", "gedank"]),
    ("decision", &["entscheid", "beschloss", "beschluss", "decision", "festgeleg", "vereinbart", "abgemacht"]),
    ("feature", &["feature", "funktion", "einbau", "eingebaut", "geplant", "plan", "wunsch", "umsetz"]),
    ("task", &["aufgab", "todo", "erledig", "task", "offen"]),
    ("project", &["projekt", "project"]),
];

fn kinds_named(terms: &BTreeSet<String>) -> BTreeSet<&'static str> {
    KIND_WORDS.iter().filter(|(_, words)| words.iter().any(|w| terms.iter().any(|t| text::term_matches(t, w)))).map(|(kind, _)| *kind).collect()
}

/// Finds memories that fit a question, without embeddings: the model passes the question
/// with synonyms and related words in both languages, this side matches word stems with
/// prefixes (the full-text index finds candidates), also takes in every memory of a
/// project or kind the question names, and ranks by how many terms fit plus small boosts.
pub fn recall(conn: &Connection, filter: &Filter, now: i64) -> Result<Vec<Hit>, StorageError> {
    let limit = filter.limit.clamp(1, 50);
    let terms = text::terms(&filter.query);
    let projects = projects(conn)?;
    let named_projects: BTreeSet<String> = projects
        .iter()
        .filter(|(_, name, _)| {
            let name_terms = text::terms(name);
            !name_terms.is_empty() && text::matched(&name_terms, &terms) == name_terms.len()
        })
        .map(|(id, _, _)| id.clone())
        .collect();
    let named_kinds = kinds_named(&terms);

    let scoped = filter.project_id.is_some() || filter.kind.is_some();
    let found = if scoped { Vec::new() } else { fts_ids(conn, &terms, 300)? };
    let mut candidates: Vec<Memory> = if scoped || terms.is_empty() {
        list(conn, filter.project_id.as_deref(), filter.kind.as_deref())?
    } else {
        let mut rows = by_ids(conn, &found)?;
        let seen: BTreeSet<String> = rows.iter().map(|m| m.id.clone()).collect();
        rows.extend(list(conn, None, None)?.into_iter().filter(|m| !seen.contains(&m.id) && (m.project_id.as_ref().is_some_and(|p| named_projects.contains(p)) || named_kinds.contains(m.kind.as_str()))));
        rows
    };
    let fts_rank: HashMap<&str, usize> = found.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();

    let mut hits: Vec<Hit> = candidates
        .drain(..)
        .map(|memory| {
            let mut relevance = text::matched(&terms, &terms_of(&memory)) as f64;
            if memory.project_id.as_ref().is_some_and(|p| named_projects.contains(p)) {
                relevance += 1.0;
            }
            if named_kinds.contains(memory.kind.as_str()) {
                relevance += 0.5;
            }
            let mut score = relevance;
            // BM25 only breaks ties: with a few hundred short notes its numbers say little.
            if let Some(rank) = fts_rank.get(memory.id.as_str()) {
                score += 0.25 * (1.0 - *rank as f64 / found.len().max(1) as f64);
            }
            let age_days = (now - memory.updated_at.max(memory.used_at.unwrap_or(0))).max(0) as f64 / 86_400_000.0;
            score += 0.3 * 0.5f64.powf(age_days / 60.0);
            score += 0.05 * memory.uses.min(6) as f64;
            if memory.pinned {
                score += 0.2;
            }
            Hit { memory, relevance, score }
        })
        .filter(|hit| scoped || terms.is_empty() || hit.relevance > 0.0 || fts_rank.contains_key(hit.memory.id.as_str()))
        .collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits.truncate(limit);
    Ok(hits)
}

/// Notes that these memories were brought up now.
pub fn mark_used(conn: &Connection, ids: &[String], now: i64) -> Result<(), StorageError> {
    for id in ids {
        conn.execute("UPDATE memories SET used_at = ?2, uses = uses + 1 WHERE id = ?1", params![id, now])?;
    }
    Ok(())
}

/// For a user's message as it is, without the model's help: only clear fits, few of them,
/// and nothing for short or command-like messages ("lauter", "spiel Musik").
pub fn for_message(conn: &Connection, message: &str, skip: &BTreeSet<String>, now: i64) -> Result<Vec<Memory>, StorageError> {
    let terms = text::terms(message);
    if message.trim().chars().count() < 12 || terms.len() < 2 {
        return Ok(Vec::new());
    }
    let hits = recall(conn, &Filter { query: message.to_string(), limit: 20, ..Filter::default() }, now)?;
    Ok(hits
        .into_iter()
        .filter(|hit| hit.relevance >= 2.0 || (hit.relevance >= 1.0 && hit.relevance / terms.len() as f64 >= 0.5))
        .map(|hit| hit.memory)
        .filter(|m| !skip.contains(&m.id) && !in_prompt(m))
        .take(6)
        .collect())
}

/// What the system prompt carries anyway.
pub fn in_prompt(memory: &Memory) -> bool {
    memory.pinned || memory.kind == "preference"
}

/// Pinned ones and preferences for the system prompt, and how many there are in all.
pub fn for_prompt(conn: &Connection) -> Result<(Vec<Memory>, usize), StorageError> {
    let chosen = list(conn, None, None)?.into_iter().filter(in_prompt).take(IN_PROMPT).collect();
    Ok((chosen, count(conn)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::test_connection;

    const NOW: i64 = 1_800_000_000_000;
    const DAY: i64 = 86_400_000;

    fn project(conn: &mut Connection, name: &str) -> String {
        create_project(conn, name).unwrap()
    }

    fn remember(conn: &mut Connection, text: &str, kind: &str, project: Option<&str>) -> Memory {
        match add(conn, &Draft { text: text.into(), kind: kind.into(), project_id: project.map(str::to_string), force_new: true, ..Draft::default() }, NOW - 10 * DAY).unwrap() {
            Added::New(memory) => memory,
            other => panic!("not added: {other:?}"),
        }
    }

    #[test]
    fn adds_with_kind_and_project() {
        let mut conn = test_connection();
        project(&mut conn, "NOVA");
        let memory = remember(&mut conn, "  Nova soll   Minecraft steuern können ", "feature", Some("nova"));
        assert_eq!(memory.text, "Nova soll Minecraft steuern können");
        assert_eq!(memory.kind, "feature");
        assert_eq!(memory.project_name.as_deref(), Some("NOVA"));
        assert_eq!(memory.source, "chat");
        assert_eq!(count(&conn).unwrap(), 1);
    }

    #[test]
    fn unknown_projects_and_kinds_are_refused() {
        let mut conn = test_connection();
        project(&mut conn, "NOVA");
        let err = add(&mut conn, &Draft { text: "Burg bauen".into(), project_id: Some("Minecraft".into()), ..Draft::default() }, NOW).unwrap_err().to_string();
        assert!(err.contains("kein Projekt „Minecraft“") && err.contains("NOVA") && err.contains("create_project"), "{err}");
        assert!(add(&mut conn, &Draft { text: "Burg bauen".into(), kind: "gossip".into(), ..Draft::default() }, NOW).is_err());
        // With the user's OK the project is created on the way.
        let Added::New(memory) = add(&mut conn, &Draft { text: "Burg bauen".into(), new_project: Some("Minecraft".into()), ..Draft::default() }, NOW).unwrap() else { panic!() };
        assert_eq!(memory.project_name.as_deref(), Some("Minecraft"));
    }

    #[test]
    fn the_same_again_is_known_not_doubled() {
        let mut conn = test_connection();
        let first = remember(&mut conn, "Am liebsten spiele ich Fortnite", "preference", None);
        let again = add(&mut conn, &Draft { text: "Ich spiele am liebsten Fortnite.".into(), ..Draft::default() }, NOW).unwrap();
        let Added::Known(known) = again else { panic!("{again:?}") };
        assert_eq!(known.id, first.id);
        assert_eq!(known.updated_at, NOW, "counts as said again");
        assert_eq!(count(&conn).unwrap(), 1);
    }

    #[test]
    fn a_contradiction_is_never_added_or_overwritten_silently() {
        let mut conn = test_connection();
        let old = remember(&mut conn, "Mein Hauptspiel ist Fortnite", "preference", None);
        let draft = Draft { text: "Mein Hauptspiel ist jetzt Valorant".into(), kind: "preference".into(), ..Draft::default() };
        let Added::Similar(similar) = add(&mut conn, &draft, NOW).unwrap() else { panic!() };
        assert_eq!(similar.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![old.id.as_str()]);
        assert_eq!(get(&conn, &old.id).unwrap().unwrap().text, "Mein Hauptspiel ist Fortnite");
        assert_eq!(count(&conn).unwrap(), 1);
        // The model may still keep both, on purpose.
        assert!(matches!(add(&mut conn, &Draft { force_new: true, ..draft.clone() }, NOW).unwrap(), Added::New(_)));
        // And what the user types on the page is added as it is.
        assert!(matches!(add(&mut conn, &Draft { text: "Mein Hauptspiel ist jetzt Apex".into(), manual: true, ..Draft::default() }, NOW).unwrap(), Added::New(_)));
    }

    #[test]
    fn other_projects_dont_count_as_similar() {
        let mut conn = test_connection();
        let nova = project(&mut conn, "NOVA");
        project(&mut conn, "Minecraft");
        remember(&mut conn, "Das Ziel ist eine Version für Mac", "decision", Some(&nova));
        let added = add(&mut conn, &Draft { text: "Das Ziel ist eine Version für Konsole".into(), kind: "decision".into(), project_id: Some("Minecraft".into()), ..Draft::default() }, NOW).unwrap();
        assert!(matches!(added, Added::New(_)), "{added:?}");
    }

    #[test]
    fn secrets_never_go_in() {
        let mut conn = test_connection();
        for secret in ["Mein Passwort ist Sonne123", "IBAN DE89 3704 0044 0532 0130 00", "ghp_16C7e42F292c6912E7710c838347Ae178B4a"] {
            assert!(add(&mut conn, &Draft { text: secret.into(), manual: true, ..Draft::default() }, NOW).is_err(), "{secret}");
        }
        let memory = remember(&mut conn, "Mag Fortnite", "preference", None);
        assert!(update(&mut conn, &Change { id: memory.id, text: Some("PIN: 1234".into()), ..Change::default() }, NOW).is_err());
        assert_eq!(count(&conn).unwrap(), 1);
    }

    #[test]
    fn updates_keep_what_was_there_before() {
        let mut conn = test_connection();
        let nova = project(&mut conn, "NOVA");
        let memory = remember(&mut conn, "Mein Hauptspiel ist Fortnite", "preference", None);
        let (before, after) = update(&mut conn, &Change { id: memory.id.clone(), text: Some("Mein Hauptspiel ist Valorant".into()), pinned: Some(true), project_id: Some(Some(nova.clone())), ..Change::default() }, NOW).unwrap();
        assert_eq!(before.text, "Mein Hauptspiel ist Fortnite");
        assert_eq!((after.text.as_str(), after.pinned, after.project_name.as_deref(), after.kind.as_str()), ("Mein Hauptspiel ist Valorant", true, Some("NOVA"), "preference"));
        // The index follows: the old word is gone, the new one found.
        assert!(fts_ids(&conn, &text::terms("Fortnite"), 5).unwrap().is_empty());
        assert_eq!(fts_ids(&conn, &text::terms("Valorant"), 5).unwrap(), vec![memory.id.clone()]);
        let (_, out) = update(&mut conn, &Change { id: memory.id.clone(), project_id: Some(None), ..Change::default() }, NOW).unwrap();
        assert_eq!(out.project_id, None);
        assert!(update(&mut conn, &Change { id: "mem-missing".into(), ..Change::default() }, NOW).is_err());
    }

    #[test]
    fn forgetting_finds_by_id_or_words_and_cleans_the_index() {
        let mut conn = test_connection();
        let a = remember(&mut conn, "Mag Fortnite", "preference", None);
        remember(&mut conn, "Schwester heißt Lena", "fact", None);
        assert_eq!(matching(&conn, &a.id).unwrap().len(), 1);
        let found = matching(&conn, "fortnite").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(delete(&conn, &[a.id.clone()]).unwrap(), 1);
        assert!(fts_ids(&conn, &text::terms("Fortnite"), 5).unwrap().is_empty());
        assert_eq!(count(&conn).unwrap(), 1);
    }

    #[test]
    fn deleting_a_project_keeps_its_memories() {
        let mut conn = test_connection();
        let id = project(&mut conn, "Minecraft");
        let memory = remember(&mut conn, "Wir bauen eine Burg", "project", Some(&id));
        crate::storage::productivity::delete(&mut conn, crate::storage::productivity::Entity::Project, &id).unwrap();
        let kept = get(&conn, &memory.id).unwrap().unwrap();
        assert_eq!((kept.project_id, kept.project_name), (None, None));
    }

    /// The scenario from the spec: different words, one meaning, with the terms the model adds.
    #[test]
    fn recall_finds_a_feature_said_in_other_words() {
        let mut conn = test_connection();
        let nova = project(&mut conn, "NOVA");
        let minecraft = project(&mut conn, "Minecraft");
        let wanted = remember(&mut conn, "Nova soll Minecraft steuern können", "feature", Some(&nova));
        let dark = remember(&mut conn, "Eine dunklere Glas-Optik für das Panel", "idea", Some(&nova));
        remember(&mut conn, "Mein Lieblingsspiel ist Fortnite", "preference", None);
        let castle = remember(&mut conn, "Im Minecraft-Projekt bauen wir eine Burg am Meer", "project", Some(&minecraft));
        remember(&mut conn, "Schwester heißt Lena", "fact", None);

        // "Was wollte ich noch alles in Nova einbauen?", widened by the model.
        let hits = recall(&conn, &Filter { query: "Was wollte ich noch alles in Nova einbauen? Funktion Feature Idee Wunsch geplant".into(), limit: 15, ..Filter::default() }, NOW).unwrap();
        let ids: Vec<&str> = hits.iter().map(|h| h.memory.id.as_str()).collect();
        assert_eq!(ids.first(), Some(&wanted.id.as_str()), "{hits:#?}");
        assert!(ids.contains(&dark.id.as_str()), "the idea for NOVA belongs to it too");
        assert!(!ids.contains(&castle.id.as_str()) || ids.iter().position(|id| *id == castle.id) > ids.iter().position(|id| *id == dark.id));
        assert!(hits.iter().all(|h| h.memory.text != "Schwester heißt Lena"));

        // "Was hatte ich dir letztes Mal über unser Minecraft-Projekt erzählt?" with the project passed.
        let hits = recall(&conn, &Filter { query: "Minecraft Projekt erzählt".into(), project_id: Some(minecraft.clone()), limit: 15, ..Filter::default() }, NOW).unwrap();
        assert_eq!(hits.iter().map(|h| h.memory.id.as_str()).collect::<Vec<_>>(), vec![castle.id.as_str()], "projects stay apart");

        // Even without it, the project's name in the question brings its memories up first.
        let hits = recall(&conn, &Filter { query: "Was hatte ich dir letztes Mal über unser Minecraft-Projekt erzählt?".into(), limit: 15, ..Filter::default() }, NOW).unwrap();
        assert_eq!(hits.first().map(|h| h.memory.id.as_str()), Some(castle.id.as_str()), "{hits:#?}");
    }

    #[test]
    fn recall_prefers_fresh_pinned_and_used_memories_on_a_tie() {
        let mut conn = test_connection();
        let old = remember(&mut conn, "Der Server läuft auf Port 25565", "fact", None);
        let new = remember(&mut conn, "Der Server läuft auf einem Raspberry Pi", "fact", None);
        conn.execute("UPDATE memories SET updated_at = ?2 WHERE id = ?1", params![old.id, NOW - 400 * DAY]).unwrap();
        let hits = recall(&conn, &Filter { query: "Server".into(), limit: 5, ..Filter::default() }, NOW).unwrap();
        assert_eq!(hits.iter().map(|h| h.memory.id.clone()).collect::<Vec<_>>(), vec![new.id.clone(), old.id.clone()]);
        update(&mut conn, &Change { id: old.id.clone(), pinned: Some(true), ..Change::default() }, NOW - 400 * DAY).unwrap();
        mark_used(&conn, &vec![old.id.clone(); 6], NOW - 400 * DAY).unwrap();
        let hits = recall(&conn, &Filter { query: "Server".into(), limit: 5, ..Filter::default() }, NOW).unwrap();
        assert_eq!(hits[0].memory.id, old.id);
        assert_eq!(hits[0].memory.uses, 6);
    }

    #[test]
    fn each_message_brings_up_only_clear_fits() {
        let mut conn = test_connection();
        let minecraft = project(&mut conn, "Minecraft");
        let castle = remember(&mut conn, "Im Minecraft-Projekt bauen wir eine Burg am Meer", "project", Some(&minecraft));
        let lena = remember(&mut conn, "Lena mag keine Pilze", "fact", None);
        remember(&mut conn, "Mein Lieblingsspiel ist Fortnite", "preference", None);
        remember(&mut conn, "Ich höre beim Arbeiten Lo-Fi auf Spotify", "fact", None);

        let none = BTreeSet::new();
        let ids = |found: Vec<Memory>| found.into_iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(for_message(&conn, "Wie weit sind wir mit dem Minecraft-Projekt?", &none, NOW).unwrap()), vec![castle.id.clone()]);
        assert_eq!(ids(for_message(&conn, "Was soll ich heute für Lena kochen?", &none, NOW).unwrap()), vec![lena.id.clone()]);
        assert!(for_message(&conn, "Mach Spotify bitte lauter", &none, NOW).unwrap().is_empty(), "one word of three is no fit");
        assert!(for_message(&conn, "Hallo", &none, NOW).unwrap().is_empty());
        // Preferences are in the system prompt already, and what was brought up isn't repeated.
        assert!(for_message(&conn, "Welches ist mein Lieblingsspiel Fortnite?", &none, NOW).unwrap().is_empty());
        let skip: BTreeSet<String> = [castle.id.clone()].into();
        assert!(for_message(&conn, "Wie weit sind wir mit dem Minecraft-Projekt?", &skip, NOW).unwrap().is_empty());
    }

    #[test]
    fn the_prompt_gets_pinned_ones_and_preferences() {
        let mut conn = test_connection();
        remember(&mut conn, "Mag Fortnite", "preference", None);
        let idea = remember(&mut conn, "Eine Uhr im Panel", "idea", None);
        remember(&mut conn, "Schwester heißt Lena", "fact", None);
        update(&mut conn, &Change { id: idea.id.clone(), pinned: Some(true), ..Change::default() }, NOW).unwrap();
        let (chosen, total) = for_prompt(&conn).unwrap();
        assert_eq!(total, 3);
        assert_eq!(chosen.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Eine Uhr im Panel", "Mag Fortnite"]);
    }

    #[test]
    fn stops_at_the_limit() {
        let mut conn = test_connection();
        for i in 0..MOST {
            conn.execute("INSERT INTO memories (id, text, created_at, updated_at) VALUES (?1, ?2, 0, 0)", params![format!("m{i}"), format!("Notiz Nummer {i} xq{i}")]).unwrap();
        }
        let err = add(&mut conn, &Draft { text: "Noch eine ganz andere Sache".into(), ..Draft::default() }, NOW).unwrap_err().to_string();
        assert!(err.contains("2000"), "{err}");
    }
}
