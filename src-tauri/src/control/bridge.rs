//! Minecraft through NOVA Bridge (1.13.1): a small Fabric mod of NOVA's own
//! (tools/nova-minecraft-bridge) that tells NOVA exactly where the player is, where trees
//! are and what is in the inventory, and drives Baritone, the open-source pathfinding bot
//! (https://github.com/cabaletta/baritone). "Fäll alle Bäume hier" becomes one Baritone job
//! that walks, chops and picks up by itself, instead of NOVA guessing from screenshots.
//!
//! - Profiles: NOVA finds Minecraft's folders (Minecraft Launcher, Modrinth App, Prism and
//!   MultiMC, CurseForge, every game it saw running, and mods folders the user added for clients
//!   like Lunar, NoRisk or Feather), with the version each one is set to.
//! - Automatic (1.13.2): while game control is on, NOVA keeps its bridge and the matching
//!   Baritone in every Fabric profile that has its own folder, and takes them out again when a
//!   profile changes to a version they don't fit, so Minecraft never refuses to start because
//!   of them. The shared .minecraft folder of the Minecraft Launcher is left to the user.
//! - Connection: every bridge registers its port and key in ~/.nova/minecraft/<pid>.json (and
//!   in its game's config folder), so NOVA connects whatever launcher started the game.
//! - Fair play: Baritone is a bot. NOVA only moves the player in singleplayer and on servers the
//!   user allowed (control::ControlPrefs::allowed_servers); everywhere else it only reads.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A Baritone release and NOVA's bridge built for the same Minecraft versions.
pub struct Supported {
    pub minecraft: &'static [&'static str],
    pub bridge_file: &'static str,
    pub bridge: &'static [u8],
    pub baritone: &'static str,
    pub baritone_sha256: &'static str,
}

macro_rules! bridge {
    ($versions:expr, $newest:literal, $baritone:literal, $sha:literal) => {
        Supported {
            minecraft: $versions,
            bridge_file: concat!("nova-bridge-1.2.0+mc", $newest, ".jar"),
            bridge: include_bytes!(concat!("../../resources/minecraft/nova-bridge-1.2.0+mc", $newest, ".jar")),
            baritone: $baritone,
            baritone_sha256: $sha,
        }
    };
}

/// Built by scripts/build-minecraft-bridge.mjs from tools/nova-minecraft-bridge (same table there).
pub const BRIDGES: &[Supported] = &[
    bridge!(&["1.20", "1.20.1"], "1.20.1", "1.10.5", "2ec4cb8f94d0655864090d38b7009aa014c294aa3c09e20069842be0054acc07"),
    bridge!(&["1.20.2"], "1.20.2", "1.10.6", "728b1868cbd68a0ca9ff537cac6551e2eb1b5b7964957b2862af7ee6d1274df0"),
    bridge!(&["1.20.3", "1.20.4"], "1.20.4", "1.10.7", "8844b852b71688431d38bfa95530c888f59b68ce7eb1ed7e3e0a05bc158b7c13"),
    bridge!(&["1.20.5", "1.20.6"], "1.20.6", "1.10.8", "edbea33d781e93da14bb75073622dfeb1653cdf3ccdcbc7fddfe8c7d0d3ddc02"),
    bridge!(&["1.21", "1.21.1"], "1.21.1", "1.11.3", "f9a9b17a41d7d7ad22c759058b14fd01e3319663282e66f99e18153237fa6767"),
    bridge!(&["1.21.2", "1.21.3"], "1.21.3", "1.12.0", "b3b36aa3d74c4df053d147ee9254b70c15f4d1e5e11a2766141a146eea3bd60b"),
    bridge!(&["1.21.4"], "1.21.4", "1.13.1", "bfb79c3cdb8fe1f7697999b1f9c7f08ea29775f3b69d48ad90c387690ee67b05"),
    bridge!(&["1.21.5"], "1.21.5", "1.14.0", "e7c84733fa7c86d15743866cdd46e46eb27ce8285b1a21fbc95113c6a4d0b9d8"),
    bridge!(&["1.21.6", "1.21.7", "1.21.8"], "1.21.8", "1.15.0", "c58ef35a133b6ffce96a74682138ac2ee818cbc063b7c62671db9f9d7d783ebb"),
    bridge!(&["1.21.9", "1.21.10"], "1.21.10", "1.16.0", "7a8c2d08fb6e66b2bc32dd6d78570c798186eed114e6e88f692af4e3742a2b46"),
    bridge!(&["1.21.11"], "1.21.11", "1.17.0", "a1646893c2a6338ea6bf1a3bdecf2cd743ede61e31a4324bd79a82f3d03360f9"),
];

pub fn supported(minecraft: &str) -> Option<&'static Supported> {
    BRIDGES.iter().find(|s| s.minecraft.contains(&minecraft))
}

