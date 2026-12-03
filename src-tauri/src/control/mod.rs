//! NOVA PC Control (1.13): showing where to click, clicking and typing for the user,
//! and playing Minecraft on request. The agent's tools (`agent/tools.rs`: show_on_screen,
//! mouse, game_control) call into here; this module keeps the rules in one place:
//!
//! - Nothing happens unnoticed: while NOVA has the mouse and keyboard, a banner over the
//!   screen says so, the pointer glides visibly, and the marker shows where it clicks.
//! - The user can always take back control: moving the mouse, clicking or pressing a key
//!   stops NOVA at once and cancels the request (`input`), and so does "Stopp".
//! - Control ends with the request: keys are let go, markers and banner disappear.
//! - Clicks need the user's OK like every other change (agent approval modes); games
//!   only after the user allowed game control in Settings → Steuerung, only Minecraft,
//!   and only for a limited time per request.

pub mod bridge;
pub mod hud;
pub mod input;
pub mod minecraft;
pub mod overlay;

use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager, Runtime};

use crate::agent::pc;
use crate::storage::Database;
use overlay::{Mark, MarkKind};

const PREFS_KEY: &str = "nova.control";
/// What the user sees while Baritone plays for them.
const BOT_BANNER: &str = "NOVA spielt mit Baritone · umschauen geht, WASD, Leertaste, Esc oder Klick stoppt";
/// What the user sees while NOVA has mouse and keyboard.
const BANNER: &str = "NOVA steuert Maus und Tastatur · Maus bewegen oder eine Taste drücken stoppt sofort";
/// The zoomed check of a marker: this many screen pixels around it.
const ZOOM: i32 = 320;
/// How long a "click here" marker waits for the user at most.
pub const MAX_WAIT_SECONDS: u64 = 300;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ControlPrefs {
    /// NOVA may play Minecraft for the user (off until they turn it on).
    pub games: bool,
    /// How long one request may control a game.
    pub game_minutes: u32,
    /// Servers where NOVA may move the player with Baritone (singleplayer always).
    pub allowed_servers: Vec<String>,
    /// NOVA keeps its bridge and Baritone in every Fabric profile by itself (1.13.2).
    pub auto_setup: bool,
    /// Mods folders of clients NOVA can't find by itself (Lunar, NoRisk, Feather).
    pub custom_folders: Vec<bridge::CustomFolder>,
}

impl Default for ControlPrefs {
    fn default() -> Self {
        ControlPrefs { games: false, game_minutes: 10, allowed_servers: Vec::new(), auto_setup: true, custom_folders: Vec::new() }
    }
}

/// What NOVA remembers about Minecraft folders: games it saw running (their folders) and the
/// Baritone jars it put somewhere (only those it may take out again).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
struct MinecraftMemory {
    seen: Vec<String>,
    placed: Vec<String>,
}

const MEMORY_KEY: &str = "nova.control.minecraft";

fn memory<R: Runtime>(app: &AppHandle<R>) -> MinecraftMemory {
    app.try_state::<Database>()
        .and_then(|db| db.with(|c| crate::storage::kv_get(c, MEMORY_KEY)).ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_memory<R: Runtime>(app: &AppHandle<R>, memory: &MinecraftMemory) {
    if let (Ok(raw), Some(db)) = (serde_json::to_string(memory), app.try_state::<Database>()) {
        let _ = db.with(|c| crate::storage::kv_set(c, MEMORY_KEY, &raw));
    }
}

fn seen_dirs(memory: &MinecraftMemory) -> Vec<std::path::PathBuf> {
    memory.seen.iter().map(std::path::PathBuf::from).collect()
}

fn known_profiles<R: Runtime>(app: &AppHandle<R>) -> Vec<bridge::Profile> {
    bridge::profiles(&seen_dirs(&memory(app)), &prefs(app).custom_folders)
}

/// Where NOVA keeps the Baritone jars it downloaded (so the next profile needs no download).
fn baritone_cache<R: Runtime>(app: &AppHandle<R>) -> std::path::PathBuf {
    app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir()).join("minecraft")
}

/// Sets one profile up and remembers what NOVA placed or took away.
async fn set_up_profile<R: Runtime>(app: &AppHandle<R>, profile: &bridge::Profile) -> Result<bridge::Setup, String> {
    let ours: Vec<std::path::PathBuf> = memory(app).placed.iter().map(std::path::PathBuf::from).collect();
    let setup = bridge::set_up(profile, &ours, &baritone_cache(app)).await?;
    if !setup.placed.is_empty() || !setup.removed.is_empty() {
        let mut memory = memory(app);
        memory.placed.retain(|p| !setup.removed.iter().any(|r| r.display().to_string() == *p));
        for placed in &setup.placed {
            let placed = placed.display().to_string();
            if !memory.placed.contains(&placed) {
                memory.placed.push(placed);
            }
        }
        save_memory(app, &memory);
    }
    Ok(setup)
}

/// One round of keeping things set up: games running now are remembered (any launcher), and
/// every profile with its own folder gets NOVA Bridge and Baritone for its version.
async fn keep_set_up<R: Runtime>(app: &AppHandle<R>) {
    let prefs = prefs(app);
    if !prefs.games || !prefs.auto_setup {
        return;
    }
    let running = tauri::async_runtime::spawn_blocking(bridge::running_game_dirs).await.unwrap_or_default();
    let mut memory = memory(app);
    let mut changed = false;
    for dir in running {
        let dir = dir.display().to_string();
        if !memory.seen.iter().any(|s| s.eq_ignore_ascii_case(&dir)) {
            memory.seen.push(dir);
            changed = true;
        }
    }
    if memory.seen.len() > 40 {
        let drop = memory.seen.len() - 40;
        memory.seen.drain(..drop);
    }
    if changed {
        save_memory(app, &memory);
    }
    let profiles = {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || known_profiles(&app)).await.unwrap_or_default()
    };
    for profile in profiles.iter().filter(|p| p.automatic) {
        match set_up_profile(app, profile).await {
            Ok(setup) if !setup.said.is_empty() => {
                let later = if profile.running { " Ab dem nächsten Start von Minecraft dabei." } else { "" };
                crate::assistant::notify(app, "NOVA Bridge", &format!("{}.{later}", setup.said.join(". ")));
            }
            Ok(_) => {}
            Err(error) => eprintln!("[NOVA] Minecraft setup of {}: {error}", profile.name),
        }
    }
}

