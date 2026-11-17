//! Minecraft through NOVA Bridge (1.13.1): a small Fabric mod of NOVA's own
//! (tools/nova-minecraft-bridge) that tells NOVA exactly where the player is, where trees
//! are and what is in the inventory, and drives Baritone, the open-source pathfinding bot
//! (https://github.com/cabaletta/baritone). "Fäll alle Bäume hier" becomes one Baritone job
//! that walks, chops and picks up by itself, instead of NOVA guessing from screenshots.
//!
//! - Profiles: NOVA finds Minecraft's folders (Minecraft Launcher, Modrinth App, Prism,
//!   CurseForge) and the one the running game uses (its `--gameDir`).
//! - Connection: the mod listens on 127.0.0.1 with a random key it writes to
//!   `<game folder>/config/nova-bridge.json`; one JSON line each way.
//! - Install: NOVA puts its bridge (built into NOVA, see `BRIDGES`) and the official Baritone
//!   release for that Minecraft version (downloaded from GitHub, checked by SHA-256) into the
//!   profile's mods folder, after the user clicked "Installieren".
//! - Fair play: Baritone is a bot. NOVA only moves the player in singleplayer and on servers the
//!   user allowed (control::ControlPrefs::allowed_servers); everywhere else it only reads.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};

/// A supported Minecraft version: NOVA's bridge for it and the Baritone release built for it.
pub struct Supported {
    pub minecraft: &'static str,
    pub bridge_file: &'static str,
    pub bridge: &'static [u8],
    pub baritone: &'static str,
    pub baritone_sha256: &'static str,
}

/// Built by scripts/build-minecraft-bridge.mjs from tools/nova-minecraft-bridge.
pub const BRIDGES: &[Supported] = &[
    Supported {
        minecraft: "1.21.1",
        bridge_file: "nova-bridge-1.0.0+mc1.21.1.jar",
        bridge: include_bytes!("../../resources/minecraft/nova-bridge-1.0.0+mc1.21.1.jar"),
        baritone: "1.11.3",
        baritone_sha256: "f9a9b17a41d7d7ad22c759058b14fd01e3319663282e66f99e18153237fa6767",
    },
    Supported {
        minecraft: "1.21.11",
        bridge_file: "nova-bridge-1.0.0+mc1.21.11.jar",
        bridge: include_bytes!("../../resources/minecraft/nova-bridge-1.0.0+mc1.21.11.jar"),
        baritone: "1.17.0",
        baritone_sha256: "a1646893c2a6338ea6bf1a3bdecf2cd743ede61e31a4324bd79a82f3d03360f9",
    },
];

pub fn supported(minecraft: &str) -> Option<&'static Supported> {
    BRIDGES.iter().find(|s| s.minecraft == minecraft)
}

fn baritone_url(version: &str) -> String {
    format!("https://github.com/cabaletta/baritone/releases/download/v{version}/baritone-api-fabric-{version}.jar")
}

// ---------------------------------------------------------------------------
// Profiles

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    pub launcher: String,
    pub dir: String,
    /// From the last start's log (or the Fabric API jar's name).
    pub minecraft: Option<String>,
    pub fabric: bool,
    pub bridge: bool,
    pub baritone: bool,
    /// The game that is running right now uses this folder.
    pub running: bool,
    /// NOVA can install its bridge here.
    pub supported: bool,
}

/// Every Minecraft folder NOVA knows about: (launcher, name, folder).
fn candidates() -> Vec<(String, String, PathBuf)> {
    let mut found = Vec::new();
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    if let Some(appdata) = &appdata {
        let vanilla = appdata.join(".minecraft");
        if vanilla.is_dir() {
            found.push(("Minecraft Launcher".to_string(), "Minecraft".to_string(), vanilla));
        }
        let mut each = |launcher: &str, root: PathBuf, inner: &[&str]| {
            let Ok(entries) = std::fs::read_dir(&root) else { return };
            for entry in entries.flatten().filter(|e| e.path().is_dir()) {
                let dir = inner.iter().map(|i| entry.path().join(i)).find(|d| d.is_dir()).unwrap_or_else(|| entry.path());
                found.push((launcher.to_string(), entry.file_name().to_string_lossy().into_owned(), dir));
            }
        };
        each("Modrinth", appdata.join("ModrinthApp").join("profiles"), &[]);
        each("Prism", appdata.join("PrismLauncher").join("instances"), &["minecraft", ".minecraft"]);
        if let Some(home) = &home {
            each("CurseForge", home.join("curseforge").join("minecraft").join("Instances"), &[]);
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

fn mods(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir.join("mods"))
        .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.to_lowercase().ends_with(".jar")).collect())
        .unwrap_or_default()
}