/// "1.20.1 bis 1.21.11" for the settings page.
pub fn supported_range() -> String {
    let first = BRIDGES.first().and_then(|s| s.minecraft.last()).copied().unwrap_or("?");
    let last = BRIDGES.last().and_then(|s| s.minecraft.last()).copied().unwrap_or("?");
    format!("{first} bis {last}")
}

fn baritone_url(version: &str) -> String {
    format!("https://github.com/cabaletta/baritone/releases/download/v{version}/baritone-api-fabric-{version}.jar")
}

pub fn baritone_file(version: &str) -> String {
    format!("baritone-api-fabric-{version}.jar")
}

// ---------------------------------------------------------------------------
// Profiles

/// A mods folder the user added for a client NOVA can't find by itself (Lunar, NoRisk, Feather).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CustomFolder {
    pub dir: String,
    pub minecraft: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    pub launcher: String,
    /// The game folder (for a custom folder: the mods folder itself).
    pub dir: String,
    pub mods_dir: String,
    /// Set in the launcher, else from the last start's log or the Fabric API jar's name.
    pub minecraft: Option<String>,
    pub fabric: bool,
    pub bridge: bool,
    pub baritone: bool,
    /// The game that is running right now uses this folder.
    pub running: bool,
    /// NOVA can install its bridge here.
    pub supported: bool,
    /// NOVA keeps it set up by itself (own folder per profile, not the shared .minecraft).
    pub automatic: bool,
}

/// A folder to look at, and what its launcher says about it.
struct Candidate {
    launcher: String,
    name: String,
    game_dir: PathBuf,
    mods_dir: PathBuf,
    /// (version, Fabric) as the launcher has it set.
    configured: Option<(String, bool)>,
    automatic: bool,
}

/// Modrinth App: version and loader per profile folder, from its own database (read-only).
fn modrinth_settings(root: &Path) -> std::collections::HashMap<String, (String, bool)> {
    let mut found = std::collections::HashMap::new();
    let Ok(db) = rusqlite::Connection::open_with_flags(root.join("app.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX) else { return found };
    let _ = db.busy_timeout(Duration::from_millis(500));
    // Newer app versions keep it per content set, older ones in a profiles table.
    for query in [
        "SELECT i.path, s.game_version, s.loader FROM instances i JOIN instance_content_sets s ON s.id = i.applied_content_set_id",
        "SELECT path, game_version, mod_loader FROM profiles",
    ] {
        let Ok(mut statement) = db.prepare(query) else { continue };
        let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<String>>(2)?)));
        if let Ok(rows) = rows {
            for (path, version, loader) in rows.flatten() {
                if let Some(version) = version {
                    found.insert(path, (version, loader.is_some_and(|l| l.eq_ignore_ascii_case("fabric"))));
                }
            }
        }
        if !found.is_empty() {
            break;
        }
    }
    found
}

/// Prism Launcher and MultiMC: mmc-pack.json next to the game folder.
pub fn prism_settings(pack: &str) -> Option<(String, bool)> {
    let pack: Value = serde_json::from_str(pack).ok()?;
    let components = pack["components"].as_array()?;
    let version = components.iter().find(|c| c["uid"] == "net.minecraft")?["version"].as_str()?.to_string();
    let fabric = components.iter().any(|c| c["uid"] == "net.fabricmc.fabric-loader");
    Some((version, fabric))
}

/// CurseForge: minecraftinstance.json in the instance folder.
pub fn curseforge_settings(instance: &str) -> Option<(String, bool)> {
    let instance: Value = serde_json::from_str(instance).ok()?;
    let version = instance["gameVersion"].as_str()?.to_string();
    let loader = instance["baseModLoader"]["name"].as_str().unwrap_or("").to_lowercase();
    Some((version, loader.starts_with("fabric")))
}