fn save_prefs<R: Runtime>(app: &AppHandle<R>, next: &ControlPrefs) -> Result<(), String> {
    let raw = serde_json::to_string(next).map_err(|e| e.to_string())?;
    app.state::<Database>().with(|c| crate::storage::kv_set(c, PREFS_KEY, &raw))
}

pub fn prefs<R: Runtime>(app: &AppHandle<R>) -> ControlPrefs {
    app.try_state::<Database>()
        .and_then(|db| db.with(|c| crate::storage::kv_get(c, PREFS_KEY)).ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// A Baritone job was started in this request (stopped when the request ends).
static BRIDGE_JOB: Mutex<bool> = Mutex::new(false);
/// NOVA worked with the game in this request (it lets Minecraft pause on focus loss again after).
static BRIDGE_TOUCHED: Mutex<bool> = Mutex::new(false);

/// When the current request started controlling a game.
static GAME_SINCE: Mutex<Option<Instant>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Wires "the user took back control" to cancelling NOVA's request. Called once at start.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    input::on_user_takes_over(move || {
        crate::agent::cancel_run(&handle);
        overlay::clear(&handle);
    });
    // Minecraft profiles stay set up by themselves: soon after start, then twice a minute.
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        loop {
            keep_set_up(&app).await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

/// A new request: nothing from the last one is still stopping it.
pub fn turn_started() {
    input::reset();
}

/// The request is over: control goes back to the user.
pub fn turn_ended<R: Runtime>(app: &AppHandle<R>) {
    // Baritone never goes on alone after NOVA's request ended, and Minecraft pauses on focus loss again.
    let job = std::mem::take(&mut *lock(&BRIDGE_JOB));
    let touched = std::mem::take(&mut *lock(&BRIDGE_TOUCHED));
    if job || touched {
        std::thread::spawn(move || {
            if let Ok(connection) = bridge::connect() {
                if job {
                    let _ = bridge::call(&connection, "stop", serde_json::json!({}));
                }
                let _ = bridge::call(&connection, "release", serde_json::json!({}));
            }
        });
    }
    input::release_all();
    input::end_takeover();
    *lock(&GAME_SINCE) = None;
    hud::answer_keys(app, false);
    hud::done(app);
    overlay::clear(app);
}

/// "Stopp" in the panel or by voice.
pub fn stop<R: Runtime>(app: &AppHandle<R>) {
    input::stop("Stopped by the user. Don't go on unless they ask again.");
    input::end_takeover();
    overlay::clear(app);
}

fn take_over<R: Runtime>(app: &AppHandle<R>) {
    if !input::in_takeover() {
        input::begin_takeover();
    }
    overlay::banner(app, Some(BANNER.into()));
}

/// NOVA asks the user something (a confirmation card): mouse and keyboard are theirs
/// while they answer. The next mouse or game action takes over again.
pub fn pause_takeover<R: Runtime>(app: &AppHandle<R>) {
    if input::in_takeover() {
        input::end_takeover();
        overlay::banner(app, None);
    }
}

/// A spot on the screen a tool means, in screen pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
    pub radius: i32,
    /// For the user: what is there ("“Speichern” (button) in Paint").
    pub what: String,
}