fn describe(launcher: String, name: String, dir: PathBuf, running: Option<&Path>) -> Profile {
    let jars = mods(&dir);
    let from_log = std::fs::read_to_string(dir.join("logs").join("latest.log")).ok().and_then(|log| version_from_log(&log));
    let fabric_api = jars.iter().find_map(|j| version_from_fabric_api(j));
    let (minecraft, fabric) = match from_log {
        Some((version, fabric)) => (Some(version), fabric || fabric_api.is_some()),
        None => (fabric_api.clone(), fabric_api.is_some()),
    };
    let lower: Vec<String> = jars.iter().map(|j| j.to_lowercase()).collect();
    let supported = fabric && minecraft.as_deref().and_then(supported).is_some();
    Profile {
        running: running.is_some_and(|r| same_dir(r, &dir)),
        bridge: lower.iter().any(|j| j.starts_with("nova-bridge")),
        baritone: lower.iter().any(|j| j.starts_with("baritone")),
        name,
        launcher,
        dir: dir.display().to_string(),
        minecraft,
        fabric,
        supported,
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    norm(a) == norm(b)
}

/// The folder of the Minecraft that is running now (its `--gameDir`).
pub fn running_game_dir() -> Option<PathBuf> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut sys) = System::new() else { return None };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always));
    for process in sys.processes().values() {
        let name = process.name().to_string_lossy().to_lowercase();
        if !(name.starts_with("javaw") || name.starts_with("java")) {
            continue;
        }
        let args: Vec<String> = process.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        if let Some(i) = args.iter().position(|a| a == "--gameDir") {
            if let Some(dir) = args.get(i + 1) {
                return Some(PathBuf::from(dir));
            }
        }
    }
    None
}

pub fn profiles() -> Vec<Profile> {
    let running = running_game_dir();
    let mut list: Vec<Profile> = candidates().into_iter().map(|(launcher, name, dir)| describe(launcher, name, dir, running.as_deref())).collect();
    if let Some(dir) = &running {
        if !list.iter().any(|p| p.running) {
            let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Minecraft".into());
            list.push(describe("Unbekannt".into(), name, dir.clone(), running.as_deref()));
        }
    }
    // The running one first, then supported ones.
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
    candidates()
        .into_iter()
        .map(|(_, _, dir)| dir.join("options.txt"))
        .filter(|f| f.is_file())
        .max_by_key(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
}

// ---------------------------------------------------------------------------
// Install

/// Puts NOVA's bridge and the matching Baritone into the profile's mods folder.
pub async fn install(dir: &Path) -> Result<String, String> {
    let profile = describe(String::new(), String::new(), dir.to_path_buf(), None);
    if !profile.fabric {
        return Err("Dieses Profil nutzt kein Fabric. NOVA Bridge und Baritone brauchen Fabric (in der Modrinth App: Profil mit Fabric anlegen).".into());
    }
    let version = profile.minecraft.clone().ok_or("NOVA weiß nicht, welche Minecraft-Version dieses Profil hat. Starte es einmal und versuch es dann noch mal.")?;
    let target = supported(&version).ok_or_else(|| format!("Minecraft {version} unterstützt NOVA Bridge noch nicht (bisher: {}).", BRIDGES.iter().map(|s| s.minecraft).collect::<Vec<_>>().join(", ")))?;
    let mods_dir = dir.join("mods");
    std::fs::create_dir_all(&mods_dir).map_err(|e| format!("Der Mods-Ordner ließ sich nicht anlegen: {e}"))?;

    // Old bridges out, this one in.
    for name in mods(dir) {
        if name.to_lowercase().starts_with("nova-bridge") && name != target.bridge_file {
            let _ = std::fs::remove_file(mods_dir.join(&name));
        }
    }
    std::fs::write(mods_dir.join(target.bridge_file), target.bridge).map_err(|e| format!("NOVA Bridge ließ sich nicht kopieren: {e}"))?;

    let mut said = vec![format!("NOVA Bridge für Minecraft {version} installiert")];
    if profile.baritone {
        said.push("Baritone war schon da".into());
    } else {
        let url = baritone_url(target.baritone);
        let response = crate::http::client().get(&url).send().await.map_err(|e| format!("Baritone ließ sich nicht laden: {}", crate::http::describe(e)))?;
        if !response.status().is_success() {
            return Err(format!("GitHub hat Baritone nicht geliefert ({}).", response.status()));
        }
        let bytes = crate::http::read_limited(response, 32 * 1024 * 1024).await?;
        let digest = hex(&<sha2::Sha256 as sha2::Digest>::digest(&bytes));
        if digest != target.baritone_sha256 {
            return Err("Die geladene Baritone-Datei stimmt nicht mit der geprüften Version überein. Nichts installiert.".into());
        }
        std::fs::write(mods_dir.join(format!("baritone-api-fabric-{}.jar", target.baritone)), &bytes).map_err(|e| format!("Baritone ließ sich nicht speichern: {e}"))?;
        said.push(format!("Baritone {} von GitHub geladen und geprüft", target.baritone));
    }
    if running_game_dir().is_some_and(|r| same_dir(&r, dir)) {
        said.push("Starte Minecraft neu, damit beides geladen wird".into());
    }
    Ok(said.join(". ") + ".")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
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

/// The bridge of the Minecraft that runs now.
pub fn connect() -> Result<Connection, String> {
    let dir = running_game_dir().ok_or("Minecraft läuft gerade nicht.")?;
    connection_in(&dir)
}

/// One request: a JSON line out, a JSON line back.
pub fn call(connection: &Connection, cmd: &str, args: Value) -> Result<Value, String> {
    let address = SocketAddr::from(([127, 0, 0, 1], connection.port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).map_err(|_| "NOVA Bridge antwortet nicht. Ist Minecraft geöffnet und die Bridge installiert? Nach dem Installieren Minecraft neu starten.".to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(12))).ok();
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
        if state["paused"].as_bool() == Some(true) { " The game is paused (pause menu)." } else { "" },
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
            assert!(s.bridge_file.contains(s.minecraft));
            assert_eq!(s.baritone_sha256.len(), 64);
        }
        assert!(supported("1.21.11").is_some() && supported("1.20.1").is_none());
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
        for profile in profiles() {
            eprintln!("{profile:?}");
        }
        eprintln!("options: {:?}", options_file());
        assert!(!profiles().is_empty());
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