/// Every Minecraft folder NOVA knows about: launchers' own, games it saw running (`seen`) and
/// folders the user added.
fn candidates(seen: &[PathBuf], custom: &[CustomFolder]) -> Vec<Candidate> {
    let mut found = Vec::new();
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let subdirs = |root: &Path| -> Vec<PathBuf> { std::fs::read_dir(root).map(|e| e.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default() };
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(appdata) = &appdata {
        let vanilla = appdata.join(".minecraft");
        if vanilla.is_dir() {
            // Shared by every version the Minecraft Launcher starts: only by hand.
            found.push(Candidate { launcher: "Minecraft Launcher".into(), name: "Minecraft".into(), mods_dir: vanilla.join("mods"), game_dir: vanilla, configured: None, automatic: false });
        }
        let modrinth = appdata.join("ModrinthApp");
        let settings = modrinth_settings(&modrinth);
        for dir in subdirs(&modrinth.join("profiles")) {
            let name = name_of(&dir);
            found.push(Candidate { launcher: "Modrinth".into(), configured: settings.get(&name).cloned(), mods_dir: dir.join("mods"), name, game_dir: dir, automatic: true });
        }
        for root in [appdata.join("PrismLauncher").join("instances"), appdata.join("MultiMC").join("instances")] {
            for instance in subdirs(&root) {
                let Some(game_dir) = [".minecraft", "minecraft"].iter().map(|d| instance.join(d)).find(|d| d.is_dir()) else { continue };
                let configured = std::fs::read_to_string(instance.join("mmc-pack.json")).ok().and_then(|p| prism_settings(&p));
                found.push(Candidate { launcher: "Prism".into(), name: name_of(&instance), mods_dir: game_dir.join("mods"), game_dir, configured, automatic: true });
            }
        }
    }
    if let Some(home) = &home {
        for dir in subdirs(&home.join("curseforge").join("minecraft").join("Instances")) {
            let configured = std::fs::read_to_string(dir.join("minecraftinstance.json")).ok().and_then(|i| curseforge_settings(&i));
            found.push(Candidate { launcher: "CurseForge".into(), name: name_of(&dir), mods_dir: dir.join("mods"), game_dir: dir, configured, automatic: true });
        }
    }
    for dir in seen {
        if dir.is_dir() && !found.iter().any(|c| same_dir(&c.game_dir, dir)) {
            let shared = appdata.as_ref().is_some_and(|a| same_dir(&a.join(".minecraft"), dir));
            found.push(Candidate { launcher: "Anderer Launcher".into(), name: name_of(dir), mods_dir: dir.join("mods"), game_dir: dir.clone(), configured: None, automatic: !shared });
        }
    }
    for folder in custom {
        let dir = PathBuf::from(&folder.dir);
        if dir.is_dir() {
            found.push(Candidate { launcher: "Eigener Ordner".into(), name: name_of(&dir), mods_dir: dir.clone(), game_dir: dir, configured: Some((folder.minecraft.clone(), true)), automatic: true });
        }
    }
    found
}

/// "Loading Minecraft 1.21.11 with Fabric Loader 0.18.1" → ("1.21.11", fabric).
pub fn version_from_log(log: &str) -> Option<(String, bool)> {
    for line in log.lines().take(400) {
        if let Some(rest) = line.split("Loading Minecraft ").nth(1) {
            let version = rest.split_whitespace().next()?.to_string();
            return Some((version, rest.contains("Fabric Loader")));
        }
    }
    None
}

/// "fabric-api-0.141.6+1.21.11.jar" → "1.21.11".
pub fn version_from_fabric_api(file: &str) -> Option<String> {
    let lower = file.to_lowercase();
    if !lower.starts_with("fabric-api-") || !lower.ends_with(".jar") {
        return None;
    }
    lower.trim_end_matches(".jar").rsplit('+').next().filter(|v| v.starts_with('1') || v.starts_with('2')).map(str::to_string)
}

fn jars(mods_dir: &Path) -> Vec<String> {
    std::fs::read_dir(mods_dir)
        .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.to_lowercase().ends_with(".jar")).collect())
        .unwrap_or_default()
}

fn describe(candidate: Candidate, running: Option<&Path>) -> Profile {
    let jars = jars(&candidate.mods_dir);
    let fabric_api = jars.iter().find_map(|j| version_from_fabric_api(j));
    let (minecraft, fabric) = match candidate.configured {
        Some((version, fabric)) => (Some(version), fabric),
        None => match std::fs::read_to_string(candidate.game_dir.join("logs").join("latest.log")).ok().and_then(|log| version_from_log(&log)) {
            Some((version, fabric)) => (Some(version), fabric || fabric_api.is_some()),
            None => (fabric_api.clone(), fabric_api.is_some()),
        },
    };
    let lower: Vec<String> = jars.iter().map(|j| j.to_lowercase()).collect();
    let supported = fabric && minecraft.as_deref().and_then(supported).is_some();
    Profile {
        running: running.is_some_and(|r| same_dir(r, &candidate.game_dir)),
        bridge: lower.iter().any(|j| j.starts_with("nova-bridge")),
        baritone: lower.iter().any(|j| j.starts_with("baritone")),
        name: candidate.name,
        launcher: candidate.launcher,
        dir: candidate.game_dir.display().to_string(),
        mods_dir: candidate.mods_dir.display().to_string(),
        minecraft,
        fabric,
        supported,
        automatic: candidate.automatic,
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    norm(a) == norm(b)
}

/// The folders of the Minecraft games that are running now (their `--gameDir`).
pub fn running_game_dirs() -> Vec<PathBuf> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut sys) = System::new() else { return Vec::new() };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always));
    let mut dirs = Vec::new();
    for process in sys.processes().values() {
        let name = process.name().to_string_lossy().to_lowercase();
        if !name.starts_with("java") {
            continue;
        }
        let args: Vec<String> = process.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        if let Some(dir) = args.iter().position(|a| a == "--gameDir").and_then(|i| args.get(i + 1)) {
            dirs.push(PathBuf::from(dir));
        }
    }
    dirs
}