/// From x/y in the last screenshot, or an element of a window (exact, via UI Automation).
pub fn resolve(input: &Value, x_key: &str, y_key: &str) -> Result<Point, String> {
    if let Some(element) = input["element"].as_str().map(str::trim).filter(|e| !e.is_empty()) {
        let window = input["window"].as_str().ok_or("With element, also give window (from list_windows)")?;
        let target = pc::pick_window(&pc::windows(), window)?;
        let kind = input["kind"].as_str().map(str::to_string);
        let index = input["index"].as_u64().unwrap_or(0) as usize;
        let (kind, name, left, top, width, height) = crate::shell::with_com(false, || pc::element_bounds(&target, element, kind.as_deref(), index))?;
        let radius = (width.max(height) / 2 + 10).clamp(16, 140);
        return Ok(Point { x: left + width / 2, y: top + height / 2, radius, what: format!("“{name}” ({kind}) in {}", target.label) });
    }
    let (Some(x), Some(y)) = (input[x_key].as_f64(), input[y_key].as_f64()) else {
        return Err(format!("Give {x_key} and {y_key} (pixels in your last screenshot) or element and window"));
    };
    let geometry = crate::capture::last_geometry().ok_or("Take a screenshot with look_at_screen first: x and y are pixels in it.")?;
    let (sx, sy) = geometry.to_screen(x, y).ok_or_else(|| format!("({x:.0}, {y:.0}) is outside your last screenshot ({}×{} px)", geometry.image_width, geometry.image_height))?;
    let radius = (input["radius"].as_f64().unwrap_or(26.0).clamp(10.0, 160.0) * geometry.scale()).round() as i32;
    Ok(Point { x: sx, y: sy, radius, what: format!("({x:.0}, {y:.0}) in the last screenshot") })
}

/// The window under a point may take NOVA's clicks: not the Registry Editor or Windows'
/// management consoles, not a game with anti-cheat, not NOVA itself. Terminals since 1.13.4,
/// but no right or middle click there: that pastes the clipboard and runs it, unseen.
pub fn may_click(point: &Point, action: MouseAction) -> Result<String, String> {
    let Some((hwnd, pid)) = input::window_at(point.x, point.y) else { return Ok("the screen".into()) };
    if pid == std::process::id() {
        return Err("That spot is NOVA's own window. NOVA doesn't click itself; the user does that.".into());
    }
    let windows = pc::windows();
    let Some(info) = windows.iter().find(|w| w.hwnd == hwnd) else { return Ok("the desktop".into()) };
    let label = format!("{} ({})", info.title, info.process);
    if !pc::accepts_input(&label) {
        return Err(format!("NOVA doesn't click into {label}: that changes Windows itself."));
    }
    if pc::is_terminal(&label) && matches!(action, MouseAction::RightClick | MouseAction::MiddleClick) {
        return Err(format!("NOVA doesn't right- or middle-click into {label}: in a terminal that pastes the clipboard and runs it. Type the command with send_input instead."));
    }
    if pc::is_guarded_game(&label) {
        return Err(format!("NOVA doesn't use the mouse in {label}: anti-cheat can treat that as cheating and ban the account."));
    }
    Ok(label)
}

/// Shows where NOVA will click while the user decides (cleared when the request ends).
pub fn preview<R: Runtime>(app: &AppHandle<R>, point: &Point, label: &str) {
    overlay::show_mark(app, Mark { x: point.x, y: point.y, radius: point.radius, label: Some(label.to_string()), step: None, kind: MarkKind::Click, anchor: overlay::anchor_at(point.x, point.y) }, false);
}

/// Draws a ring and a crosshair into an RGBA picture.
pub fn draw_marker(rgba: &mut [u8], width: i32, height: i32, cx: i32, cy: i32, radius: i32) {
    let mut put = |x: i32, y: i32| {
        if x >= 0 && y >= 0 && x < width && y < height {
            let i = ((y * width + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[255, 40, 70, 255]);
        }
    };
    let r = radius.max(4) as f64;
    for step in 0..(r * 8.0) as i32 {
        let a = step as f64 / (r * 8.0) * std::f64::consts::TAU;
        for t in [-1.0, 0.0, 1.0] {
            put(cx + ((r + t) * a.cos()).round() as i32, cy + ((r + t) * a.sin()).round() as i32);
        }
    }
    for d in -6..=6 {
        put(cx + d, cy);
        put(cx, cy + d);
    }
}

/// A close-up of the marked spot (as on screen, with the marker drawn in), so the model
/// can check it points at the right thing before the user relies on it.
pub fn zoom(point: &Point) -> Result<String, String> {
    let (left, top) = (point.x - ZOOM / 2, point.y - ZOOM / 2);
    let mut rgba = crate::capture::grab(left, top, ZOOM, ZOOM)?;
    draw_marker(&mut rgba, ZOOM, ZOOM, ZOOM / 2, ZOOM / 2, point.radius.min(ZOOM / 2 - 4));
    let png = crate::shell::encode_png(ZOOM as u32, ZOOM as u32, &rgba)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(png))
}

/// What a tool hands back: text for the model and maybe a picture.
pub struct Done {
    pub text: String,
    pub image: Option<String>,
}