pub fn running_game_dir() -> Option<PathBuf> {
    running_game_dirs().into_iter().next()
}

pub fn profiles(seen: &[PathBuf], custom: &[CustomFolder]) -> Vec<Profile> {
    let running = running_game_dirs();
    let mut all_seen = seen.to_vec();
    all_seen.extend(running.iter().cloned());
    let mut list: Vec<Profile> = candidates(&all_seen, custom)
        .into_iter()
        .map(|c| {
            let dir = c.game_dir.clone();
            describe(c, running.iter().find(|r| same_dir(r, &dir)).map(PathBuf::as_path))
        })
        .collect();
    // The running ones first, then supported ones.
    list.sort_by_key(|p| (!p.running, !p.supported, p.name.to_lowercase()));
    list
}

/// The options.txt that counts: the running game's, else the most recently used one.
pub fn options_file() -> Option<PathBuf> {
    if let Some(dir) = running_game_dir() {
        let file = dir.join("options.txt");
        if file.is_file() {
            return Some(file);
        }
    }
    candidates(&[], &[])
        .into_iter()
        .map(|c| c.game_dir.join("options.txt"))
        .filter(|f| f.is_file())
        .max_by_key(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
}

// ---------------------------------------------------------------------------
// Install and keep up to date

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&<sha2::Sha256 as sha2::Digest>::digest(bytes))
}

/// The official Baritone jar, from NOVA's cache or GitHub, checked against its pinned SHA-256.
pub async fn baritone_bytes(target: &Supported, cache: &Path) -> Result<Vec<u8>, String> {
    let cached = cache.join(baritone_file(target.baritone));
    if let Ok(bytes) = std::fs::read(&cached) {
        if sha256(&bytes) == target.baritone_sha256 {
            return Ok(bytes);
        }
    }
    let response = crate::http::client().get(baritone_url(target.baritone)).send().await.map_err(|e| format!("Baritone ließ sich nicht laden: {}", crate::http::describe(e)))?;
    if !response.status().is_success() {
        return Err(format!("GitHub hat Baritone nicht geliefert ({}).", response.status()));
    }
    let bytes = crate::http::read_limited(response, 32 * 1024 * 1024).await?;
    if sha256(&bytes) != target.baritone_sha256 {
        return Err("Die geladene Baritone-Datei stimmt nicht mit der geprüften Version überein. Nichts installiert.".into());
    }
    let _ = std::fs::create_dir_all(cache);
    let _ = std::fs::write(&cached, &bytes);
    Ok(bytes)
}

/// What one setup changed (`placed` are files NOVA put there and may take out again).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Setup {
    pub said: Vec<String>,
    pub placed: Vec<PathBuf>,
    pub removed: Vec<PathBuf>,
}

/// Brings a profile's mods folder in line: NOVA's bridge and Baritone for its version, nothing
/// of NOVA's that doesn't fit. `ours` lists the Baritone jars NOVA put there earlier (a jar the
/// user installed themselves is never touched). Only while the game isn't running from it.
pub async fn set_up(profile: &Profile, ours: &[PathBuf], cache: &Path) -> Result<Setup, String> {
    let mods_dir = PathBuf::from(&profile.mods_dir);
    let mut setup = Setup::default();
    let target = if profile.fabric { profile.minecraft.as_deref().and_then(supported) } else { None };
    let ours_here: Vec<PathBuf> = ours.iter().filter(|p| p.parent().is_some_and(|d| same_dir(d, &mods_dir))).cloned().collect();
    // Out with what doesn't fit (another version, or a version NOVA has no bridge for).
    for name in jars(&mods_dir) {
        let path = mods_dir.join(&name);
        let wrong_bridge = name.to_lowercase().starts_with("nova-bridge") && target.is_none_or(|t| name != t.bridge_file);
        let wrong_baritone = ours_here.iter().any(|p| same_dir(p, &path)) && target.is_none_or(|t| name != baritone_file(t.baritone));
        if wrong_bridge || wrong_baritone {
            if std::fs::remove_file(&path).is_ok() {
                setup.removed.push(path);
            }
        }
    }
    let Some(target) = target else {
        if !setup.removed.is_empty() {
            setup.said.push(format!("NOVA Bridge aus „{}“ entfernt: Minecraft {} wird nicht unterstützt", profile.name, profile.minecraft.as_deref().unwrap_or("?")));
        }
        return Ok(setup);
    };
    std::fs::create_dir_all(&mods_dir).map_err(|e| format!("Der Mods-Ordner ließ sich nicht anlegen: {e}"))?;
    let bridge = mods_dir.join(target.bridge_file);
    if std::fs::read(&bridge).map(|b| b != target.bridge).unwrap_or(true) {
        std::fs::write(&bridge, target.bridge).map_err(|e| format!("NOVA Bridge ließ sich nicht kopieren: {e}"))?;
        setup.said.push(format!("NOVA Bridge in „{}“ eingerichtet (Minecraft {})", profile.name, profile.minecraft.as_deref().unwrap_or("?")));
    }
    let has_baritone = jars(&mods_dir).iter().any(|j| j.to_lowercase().starts_with("baritone"));
    if !has_baritone {
        let bytes = baritone_bytes(target, cache).await?;
        let path = mods_dir.join(baritone_file(target.baritone));
        std::fs::write(&path, &bytes).map_err(|e| format!("Baritone ließ sich nicht speichern: {e}"))?;
        setup.said.push(format!("Baritone {} dazu", target.baritone));
        setup.placed.push(path);
    }
    Ok(setup)
}