/// Visual guidance: marks the spot and, with `wait`, waits for the user's own click there.
pub fn guide<R: Runtime>(app: &AppHandle<R>, point: &Point, label: &str, step: Option<&str>, wait: bool, timeout: Duration) -> Result<Done, String> {
    // Here the user is the one who clicks: that is no taking back of control.
    pause_takeover(app);
    let anchor = overlay::anchor_at(point.x, point.y);
    overlay::show_mark(app, Mark { x: point.x, y: point.y, radius: point.radius, label: Some(label.to_string()), step: step.map(str::to_string), kind: MarkKind::Guide, anchor }, false);
    if !wait {
        return Ok(Done {
            text: format!("Marker shown at {} with the label “{label}”. The attached close-up shows the marked spot (red ring): if it isn't on the right thing, call show_on_screen again with corrected x/y. When it is right, call it with wait: true to wait for the user's click.", point.what),
            image: zoom(point).ok(),
        });
    }
    let waited = input::wait_for_click(point.x, point.y, point.radius + point.radius / 3 + 8, timeout);
    overlay::clear_marks(app);
    Ok(Done {
        text: match waited {
            input::Waited::Clicked => "The user clicked the marked spot. Look at the screen again before marking the next step.".into(),
            input::Waited::Escaped => "The user pressed Esc: they don't want this step now. Stop guiding unless they ask again.".into(),
            input::Waited::TimedOut => format!("The user didn't click the marked spot within {} seconds. The marker is gone; ask whether they need help with it.", timeout.as_secs()),
            input::Waited::Stopped => "Stopped by the user.".into(),
        },
        image: None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseAction {
    Click,
    DoubleClick,
    RightClick,
    MiddleClick,
    Move,
    Drag,
    Scroll,
}

impl MouseAction {
    pub fn parse(name: &str) -> Option<MouseAction> {
        Some(match name {
            "click" => MouseAction::Click,
            "double_click" => MouseAction::DoubleClick,
            "right_click" => MouseAction::RightClick,
            "middle_click" => MouseAction::MiddleClick,
            "move" => MouseAction::Move,
            "drag" => MouseAction::Drag,
            "scroll" => MouseAction::Scroll,
            _ => return None,
        })
    }

    pub fn verb(self) -> &'static str {
        match self {
            MouseAction::Click => "Click",
            MouseAction::DoubleClick => "Double-click",
            MouseAction::RightClick => "Right-click",
            MouseAction::MiddleClick => "Middle-click",
            MouseAction::Move => "Move the mouse to",
            MouseAction::Drag => "Drag",
            MouseAction::Scroll => "Scroll at",
        }
    }
}

/// Clicks, drags or scrolls for the user, visibly.
pub fn mouse<R: Runtime>(app: &AppHandle<R>, action: MouseAction, point: &Point, to: Option<&Point>, amount: i32) -> Result<Done, String> {
    may_click(point, action)?;
    if let Some(to) = to {
        may_click(to, action)?;
    }
    take_over(app);
    overlay::show_mark(app, Mark { x: point.x, y: point.y, radius: point.radius, label: None, step: None, kind: MarkKind::Click, anchor: None }, false);
    let result = match action {
        MouseAction::Click => input::click(point.x, point.y, input::Button::Left, 1),
        MouseAction::DoubleClick => input::click(point.x, point.y, input::Button::Left, 2),
        MouseAction::RightClick => input::click(point.x, point.y, input::Button::Right, 1),
        MouseAction::MiddleClick => input::click(point.x, point.y, input::Button::Middle, 1),
        MouseAction::Move => input::move_to(point.x, point.y, Duration::from_millis(300)),
        MouseAction::Drag => match to {
            Some(to) => input::drag((point.x, point.y), (to.x, to.y)),
            None => Err("drag needs to_x and to_y (or to_element)".into()),
        },
        MouseAction::Scroll => input::scroll(point.x, point.y, amount.clamp(-30, 30), false),
    };
    overlay::clear_marks(app);
    result?;
    // The app reacts before the model looks again.
    std::thread::sleep(Duration::from_millis(250));
    let done = match action {
        MouseAction::Drag => format!("Dragged from {} to {}.", point.what, to.map_or("?", |t| t.what.as_str())),
        MouseAction::Scroll => format!("Scrolled {} notch(es) {} at {}.", amount.abs(), if amount >= 0 { "up" } else { "down" }, point.what),
        other => format!("{} done at {}.", other.verb(), point.what),
    };
    Ok(Done { text: format!("{done} Use look_at_screen to see what happened before the next step."), image: None })
}

/// Plays Minecraft: runs the steps, then (by default) returns a fresh picture of the game.
pub fn game<R: Runtime>(app: &AppHandle<R>, steps: &[minecraft::Step], want_view: bool) -> Result<Done, String> {
    let prefs = prefs(app);
    if !prefs.games {
        return Err("Game control is off. The user can allow it under Settings → Steuerung → Spiele steuern. Tell them that.".into());
    }
    let started = *lock(&GAME_SINCE).get_or_insert_with(Instant::now);
    let limit = Duration::from_secs(prefs.game_minutes.clamp(1, 60) as u64 * 60);
    if started.elapsed() > limit {
        return Err(format!("NOVA has controlled the game for {} minutes in this request, the limit the user set. Stop and say what you managed; they can ask again to go on.", prefs.game_minutes));
    }
    let (hwnd, title, front) = minecraft::find_window()?;
    if !front && !steps.is_empty() {
        let info = pc::windows().into_iter().find(|w| w.hwnd == hwnd).ok_or("Minecraft was closed")?;
        pc::window_action(&pc::Target { hwnd, pid: info.pid, label: format!("{title} (javaw)") }, pc::WindowVerb::Focus)?;
        std::thread::sleep(Duration::from_millis(300));
    }
    let options = minecraft::load_options();
    let mut text = String::new();
    if !steps.is_empty() {
        take_over(app);
        let outcome = minecraft::run(steps, &options, hwnd);
        // Nothing keeps walking or mining after the step.
        input::release_all();
        match outcome {
            Ok(done) => text.push_str(&format!("Done: {}.", done.join(", "))),
            Err(error) if input::stopped() => return Err(error),
            Err(error) => text.push_str(&format!("Stopped early: {error}")),
        }
    }
    let notes = minecraft::bindings_summary(&options);
    if !notes.is_empty() {
        text.push_str(&format!(" Note: {notes}."));
    }
    let image = if want_view {
        std::thread::sleep(Duration::from_millis(150));
        let shot = minecraft::view(app, hwnd)?;
        text.push_str(&format!(" Game picture attached ({}×{} px; aim takes x and y in it; the crosshair is the center).", shot.width, shot.height));
        Some(shot.png_base64)
    } else {
        None
    };
    let left = limit.saturating_sub(started.elapsed()).as_secs() / 60;
    text.push_str(&format!(" About {left} min of game control left in this request."));
    Ok(Done { text: text.trim().to_string(), image })
}

// ---------------------------------------------------------------------------
// Minecraft with NOVA Bridge and Baritone (1.13.1)

/// What the `minecraft` tool asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum McTask {
    Status,
    FindTrees { radius: i64 },
    ChopTrees { radius: i64, max_trees: i64 },
    Mine { blocks: Vec<String>, count: i64 },
    Goto { x: i64, y: Option<i64>, z: i64 },
    Follow { player: String },
    Farm { radius: i64 },
    /// Crafts an item (and the planks and sticks it needs) from the inventory.
    Craft { item: String, count: i64 },
    /// Keep watching a job that is still running.
    Wait,
    Stop,
}

/// How long one tool call watches a Baritone job before it reports back (the job goes on).
const WATCH_PER_CALL: Duration = Duration::from_secs(4 * 60);

fn require_allowed<R: Runtime>(app: &AppHandle<R>, state: &Value) -> Result<(), String> {
    if state["inWorld"].as_bool() != Some(true) {
        return Err("The player isn't in a Minecraft world right now.".into());
    }
    let server = state["server"].as_str().unwrap_or("unknown");
    if server_allowed(&prefs(app), server) {
        Ok(())
    } else {
        Err(format!("NOVA doesn't move the player with Baritone on the server “{server}”: on other people's servers bots are usually forbidden and anti-cheat bans for them. Ask the user whether this is their own server or one where bots are allowed; only if they clearly say so, they allow it under Settings → Steuerung → Minecraft. Reading (status, find_trees) works anyway."))
    }
}

/// Minecraft in front, without the pause menu, so Baritone can move.
/// Closes the pause menu and keeps Minecraft running while NOVA works with it, also when the
/// user looks at another window (Baritone doesn't need Minecraft in front, so NOVA never pulls it there).
fn focus_game(connection: &bridge::Connection) {
    *lock(&BRIDGE_TOUCHED) = true;
    let _ = bridge::call(connection, "resume", serde_json::json!({}));
}

/// A bot plays for the user: they may look around; walking keys, Esc or a click stop it.
fn take_over_relaxed<R: Runtime>(app: &AppHandle<R>) {
    input::begin_relaxed_takeover();
    overlay::banner(app, Some(BOT_BANNER.into()));
}

fn stop_job(connection: &bridge::Connection) {
    let _ = bridge::call(connection, "stop", serde_json::json!({}));
    *lock(&BRIDGE_JOB) = false;
}

/// "12 of 40 collected" for jobs that count something.
fn progress(job: &Value) -> String {
    if job["target"].as_i64().unwrap_or(0) > 0 {
        format!("{} of {} collected", job["collected"], job["target"])
    } else {
        String::new()
    }
}

/// Watches the running job until it is done, the user takes over, the player gets hurt,
/// or the time is up; then says what happened.
fn watch_job(connection: &bridge::Connection, started: Instant, limit: Duration) -> Result<String, String> {
    let until = Instant::now() + WATCH_PER_CALL;
    let first = bridge::call(connection, "state", serde_json::json!({}))?;
    let start_health = first["health"].as_f64().unwrap_or(20.0);
    let mut resumed_at = Instant::now();
    loop {
        if input::pause(Duration::from_millis(1000)).is_err() {
            stop_job(connection);
            return Err(input::check().err().unwrap_or_else(|| "Stopped.".into()));
        }
        let state = bridge::call(connection, "state", serde_json::json!({})).map_err(|e| format!("Lost NOVA Bridge: {e}"))?;
        let job = &state["job"];
        let health = state["health"].as_f64().unwrap_or(20.0);
        if state["dead"].as_bool() == Some(true) || health <= 6.0 || start_health - health >= 8.0 {
            stop_job(connection);
            return Ok(format!("Stopped for safety: health is {health:.0}/20 (was {start_health:.0}). {}. Tell the user and ask before going on.", progress(job)));
        }
        if state["paused"].as_bool() == Some(true) && resumed_at.elapsed() > Duration::from_secs(5) {
            focus_game(connection);
            resumed_at = Instant::now();
        }
        let running = job["running"].as_bool().unwrap_or(false);
        if !running && job["seconds"].as_i64().unwrap_or(0) >= 2 {
            *lock(&BRIDGE_JOB) = false;
            let p = progress(job);
            return Ok(format!("Baritone is done after {} s.{} {}", job["seconds"], if p.is_empty() { String::new() } else { format!(" {p}.") }, bridge::describe_state(&state)));
        }
        if started.elapsed() > limit {
            stop_job(connection);
            return Ok(format!("Stopped at the time limit the user set ({} min). {}. Say how far it got.", limit.as_secs() / 60, progress(job)));
        }
        if Instant::now() > until {
            let p = progress(job);
            return Ok(format!("Still running ({} s so far{}). Call minecraft with wait to keep watching, or stop.", job["seconds"], if p.is_empty() { String::new() } else { format!(", {p}") }));
        }
    }
}

/// The `minecraft` tool: reads the game and gives Baritone its jobs through NOVA Bridge.
pub fn minecraft_task<R: Runtime>(app: &AppHandle<R>, task: &McTask) -> Result<String, String> {
    let prefs = prefs(app);
    if !prefs.games {
        return Err("Game control is off. The user can allow it under Settings → Steuerung → Spiele steuern. Tell them that.".into());
    }
    let connection = bridge::connect()?;
    if *task == McTask::Stop {
        bridge::call(&connection, "stop", serde_json::json!({}))?;
        *lock(&BRIDGE_JOB) = false;
        return Ok("Baritone stopped.".into());
    }
    let state = bridge::call(&connection, "state", serde_json::json!({}))?;
    match task {
        McTask::Status => return Ok(bridge::describe_state(&state)),
        McTask::Craft { item, count } => {
            focus_game(&connection);
            hud::say(app, &format!("Crafte {count} × {}", item.trim_start_matches("minecraft:")), false);
            let answer = bridge::call_slow(&connection, "craft", serde_json::json!({ "item": item, "count": count }));
            let made = |value: &Value| value["made"].as_object().map(|m| m.iter().map(|(k, v)| format!("{v} {}", k.trim_start_matches("minecraft:"))).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            return match answer {
                Ok(value) => {
                    let text = format!("Crafted: {}.", made(&value));
                    hud::say(app, &text, false);
                    Ok(text)
                }
                Err(error) => Err(format!("Crafting {item} stopped: {error}")),
            };
        }
        McTask::FindTrees { radius } => {
            let scan = bridge::call(&connection, "scan", serde_json::json!({ "radius": radius }))?;
            return Ok(bridge::describe_scan(&scan));
        }
        _ => {}
    }
    require_allowed(app, &state)?;
    if state["baritone"]["installed"].as_bool() != Some(true) {
        return Err("Baritone isn't installed in this Minecraft profile. The user can install it with NOVA Bridge under Settings → Steuerung (then restart Minecraft).".into());
    }
    let started = *lock(&GAME_SINCE).get_or_insert_with(Instant::now);
    let limit = Duration::from_secs(prefs.game_minutes.clamp(1, 60) as u64 * 60);
    if started.elapsed() > limit {
        return Err(format!("NOVA has controlled the game for {} minutes in this request, the limit the user set. Say how far it got; they can ask again to go on.", prefs.game_minutes));
    }
    focus_game(&connection);
    let begun = match task {
        McTask::ChopTrees { radius, max_trees } => {
            let answer = bridge::call(&connection, "chop", serde_json::json!({ "radius": radius, "maxTrees": max_trees }))?;
            let ids = answer["ids"].as_array().map(|i| i.iter().filter_map(Value::as_str).map(|s| s.trim_start_matches("minecraft:")).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            format!("Felling {} tree(s) with {} logs ({ids}).", answer["trees"], answer["logs"])
        }
        McTask::Mine { blocks, count } => {
            bridge::call(&connection, "mine", serde_json::json!({ "blocks": blocks, "count": count }))?;
            format!("Mining {count} of {}.", blocks.join(", "))
        }
        McTask::Goto { x, y, z } => {
            bridge::call(&connection, "goto", serde_json::json!({ "x": x, "y": y, "z": z }))?;
            format!("Going to x {x}{} z {z}.", y.map(|y| format!(" y {y}")).unwrap_or_default())
        }
        McTask::Follow { player } => {
            bridge::call(&connection, "follow", serde_json::json!({ "player": player }))?;
            format!("Following {player}.")
        }
        McTask::Farm { radius } => {
            bridge::call(&connection, "farm", serde_json::json!({ "radius": radius }))?;
            format!("Farming within {radius} blocks.")
        }
        McTask::Wait => {
            if state["job"].is_null() {
                return Ok(format!("No job is running. {}", bridge::describe_state(&state)));
            }
            "Watching the running job.".to_string()
        }
        McTask::Status | McTask::FindTrees { .. } | McTask::Craft { .. } | McTask::Stop => unreachable!("handled above"),
    };
    *lock(&BRIDGE_JOB) = true;
    take_over_relaxed(app);
    hud::say(app, &begun, false);
    let watched = watch_job(&connection, started, limit)?;
    Ok(format!("{begun} {watched}"))
}

// ---------------------------------------------------------------------------
// Commands (Settings → Steuerung)

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MinecraftInfo {
    /// options.txt was found.
    pub installed: bool,
    pub running: bool,
    pub sensitivity: f64,
    pub fov: f64,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlView {
    pub prefs: ControlPrefs,
    pub minecraft: MinecraftInfo,
    pub in_control: bool,
    /// Minecraft folders NOVA found, the running one first.
    pub profiles: Vec<bridge::Profile>,
    /// The bridge of the running game answers, and where it plays.
    pub bridge: Option<BridgeInfo>,
    /// "1.20.1 bis 1.21.11"
    pub supported_versions: String,
    /// Every Minecraft version NOVA Bridge supports, newest first.
    pub supported_list: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeInfo {
    pub connected: bool,
    pub in_world: bool,
    pub server: Option<String>,
    pub baritone: bool,
    pub allowed: bool,
    pub error: Option<String>,
}

fn bridge_info(prefs: &ControlPrefs) -> Option<BridgeInfo> {
    if bridge::registered().is_empty() && bridge::running_game_dir().is_none() {
        return None;
    }
    Some(match bridge::connect().and_then(|c| bridge::call(&c, "state", serde_json::json!({}))) {
        Ok(state) => {
            let server = state["server"].as_str().map(str::to_string);
            BridgeInfo {
                connected: true,
                in_world: state["inWorld"].as_bool() == Some(true),
                allowed: server.as_deref().is_some_and(|s| server_allowed(prefs, s)),
                server,
                baritone: state["baritone"]["installed"].as_bool() == Some(true),
                error: None,
            }
        }
        Err(error) => BridgeInfo { connected: false, in_world: false, server: None, baritone: false, allowed: false, error: Some(error) },
    })
}

/// Singleplayer always; servers only when the user allowed them.
pub fn server_allowed(prefs: &ControlPrefs, server: &str) -> bool {
    server == "singleplayer" || prefs.allowed_servers.iter().any(|s| s.eq_ignore_ascii_case(server.trim()))
}

fn view<R: Runtime>(app: &AppHandle<R>) -> ControlView {
    let options = minecraft::load_options();
    ControlView {
        prefs: prefs(app),
        minecraft: MinecraftInfo {
            installed: options.from_file,
            running: minecraft::find_window().is_ok(),
            sensitivity: options.sensitivity,
            fov: options.fov,
            notes: minecraft::bindings_summary(&options),
        },
        in_control: input::in_takeover(),
        bridge: bridge_info(&prefs(app)),
        profiles: known_profiles(app),
        supported_versions: bridge::supported_range(),
        supported_list: bridge::BRIDGES.iter().rev().flat_map(|b| b.minecraft.iter().rev().map(|v| v.to_string())).collect(),
    }
}

#[tauri::command]
pub async fn control_status<R: Runtime>(app: AppHandle<R>) -> Result<ControlView, String> {
    tauri::async_runtime::spawn_blocking(move || view(&app)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn control_configure<R: Runtime>(app: AppHandle<R>, games: Option<bool>, game_minutes: Option<u32>, auto_setup: Option<bool>) -> Result<ControlView, String> {
    let mut next = prefs(&app);
    if let Some(auto_setup) = auto_setup {
        next.auto_setup = auto_setup;
    }
    if let Some(games) = games {
        next.games = games;
    }
    if let Some(minutes) = game_minutes {
        next.game_minutes = minutes.clamp(1, 60);
    }
    save_prefs(&app, &next)?;
    if next.games && next.auto_setup {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { keep_set_up(&app).await });
    }
    if !next.games {
        input::release_all();
    }
    tauri::async_runtime::spawn_blocking(move || view(&app)).await.map_err(|e| e.to_string())
}

/// Installs NOVA Bridge and Baritone into one of the profiles NOVA found (only those).
#[tauri::command]
pub async fn minecraft_install<R: Runtime>(app: AppHandle<R>, dir: String) -> Result<String, String> {
    let known = {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || known_profiles(&app)).await.map_err(|e| e.to_string())?
    };
    // SECURITY: the page names a profile; NOVA writes only into folders it found itself.
    let profile = known.into_iter().find(|p| p.dir == dir).ok_or("Dieses Minecraft-Profil kennt NOVA nicht.")?;
    if !profile.fabric {
        return Err("Dieses Profil nutzt kein Fabric. NOVA Bridge und Baritone brauchen Fabric.".into());
    }
    if !profile.supported {
        return Err(format!("Minecraft {} unterstützt NOVA Bridge noch nicht (unterstützt: {}).", profile.minecraft.as_deref().unwrap_or("?"), bridge::supported_range()));
    }
    let setup = set_up_profile(&app, &profile).await?;
    let mut said = if setup.said.is_empty() { vec!["NOVA Bridge und Baritone waren schon da".to_string()] } else { setup.said };
    if profile.running {
        said.push("Starte Minecraft neu, damit beides geladen wird".into());
    }
    Ok(said.join(". ") + ".")
}

/// A mods folder of a client NOVA can't find by itself (Lunar, NoRisk, Feather), picked by
/// the user in Windows' folder dialog, with the Minecraft version it runs.
#[tauri::command]
pub async fn minecraft_add_folder<R: Runtime>(app: AppHandle<R>, dir: String, minecraft: String) -> Result<ControlView, String> {
    let path = std::path::PathBuf::from(dir.trim());
    if !path.is_absolute() || !path.is_dir() {
        return Err("Diesen Ordner gibt es nicht.".into());
    }
    // SECURITY: NOVA only ever writes its own two jars there; still, only a folder that is
    // plainly a mods folder (its path says so) is taken.
    let lower = path.to_string_lossy().to_lowercase();
    if !lower.split(['\\', '/']).any(|part| part.starts_with("mods") || part.starts_with("fabric")) {
        return Err("Das sieht nicht nach einem Mods-Ordner aus. Wähle den Ordner, in den der Client seine Mods legt (z. B. „mods“).".into());
    }
    if bridge::supported(minecraft.trim()).is_none() {
        return Err(format!("Minecraft {} unterstützt NOVA Bridge noch nicht (unterstützt: {}).", minecraft.trim(), bridge::supported_range()));
    }
    let mut next = prefs(&app);
    let dir = path.display().to_string();
    next.custom_folders.retain(|f| !f.dir.eq_ignore_ascii_case(&dir));
    next.custom_folders.push(bridge::CustomFolder { dir, minecraft: minecraft.trim().to_string() });
    save_prefs(&app, &next)?;
    keep_set_up(&app).await;
    tauri::async_runtime::spawn_blocking(move || view(&app)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn minecraft_remove_folder<R: Runtime>(app: AppHandle<R>, dir: String) -> Result<ControlView, String> {
    let mut next = prefs(&app);
    next.custom_folders.retain(|f| !f.dir.eq_ignore_ascii_case(dir.trim()));
    save_prefs(&app, &next)?;
    tauri::async_runtime::spawn_blocking(move || view(&app)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn control_allow_server<R: Runtime>(app: AppHandle<R>, server: String, allowed: bool) -> Result<ControlView, String> {
    let server = server.trim().to_string();
    if server.is_empty() || server == "singleplayer" || server.len() > 255 {
        return Err("Kein Server angegeben".into());
    }
    let mut next = prefs(&app);
    next.allowed_servers.retain(|s| !s.eq_ignore_ascii_case(&server));
    if allowed {
        next.allowed_servers.push(server);
    }
    save_prefs(&app, &next)?;
    tauri::async_runtime::spawn_blocking(move || view(&app)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn control_stop<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    crate::agent::cancel_run(&app);
    stop(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_default_to_no_games() {
        let prefs: ControlPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs, ControlPrefs { games: false, game_minutes: 10, allowed_servers: Vec::new(), auto_setup: true, custom_folders: Vec::new() });
        assert_eq!(serde_json::to_value(&prefs).unwrap(), serde_json::json!({ "games": false, "gameMinutes": 10, "allowedServers": [], "autoSetup": true, "customFolders": [] }));
        let allowed = ControlPrefs { allowed_servers: vec!["mc.friends.example".into()], ..ControlPrefs::default() };
        assert!(server_allowed(&allowed, "singleplayer") && server_allowed(&allowed, "MC.friends.example") && !server_allowed(&allowed, "hypixel.net"));
    }

    #[test]
    fn mouse_actions_parse() {
        assert_eq!(MouseAction::parse("double_click"), Some(MouseAction::DoubleClick));
        assert_eq!(MouseAction::parse("tap"), None);
    }

    #[test]
    fn the_marker_is_drawn_into_the_close_up() {
        let (w, h) = (40, 40);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        draw_marker(&mut rgba, w, h, 20, 20, 10);
        let red = |x: i32, y: i32| rgba[((y * w + x) * 4) as usize] == 255;
        assert!(red(30, 20) && red(10, 20) && red(20, 30));
        assert!(red(20, 20), "crosshair in the middle");
        assert!(!red(0, 0));
        // Off the picture: no panic.
        draw_marker(&mut rgba, w, h, -100, -100, 8);
    }

    #[test]
    fn points_need_a_screenshot_or_an_element() {
        let error = resolve(&serde_json::json!({}), "x", "y").unwrap_err();
        assert!(error.contains("x and y"));
    }
}