// ---------------------------------------------------------------------------
// Talking to the bridge

#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub port: u16,
    pub token: String,
}

pub fn connection_in(dir: &Path) -> Result<Connection, String> {
    let raw = std::fs::read_to_string(dir.join("config").join("nova-bridge.json")).map_err(|_| "NOVA Bridge läuft in diesem Minecraft nicht. Installiere sie unter Einstellungen → Steuerung und starte Minecraft neu.".to_string())?;
    let config: Value = serde_json::from_str(&raw).map_err(|_| "Die Datei von NOVA Bridge ist kaputt. Starte Minecraft neu.".to_string())?;
    let port = config["port"].as_u64().filter(|p| (1..=65535).contains(p)).ok_or("NOVA Bridge hat keinen Port angegeben.")? as u16;
    let token = config["token"].as_str().filter(|t| t.len() >= 32).ok_or("NOVA Bridge hat keinen Schlüssel angegeben.")?.to_string();
    Ok(Connection { port, token })
}

/// ~/.nova/minecraft: one file per running game with NOVA Bridge (written by the mod).
pub fn registry_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".nova").join("minecraft"))
}

/// A running game's bridge, as it registered itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Registered {
    pub connection: Connection,
    pub game_dir: Option<PathBuf>,
    pub minecraft: Option<String>,
}

pub fn parse_registration(raw: &str) -> Option<(u32, Registered)> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let pid = value["pid"].as_u64()? as u32;
    let port = value["port"].as_u64().filter(|p| (1..=65535).contains(p))? as u16;
    let token = value["token"].as_str().filter(|t| t.len() >= 32)?.to_string();
    Some((pid, Registered { connection: Connection { port, token }, game_dir: value["gameDir"].as_str().map(PathBuf::from), minecraft: value["minecraft"].as_str().map(str::to_string) }))
}

/// The bridges of the games running now, newest first. Files of games that ended go.
pub fn registered() -> Vec<Registered> {
    let Some(dir) = registry_dir() else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| (std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
        .collect();
    if files.is_empty() {
        return Vec::new();
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let alive = {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        let Ok(mut sys) = System::new() else { return Vec::new() };
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        sys.processes().keys().map(|pid| pid.as_u32()).collect::<std::collections::HashSet<u32>>()
    };
    let mut found = Vec::new();
    for (_, path) in files {
        match std::fs::read_to_string(&path).ok().and_then(|raw| parse_registration(&raw)) {
            Some((pid, registered)) if alive.contains(&pid) => found.push(registered),
            // A game that ended (or a broken file): nothing to connect to.
            _ => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    found
}

/// The bridge of the Minecraft that runs now, whatever launcher started it.
pub fn connect() -> Result<Connection, String> {
    if let Some(registered) = registered().into_iter().next() {
        return Ok(registered.connection);
    }
    let dir = running_game_dir().ok_or("Minecraft läuft gerade nicht.")?;
    connection_in(&dir)
}

/// One request: a JSON line out, a JSON line back.
pub fn call(connection: &Connection, cmd: &str, args: Value) -> Result<Value, String> {
    call_within(connection, cmd, args, Duration::from_secs(12))
}

/// For what takes a while in the game (crafting many batches).
pub fn call_slow(connection: &Connection, cmd: &str, args: Value) -> Result<Value, String> {
    call_within(connection, cmd, args, Duration::from_secs(90))
}

fn call_within(connection: &Connection, cmd: &str, args: Value, wait: Duration) -> Result<Value, String> {
    let address = SocketAddr::from(([127, 0, 0, 1], connection.port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).map_err(|_| "NOVA Bridge antwortet nicht. Ist Minecraft geöffnet und die Bridge installiert? Nach dem Installieren Minecraft neu starten.".to_string())?;
    stream.set_read_timeout(Some(wait)).ok();
    stream.set_write_timeout(Some(Duration::from_secs(4))).ok();
    let mut request = match args {
        Value::Object(map) => Value::Object(map),
        _ => json!({}),
    };
    request["cmd"] = json!(cmd);
    request["token"] = json!(connection.token);
    let mut line = request.to_string();
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| format!("NOVA Bridge: {e}"))?;
    let mut answer = String::new();
    BufReader::new(stream.take_limit()).read_line(&mut answer).map_err(|e| format!("NOVA Bridge: {e}"))?;
    let value: Value = serde_json::from_str(answer.trim()).map_err(|_| "NOVA Bridge hat Unsinn geantwortet.".to_string())?;
    if value["ok"].as_bool() == Some(true) {
        Ok(value)
    } else {
        Err(value["error"].as_str().unwrap_or("NOVA Bridge meldet einen Fehler").to_string())
    }
}

trait TakeLimit {
    fn take_limit(self) -> std::io::Take<TcpStream>;
}

impl TakeLimit for TcpStream {
    /// An answer is a few KB; more is never read.
    fn take_limit(self) -> std::io::Take<TcpStream> {
        std::io::Read::take(self, 1024 * 1024)
    }
}

// ---------------------------------------------------------------------------
// What the model reads

/// One paragraph about the player and Baritone.
pub fn describe_state(state: &Value) -> String {
    if state["inWorld"].as_bool() != Some(true) {
        return format!("Minecraft {} is open but the player isn't in a world (menu: {}).", state["minecraft"].as_str().unwrap_or("?"), state["screen"].as_str().unwrap_or("none"));
    }
    let pos = &state["pos"];
    let mut items: Vec<(String, i64)> = state["inventory"].as_object().map(|o| o.iter().map(|(k, v)| (k.trim_start_matches("minecraft:").to_string(), v.as_i64().unwrap_or(0))).collect()).unwrap_or_default();
    items.sort_by_key(|(_, n)| -n);
    let inventory = items.iter().take(15).map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ");
    let baritone = &state["baritone"];
    let bot = if baritone["installed"].as_bool() != Some(true) {
        "Baritone is not installed".to_string()
    } else if baritone["active"].as_bool() == Some(true) {
        format!("Baritone is busy ({})", baritone["process"].as_str().unwrap_or("working"))
    } else {
        "Baritone is idle".to_string()
    };
    let players = state["players"].as_array().map(|p| p.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    format!(
        "Minecraft {}, {} ({}), position x {} y {} z {}, health {}/{}, food {}/20, holding {}. Inventory: {}. {}.{}{}",
        state["minecraft"].as_str().unwrap_or("?"),
        if state["server"].as_str() == Some("singleplayer") { "singleplayer".to_string() } else { format!("server {}", state["server"].as_str().unwrap_or("?")) },
        state["dimension"].as_str().unwrap_or("?"),
        pos["x"],
        pos["y"],
        pos["z"],
        state["health"].as_f64().map_or("?".into(), |h| format!("{h:.0}")),
        state["maxHealth"].as_f64().map_or("?".into(), |h| format!("{h:.0}")),
        state["food"],
        state["held"].as_str().map_or("nothing".into(), |h| h.trim_start_matches("minecraft:").to_string()),
        if inventory.is_empty() { "empty".to_string() } else { inventory },
        bot,
        if players.is_empty() { String::new() } else { format!(" Other players nearby: {players}.") },
        // NOVA closes the pause menu itself before it acts, so that is nothing to tell the user.
        "",
    )
}

pub fn describe_scan(scan: &Value) -> String {
    let trees = scan["trees"].as_array().cloned().unwrap_or_default();
    let mut text = format!("{} tree(s) with {} logs within {} blocks.", scan["treeCount"], scan["treeLogs"], scan["radius"]);
    for tree in trees.iter().take(12) {
        let ids = tree["ids"].as_array().map(|i| i.iter().filter_map(Value::as_str).map(|s| s.trim_start_matches("minecraft:")).collect::<Vec<_>>().join("/")).unwrap_or_default();
        text.push_str(&format!("\n- {ids}: {} logs, {} blocks away (x {} y {} z {})", tree["logs"], tree["distance"], tree["x"], tree["y"], tree["z"]));
    }
    if scan["builtLogs"].as_i64().unwrap_or(0) > 0 {
        let built = scan["builtIds"].as_object().map(|o| o.iter().map(|(k, v)| format!("{v} {}", k.trim_start_matches("minecraft:"))).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        text.push_str(&format!("\nAlso {} logs without leaves nearby, probably built by players: {built}. Felling trees of the same wood can reach those too.", scan["builtLogs"]));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_minecraft_version() {
        let log = "[20:31:02] [main/INFO]: Loading Minecraft 1.21.11 with Fabric Loader 0.18.1\n[20:31:03] [main/INFO]: Loading 70 mods";
        assert_eq!(version_from_log(log), Some(("1.21.11".into(), true)));
        assert_eq!(version_from_log("[main/INFO]: Loading Minecraft 1.21.1 with Fabric Loader 0.16.5"), Some(("1.21.1".into(), true)));
        assert_eq!(version_from_log("nothing here"), None);
        assert_eq!(version_from_fabric_api("fabric-api-0.141.6+1.21.11.jar"), Some("1.21.11".into()));
        assert_eq!(version_from_fabric_api("fabric-api-0.116.15+1.21.1.jar"), Some("1.21.1".into()));
        assert_eq!(version_from_fabric_api("sodium-fabric-0.8.11+mc1.21.11.jar"), None);
    }

    #[test]
    fn both_supported_versions_carry_a_real_bridge() {
        for s in BRIDGES {
            // A jar is a zip: "PK".
            assert_eq!(&s.bridge[..2], b"PK", "{}", s.bridge_file);
            assert!(s.bridge_file.contains(s.minecraft.last().unwrap()));
            assert_eq!(s.baritone_sha256.len(), 64);
        }
        assert_eq!(supported("1.21.11").unwrap().baritone, "1.17.0");
        assert_eq!(supported("1.21.7").unwrap().baritone, "1.15.0");
        assert_eq!(supported("1.20").unwrap().baritone, "1.10.5");
        assert!(supported("1.19.4").is_none() && supported("26.3").is_none());
        assert_eq!(supported_range(), "1.20.1 bis 1.21.11");
    }

    #[test]
    fn reads_the_bridge_connection() {
        let dir = std::env::temp_dir().join(format!("nova-bridge-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("config")).unwrap();
        assert!(connection_in(&dir).is_err());
        std::fs::write(dir.join("config").join("nova-bridge.json"), r#"{"port":51234,"token":"0123456789abcdef0123456789abcdef0123456789abcdef","bridge":"1.0.0"}"#).unwrap();
        assert_eq!(connection_in(&dir).unwrap().port, 51234);
        std::fs::write(dir.join("config").join("nova-bridge.json"), r#"{"port":0,"token":"x"}"#).unwrap();
        assert!(connection_in(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_launcher_settings() {
        let pack = r#"{"components":[{"uid":"org.lwjgl3","version":"3.3.3"},{"uid":"net.minecraft","version":"1.21.1"},{"uid":"net.fabricmc.fabric-loader","version":"0.16.5"}],"formatVersion":1}"#;
        assert_eq!(prism_settings(pack), Some(("1.21.1".into(), true)));
        assert_eq!(prism_settings(r#"{"components":[{"uid":"net.minecraft","version":"1.20.1"},{"uid":"net.minecraftforge","version":"47.2.0"}]}"#), Some(("1.20.1".into(), false)));
        assert_eq!(curseforge_settings(r#"{"gameVersion":"1.21.4","baseModLoader":{"name":"fabric-0.16.9-1.21.4"}}"#), Some(("1.21.4".into(), true)));
        assert_eq!(curseforge_settings(r#"{"gameVersion":"1.20.1","baseModLoader":{"name":"forge-47.2.0"}}"#), Some(("1.20.1".into(), false)));
    }

    #[test]
    fn reads_a_registration() {
        let (pid, registered) = parse_registration(r#"{"port":50111,"token":"0123456789abcdef0123456789abcdef01","pid":4242,"minecraft":"1.21.11","gameDir":"C:\\mc\\ModTest"}"#).unwrap();
        assert_eq!(pid, 4242);
        assert_eq!(registered.connection.port, 50111);
        assert_eq!(registered.minecraft.as_deref(), Some("1.21.11"));
        assert!(parse_registration(r#"{"port":50111,"token":"short","pid":1}"#).is_none());
    }

    fn temp_profile(name: &str, minecraft: &str, fabric: bool) -> (PathBuf, Profile) {
        let dir = std::env::temp_dir().join(format!("nova-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("mods")).unwrap();
        let profile = Profile {
            name: name.into(),
            launcher: "Modrinth".into(),
            dir: dir.display().to_string(),
            mods_dir: dir.join("mods").display().to_string(),
            minecraft: Some(minecraft.into()),
            fabric,
            bridge: false,
            baritone: false,
            running: false,
            supported: true,
            automatic: true,
        };
        (dir, profile)
    }

    #[test]
    fn keeps_a_profile_in_line_with_its_version() {
        let cache = std::env::temp_dir().join(format!("nova-setup-cache-{}", std::process::id()));
        std::fs::create_dir_all(&cache).unwrap();
        // No network in tests: a fake Baritone in the cache would fail its checksum, so the
        // user's own Baritone is used here.
        let (dir, profile) = temp_profile("a", "1.21.11", true);
        std::fs::write(dir.join("mods").join("baritone-standalone-fabric-1.17.0.jar"), b"PK users own").unwrap();
        std::fs::write(dir.join("mods").join("nova-bridge-1.0.0+mc1.21.11.jar"), b"PK old").unwrap();
        let setup = tauri::async_runtime::block_on(set_up(&profile, &[], &cache)).unwrap();
        let names = jars(&dir.join("mods"));
        assert!(names.contains(&"nova-bridge-1.2.0+mc1.21.11.jar".to_string()), "{names:?}");
        assert!(!names.contains(&"nova-bridge-1.0.0+mc1.21.11.jar".to_string()));
        assert!(names.contains(&"baritone-standalone-fabric-1.17.0.jar".to_string()), "the user's own Baritone stays");
        assert!(setup.placed.is_empty());
        // Nothing changes the second time.
        assert!(tauri::async_runtime::block_on(set_up(&profile, &[], &cache)).unwrap().said.is_empty());

        // The profile moved to a version NOVA has no bridge for: NOVA's files go, the user's stay.
        let ours = dir.join("mods").join("baritone-api-fabric-1.17.0.jar");
        std::fs::write(&ours, b"PK ours").unwrap();
        let moved = Profile { minecraft: Some("26.3".into()), ..profile.clone() };
        let setup = tauri::async_runtime::block_on(set_up(&moved, std::slice::from_ref(&ours), &cache)).unwrap();
        let names = jars(&dir.join("mods"));
        assert!(!names.iter().any(|n| n.starts_with("nova-bridge")), "{names:?}");
        assert!(!names.contains(&"baritone-api-fabric-1.17.0.jar".to_string()));
        assert!(names.contains(&"baritone-standalone-fabric-1.17.0.jar".to_string()));
        assert_eq!(setup.removed.len(), 2);

        // Not Fabric: nothing is put there.
        let (forge_dir, forge) = temp_profile("b", "1.21.11", false);
        assert!(tauri::async_runtime::block_on(set_up(&forge, &[], &cache)).unwrap().said.is_empty());
        assert!(jars(&forge_dir.join("mods")).is_empty());
        for d in [dir, forge_dir, cache] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn talks_one_json_line_each_way() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(socket.try_clone().unwrap()).read_line(&mut line).unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            let answer = if request["token"] == "k".repeat(40) && request["cmd"] == "scan" && request["radius"] == 20 { json!({ "ok": true, "treeCount": 2 }) } else { json!({ "ok": false, "error": "wrong key" }) };
            socket.write_all(format!("{answer}\n").as_bytes()).unwrap();
        });
        let connection = Connection { port, token: "k".repeat(40) };
        let answer = call(&connection, "scan", json!({ "radius": 20 })).unwrap();
        assert_eq!(answer["treeCount"], 2);
        server.join().unwrap();
    }

    /// Real folders on this PC: `cargo test --lib real_minecraft_profiles -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_minecraft_profiles() {
        for profile in profiles(&[], &[]) {
            eprintln!("{profile:?}");
        }
        eprintln!("options: {:?}", options_file());
        eprintln!("registered bridges: {:?}", registered().len());
        assert!(!profiles(&[], &[]).is_empty());
    }

    #[test]
    fn says_what_the_game_shows() {
        let state = json!({
            "ok": true, "minecraft": "1.21.11", "inWorld": true, "server": "singleplayer", "dimension": "minecraft:overworld",
            "pos": { "x": 10.0, "y": 64.0, "z": -5.0 }, "health": 20.0, "maxHealth": 20.0, "food": 18, "held": "minecraft:iron_axe",
            "inventory": { "minecraft:oak_log": 12, "minecraft:dirt": 3 }, "players": [], "paused": false,
            "baritone": { "installed": true, "active": true, "process": "Mine" }
        });
        let text = describe_state(&state);
        assert!(text.contains("singleplayer") && text.contains("12 oak_log") && text.contains("iron_axe") && text.contains("busy (Mine)"));
        let scan = json!({ "treeCount": 1, "treeLogs": 5, "radius": 32, "trees": [{ "x": 1, "y": 64, "z": 2, "logs": 5, "distance": 4, "ids": ["minecraft:birch_log"] }], "builtLogs": 8, "builtIds": { "minecraft:oak_log": 8 } });
        let text = describe_scan(&scan);
        assert!(text.contains("birch_log: 5 logs") && text.contains("8 oak_log"));
    }
}
