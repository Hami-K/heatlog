//! heatlog desktop app: live hardware monitoring, OBS-style recording, and
//! session reports, laid out like a modern Windows system tool.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alert;
mod chart;
mod close;
mod compare;
mod exe_icon;
mod hold;
mod kit;
mod library;
mod names;
mod optimise;
mod overview;
mod pages;
mod recordings;
mod share;
#[cfg(feature = "shots")]
mod shots;
mod single;
mod splash;
mod theme;
mod tray;
mod updater;
mod view;
mod worker;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icons;

use heatlog::report::fmt_time;
use heatlog::session::Sample;

/// 61 points at one per second = a 60-second window.
pub const HISTORY: usize = 61;

/// Frames per second the window will not exceed. A monitor's numbers
/// change once a second; 60 is for the pointer readouts feeling smooth,
/// not for the data.
const MAX_FPS: u64 = 60;

/// The window's Win32 handle, for notifications.
fn window_handle(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

fn main() -> Result<(), eframe::Error> {
    // Run by the uninstaller: put back every Windows setting heatlog
    // changed, with no window, and report success through the exit code.
    if std::env::args().any(|a| a == "--undo-tweaks") {
        std::process::exit(i32::from(heatlog::tweaks::undo_all().is_err()));
    }
    #[cfg(feature = "shots")]
    shots::from_args();
    // Started by Windows at sign-in: straight to the tray, no window.
    let in_tray = std::env::args().any(|a| a == heatlog::autostart::TRAY_ARG);
    let claimed = match std::env::args().any(|a| a == single::HANDOVER_ARG) {
        true => single::claim_after_handover(),
        false => single::claim(),
    };
    // Screenshots run against a scratch settings folder, beside a heatlog
    // that may be open for real.
    #[cfg(feature = "shots")]
    let claimed = claimed || shots::active();
    if !claimed {
        // Already running, perhaps hidden in the tray: show that one.
        // From sign-in, it is already where it should be.
        if !in_tray {
            tray::show_running();
        }
        return Ok(());
    }
    heatlog::elevate::migrate_compat_flag();
    heatlog::autostart::follow_exe();
    // Asked for in Settings. Said no to, heatlog simply starts as it is.
    if heatlog::elevate::always_elevated() && !heatlog::elevate::is_elevated() {
        // This one keeps the slot until it exits; the elevated one waits.
        let params = match in_tray {
            true => format!("{} {}", single::HANDOVER_ARG, heatlog::autostart::TRAY_ARG),
            false => single::HANDOVER_ARG.to_string(),
        };
        if heatlog::elevate::restart_as_admin(&params).unwrap_or(false) {
            return Ok(());
        }
    }
    // Left behind by an in-app update: Windows cannot delete a running
    // program, so the previous version is removed on the next start.
    heatlog::update::clean_old_files();
    refresh_installed_icon();
    set_app_user_model_id();
    let options = eframe::NativeOptions {
        // Opens as the start-up screen: frameless, with see-through
        // corners. It becomes the main window once start-up is done.
        // Started in the tray, the same see-through window draws nothing
        // for the one frame eframe shows before it can be hidden.
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(splash::SIZE)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_icon(app_icon()),
        centered: true,
        // A dashboard redraws a few times a second, so waiting for the
        // display's refresh buys nothing and some drivers burn CPU doing
        // it. The frame cap in `update` is what bounds the rate instead.
        vsync: false,
        ..Default::default()
    };
    eframe::run_native(
        "heatlog",
        options,
        Box::new(move |cc| {
            let mut app = App::new(cc, in_tray);
            if in_tray {
                app.show_tray_icon();
            } else {
                app.sync_tray_icon();
            }
            Ok(Box::new(app))
        }),
    )
}

/// The installer's shortcuts and the "Installed apps" entry show the
/// heatlog.ico beside the exe, but an in-app update replaces only the exes.
/// This keeps that file in step with the icon built into this exe, and
/// asks Windows to refresh its icon cache, which is keyed by path and
/// would otherwise go on showing the old picture.
fn refresh_installed_icon() {
    const ICON: &[u8] = include_bytes!("../../../installer/heatlog.ico");
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let ico = exe.with_file_name("heatlog.ico");
    // Only an installed copy has one; a portable exe has nothing to fix.
    if ico.is_file()
        && std::fs::read(&ico).ok().as_deref() != Some(ICON)
        && std::fs::write(&ico, ICON).is_ok()
    {
        let _ = std::process::Command::new(heatlog::shell::system32("ie4uinit.exe"))
            .arg("-show")
            .spawn();
    }
}

/// Tells Windows which app this window belongs to. Without it the taskbar
/// groups by executable path and heuristics; with a fixed id, heatlog is
/// always the same app, so a pinned icon keeps working across updates.
fn set_app_user_model_id() {
    // Unavoidable unsafe: this shell call has no safe wrapper. It only
    // sets a string on the current process.
    unsafe {
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(
            windows::core::w!("HamiKhatri.heatlog"),
        );
    }
}

/// The sidebar's flame (Phosphor's "fire" in the accent colour), the
/// same picture as installer/heatlog.ico.
fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png"))
        .unwrap_or_default()
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Page {
    Overview,
    Cpu,
    Gpu,
    Memory,
    Library,
    Optimise,
    Recordings,
    Settings,
    /// CPU-temperature setup, reached from the Overview banner.
    TempSetup,
}

/// Where a click on a page asks to go.
#[derive(Clone)]
pub enum Nav {
    Page(Page),
    /// A recording's report.
    Open(PathBuf),
}

#[derive(Default)]
pub struct History {
    pub cpu_pct: VecDeque<f64>,
    pub cpu_ghz: VecDeque<f64>,
    pub cpu_temp_c: VecDeque<f64>,
    pub gpu_temp_c: VecDeque<f64>,
    pub gpu_util_pct: VecDeque<f64>,
    pub gpu_power_w: VecDeque<f64>,
    pub gpu_ghz: VecDeque<f64>,
    pub gpu2_util_pct: VecDeque<f64>,
    pub ram_gb: VecDeque<f64>,
    pub fan_rpm: VecDeque<f64>,
}

fn push(series: &mut VecDeque<f64>, value: f64) {
    series.push_back(value);
    if series.len() > HISTORY {
        series.pop_front();
    }
}

/// A short-lived line of feedback. Status text describes something that
/// just happened, so it fades out rather than sitting on screen claiming a
/// state the app has long since left.
pub struct Status {
    text: String,
    at: Instant,
}

impl Status {
    const TTL: Duration = Duration::from_secs(4);
    /// The last part of the TTL, over which the text fades.
    const FADE: Duration = Duration::from_millis(800);

    pub fn new(text: String) -> Self {
        Self {
            text,
            at: Instant::now(),
        }
    }

    pub fn get(&self, now: Instant) -> Option<&str> {
        (now.duration_since(self.at) < Self::TTL).then_some(self.text.as_str())
    }

    /// 1 while fully shown, falling to 0 as it fades out.
    pub fn alpha(&self, now: Instant) -> f32 {
        let left = Self::TTL.saturating_sub(now.duration_since(self.at));
        (left.as_secs_f32() / Self::FADE.as_secs_f32()).min(1.0)
    }

    /// When the window must draw again for this to fade and disappear:
    /// nothing else may repaint once the screen is idle.
    pub fn repaint_in(&self, now: Instant) -> Option<Duration> {
        let left = Self::TTL.checked_sub(now.duration_since(self.at))?;
        Some(match left > Self::FADE {
            true => left - Self::FADE,
            false => Duration::from_millis(50),
        })
    }
}

pub struct RecordingUi {
    pub started: Instant,
    pub samples: u64,
    pub game: Option<String>,
}

/// Settings as edited on the Settings page, saved on demand.
#[derive(Clone, PartialEq)]
pub struct SettingsDraft {
    pub games: Vec<String>,
    pub new_game: String,
    pub interval_secs: u64,
    pub check_updates: bool,
    pub include_prereleases: bool,
    pub delete_after_days: u64,
    pub record_processes: bool,
    /// "auto", or the one source the user pinned.
    pub temp_source: String,
    pub pawnio_safety_check: bool,
    pub pawnio_if_heatlog_unmaintained: bool,
    pub record_fps: bool,
    pub heat_alerts: bool,
    pub on_close: heatlog::config::OnClose,
}

impl SettingsDraft {
    fn from(cfg: &heatlog::config::Config) -> Self {
        Self {
            games: cfg.games.clone(),
            new_game: String::new(),
            interval_secs: cfg.interval_secs.max(1),
            check_updates: cfg.check_updates,
            include_prereleases: cfg.include_prereleases,
            delete_after_days: cfg.delete_after_days,
            record_processes: cfg.record_processes,
            temp_source: cfg.temp_source.clone(),
            pawnio_safety_check: cfg.pawnio_safety_check,
            pawnio_if_heatlog_unmaintained: cfg.pawnio_if_heatlog_unmaintained,
            record_fps: cfg.record_fps,
            heat_alerts: cfg.heat_alerts,
            on_close: cfg.on_close(),
        }
    }
}

pub struct App {
    cmds: Sender<worker::Cmd>,
    events: Receiver<worker::Event>,
    pub info: Option<worker::Info>,
    pub latest: Option<Sample>,
    /// The sample before `latest`, and when `latest` arrived: numbers and
    /// gauges glide between the two instead of jumping.
    pub prev: Option<Sample>,
    pub sample_at: Instant,
    /// Readings `latest` carries over from an earlier sample because they
    /// dropped out for a moment: shown greyed (see [`hold`]).
    pub stale: std::collections::HashSet<&'static str>,
    seen: hold::Seen,
    /// The window, for notifications to come from.
    hwnd: Option<isize>,
    /// Whether the window has focus; drives how often it repaints.
    pub focused: bool,
    pub hist: History,
    pub page: Page,
    pub recording: Option<RecordingUi>,
    pub auto: bool,
    pub status: Option<Status>,
    pub error: Option<String>,
    /// Something the user may want to act on, but not a failure.
    pub hint: Option<String>,
    pub recordings: recordings::Recordings,
    pub library: library::Library,
    pub optimise: optimise::Optimise,
    /// "Pick from running": the programs with windows, read when its menu
    /// opens.
    pub running_windows: Option<Vec<(String, Option<egui::TextureHandle>)>>,
    pub view: Option<Box<view::Loaded>>,
    /// Recordings ticked for comparison, while picking; then the two side by side.
    pub picking: Option<Vec<PathBuf>>,
    pub comparison: Option<Box<compare::Compared>>,
    pub settings: SettingsDraft,
    pub confirm_delete: Option<std::path::PathBuf>,
    pub confirm_delete_all: bool,
    pub update: Option<heatlog::update::Available>,
    update_rx: Receiver<Result<Option<heatlog::update::Available>, String>>,
    /// The in-app update, while it runs.
    install: Option<updater::Install>,
    whats_new: Option<updater::WhatsNew>,
    /// Set on the first start after an update installed, until the notes
    /// for it arrive.
    notes_rx: Option<Receiver<Vec<(String, String)>>>,
    /// Which app winget is installing right now, if any.
    pub installing: Option<&'static str>,
    /// When the last frame started, for the frame cap.
    last_frame: Instant,
    /// Whether Windows is set to start heatlog elevated. Read once:
    /// only this page changes it.
    pub always_admin: bool,
    /// Whether heatlog starts with Windows. Read once, like always_admin.
    pub autostart: bool,
    /// Whether the notification-area icon is up.
    tray_icon: bool,
    /// What the window's X does, as saved (not as being edited).
    on_close: heatlog::config::OnClose,
    /// The "Close heatlog?" dialog, while it is open.
    close_ask: Option<close::Ask>,
    /// Started by Windows at sign-in: not shown until first opened.
    offscreen: bool,
    /// False until a window that started in the tray is opened.
    moved_on_screen: bool,
    ctx: egui::Context,
    /// Set when heatlog has asked Windows to start an elevated copy and
    /// is waiting a moment before closing itself.
    pending_close: bool,
    /// When the temperature sources were last looked for, so the setup
    /// page can re-scan on a timer without doing it every frame.
    last_probe: Instant,
    pub install_error: Option<String>,
    /// The settings as last saved: the draft differs from it while
    /// there are unsaved changes.
    pub settings_base: SettingsDraft,
    pub settings_tab: pages::SettingsTab,
    /// "Saved", shown briefly in the bar after saving.
    pub settings_flash: Option<Status>,
    /// Unsaved settings, and where the user was going: a page, or
    /// closing (None).
    unsaved_ask: Option<Option<Nav>>,
    /// A program fullscreen for most of the recording just saved, not in
    /// Your games: asked about once, never added without a yes.
    game_offer: Option<String>,
    install_rx: Option<Receiver<Result<(), String>>>,
    pub theme: theme::Choice,
    /// The Recordings page's search box and filter chip.
    pub list_query: String,
    pub list_filter: recordings::Filter,
    /// How the update check answered: None until it has, then whether
    /// it reached GitHub. A failed check is not "up to date".
    update_checked: Option<Result<(), String>>,
    /// The start-up screen, until start-up is done.
    splash: Option<splash::Splash>,
    /// For measuring start-up: whether the first reading has been shown.
    ready_marked: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, in_tray: bool) -> Self {
        let cfg = heatlog::config::load_or_create().unwrap_or_default();
        let theme = theme::Choice::parse(&cfg.theme);
        theme::install(&cc.egui_ctx, theme);
        // "What's new" is owed exactly once, after an update has actually
        // been installed: a version change against what last ran. Written
        // down before the dialog is shown, so it cannot show twice.
        let current = heatlog::update::current_version();
        let updated_from = heatlog::config::last_seen_version().filter(|seen| seen != current);
        heatlog::config::set_last_seen_version(current);
        let notes_rx = updated_from
            .as_deref()
            .map(|from| updater::spawn_notes(from, &cc.egui_ctx));
        // Housekeeping before the list is built, so pruned sessions never
        // show up in it.
        let pruned = cfg
            .sessions_dir()
            .and_then(|dir| heatlog::session::delete_older_than(&dir, cfg.delete_after_days))
            .unwrap_or(0);
        let update_rx = spawn_update_check(&cfg, cc.egui_ctx.clone());
        // Heat alerts come from the sampling thread, so they still fire
        // while the window is hidden in the tray.
        let hwnd = window_handle(cc);
        alert::WINDOW.store(hwnd.unwrap_or(0), std::sync::atomic::Ordering::SeqCst);
        if let Some(hwnd) = hwnd {
            tray::listen_for_second_start(hwnd);
        }
        let (cmds, events) = worker::spawn(cc.egui_ctx.clone());
        Self {
            cmds,
            events,
            settings: SettingsDraft::from(&cfg),
            settings_base: SettingsDraft::from(&cfg),
            settings_tab: Default::default(),
            settings_flash: None,
            unsaved_ask: None,
            game_offer: None,
            confirm_delete: None,
            confirm_delete_all: false,
            update: None,
            update_rx,
            install: None,
            whats_new: updated_from.map(|from| updater::WhatsNew {
                from,
                notes: Vec::new(),
            }),
            notes_rx,
            installing: None,
            last_frame: Instant::now(),
            always_admin: heatlog::elevate::always_elevated(),
            autostart: heatlog::autostart::enabled(),
            tray_icon: false,
            on_close: cfg.on_close(),
            close_ask: None,
            offscreen: in_tray,
            moved_on_screen: !in_tray,
            ctx: cc.egui_ctx.clone(),
            pending_close: false,
            last_probe: Instant::now(),
            install_error: None,
            install_rx: None,
            theme,
            list_query: String::new(),
            list_filter: recordings::Filter::default(),
            update_checked: None,
            splash: (!in_tray).then(|| splash::Splash::new(cfg.check_updates)),
            ready_marked: false,
            status: (pruned > 0).then(|| Status::new(format!("Deleted {pruned} old recording(s)"))),
            info: None,
            latest: None,
            stale: Default::default(),
            seen: Default::default(),
            hwnd,
            prev: None,
            sample_at: Instant::now(),
            focused: true,
            hist: History::default(),
            page: Page::Overview,
            recording: None,
            auto: false,
            error: None,
            hint: None,
            recordings: recordings::Recordings::load(&cc.egui_ctx),
            running_windows: None,
            library: {
                let mut library = library::Library::default();
                library.load(&cc.egui_ctx);
                library
            },
            optimise: Default::default(),
            view: None,
            picking: None,
            comparison: None,
        }
    }

    /// Installs or updates one app through winget, on a thread of its
    /// own: winget takes a minute and must not stall the window or the
    /// sampling loop.
    pub fn start_install(&mut self, app: &'static str, action: &'static str, id: &'static str) {
        if self.installing.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.installing = Some(app);
        self.install_error = None;
        self.status = None;
        self.install_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(pages::winget(action, id));
        });
    }

    /// Holds the frame rate to [`MAX_FPS`].
    ///
    /// egui draws a frame for every input event, and a mouse sends
    /// hundreds a second while it moves. With no vsync and no cap, the
    /// window redrew that often: moving the cursor across heatlog
    /// measured 70-80% of an integrated GPU, for a dashboard whose
    /// numbers change once a second. Sleeping out the rest of the frame
    /// costs nothing when idle, because egui only calls this when there
    /// is something to draw.
    fn pace_frame(&mut self) {
        let frame = Duration::from_micros(1_000_000 / MAX_FPS);
        let since = self.last_frame.elapsed();
        if since < frame {
            std::thread::sleep(frame - since);
        }
        self.last_frame = Instant::now();
    }

    /// Starts a new heatlog with administrator rights and closes this
    /// one. Never while recording: the recording would be lost.
    pub fn restart_as_admin(&mut self) {
        if self.recording.is_some() {
            return;
        }
        // This one keeps the slot until it closes; the new one waits.
        match heatlog::elevate::restart_as_admin(single::HANDOVER_ARG) {
            Ok(true) => self.pending_close = true,
            Ok(false) => self.set_status("heatlog carries on without administrator rights."),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    pub fn set_status(&mut self, text: &str) {
        self.status = Some(Status::new(text.to_string()));
    }

    /// How faded the status line is: 1 until it starts to go.
    pub fn status_alpha(&self) -> f32 {
        self.status
            .as_ref()
            .map_or(0.0, |s| s.alpha(Instant::now()))
    }

    /// The status line, or nothing once it has had its say.
    pub fn status_text(&self) -> Option<&str> {
        self.status.as_ref().and_then(|s| s.get(Instant::now()))
    }

    pub fn send(&self, cmd: worker::Cmd) {
        let _ = self.cmds.send(cmd);
    }

    /// Puts heatlog's icon in the notification area.
    fn show_tray_icon(&mut self) {
        if let (false, Some(hwnd)) = (self.tray_icon, self.hwnd) {
            tray::install(hwnd, self.cmds.clone(), self.ctx.clone());
            self.tray_icon = true;
        }
    }

    /// The icon is there while tray mode is on, and while the window is
    /// hidden in the tray whatever the setting.
    pub fn sync_tray_icon(&mut self) {
        let wanted = self.on_close == heatlog::config::OnClose::Tray
            || tray::HIDDEN.load(std::sync::atomic::Ordering::SeqCst);
        match (wanted, self.tray_icon, self.hwnd) {
            (true, false, _) => self.show_tray_icon(),
            (false, true, Some(hwnd)) => {
                tray::icon(hwnd, false);
                self.tray_icon = false;
            }
            _ => {}
        }
    }

    /// The window's X: to the tray, exit, or ask (see [`close`]).
    /// Minimising goes to the tray too when that is the choice. Returns
    /// true when the window has just been hidden.
    fn send_to_tray(&mut self, ctx: &egui::Context) -> bool {
        use std::sync::atomic::Ordering;
        let Some(hwnd) = self.hwnd else {
            return false;
        };
        if self.offscreen {
            // Started by Windows: nothing drawn, and hidden as soon as
            // eframe has shown the window the once it insists on.
            if ctx.cumulative_pass_nr() == 0 {
                ctx.request_repaint();
            } else {
                self.offscreen = false;
                tray::hide(hwnd);
            }
            return true;
        }
        if !self.moved_on_screen && !tray::HIDDEN.load(Ordering::SeqCst) {
            // First opened after a start in the tray.
            self.moved_on_screen = true;
            open_main_window(ctx);
        }
        if tray::QUITTING.load(Ordering::SeqCst) {
            return false;
        }
        use heatlog::config::OnClose;
        let (close, minimised) =
            ctx.input(|i| (i.viewport().close_requested(), i.viewport().minimized));
        let to_tray = match (close, self.on_close) {
            (true, OnClose::Exit) if self.recording.is_none() => return false,
            (true, OnClose::Tray) => true,
            (true, _) if self.settings_changed() => {
                self.unsaved_ask = Some(None);
                false
            }
            (true, _) => {
                self.close_ask = Some(close::Ask::new(self.on_close == OnClose::Exit));
                false
            }
            (false, _) => self.on_close == OnClose::Tray && minimised == Some(true),
        };
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if to_tray {
            self.hide_to_tray(hwnd);
        }
        to_tray
    }

    fn hide_to_tray(&mut self, hwnd: isize) {
        self.show_tray_icon();
        tray::hide(hwnd);
    }

    /// Closes for real, past the X's own handling.
    fn exit(&self, ctx: &egui::Context) {
        tray::QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The close dialog's answer.
    fn close_chosen(
        &mut self,
        ctx: &egui::Context,
        choice: heatlog::config::OnClose,
        remember: bool,
    ) {
        self.close_ask = None;
        if remember {
            // Only this one setting: other unsaved edits stay unsaved.
            let mut cfg = heatlog::config::load_or_create().unwrap_or_default();
            cfg.on_close = choice.as_str().to_string();
            match heatlog::config::save(&cfg) {
                Ok(()) => {
                    self.on_close = choice;
                    self.settings.on_close = choice;
                    self.settings_base.on_close = choice;
                }
                Err(e) => self.error = Some(format!("could not save the setting: {e:#}")),
            }
        }
        match (choice, self.hwnd) {
            (heatlog::config::OnClose::Tray, Some(hwnd)) => self.hide_to_tray(hwnd),
            _ => self.exit(ctx),
        }
    }

    /// Adds a program to Your games, saving only that: other unsaved
    /// edits on the Settings page stay unsaved.
    fn add_game(&mut self, game: String) {
        self.set_game(game, true);
    }

    /// Adds a game to Your games, or takes it off, saving only that list.
    pub fn set_game(&mut self, game: String, on: bool) {
        let mut cfg = heatlog::config::load_or_create().unwrap_or_default();
        let set = |list: &mut Vec<String>| {
            list.retain(|g| !g.eq_ignore_ascii_case(&game));
            if on {
                list.push(game.clone());
            }
        };
        set(&mut cfg.games);
        match heatlog::config::save(&cfg) {
            Ok(()) => {
                set(&mut self.settings.games);
                set(&mut self.settings_base.games);
                if let Some(loaded) = &mut self.view {
                    loaded.offer_game = false;
                }
                self.game_offer = None;
                self.send(worker::Cmd::Settings {
                    games: cfg.games,
                    interval_secs: cfg.interval_secs,
                });
                self.set_status(&match on {
                    true => format!("Added {game} to Your games."),
                    false => format!("Took {game} off Your games."),
                });
            }
            Err(e) => self.error = Some(format!("could not save the setting: {e:#}")),
        }
    }

    /// Whether the Settings page holds edits that are not saved.
    pub fn settings_changed(&self) -> bool {
        let draft = SettingsDraft {
            new_game: String::new(),
            ..self.settings.clone()
        };
        draft != self.settings_base
    }

    pub fn discard_settings(&mut self) {
        self.settings = self.settings_base.clone();
    }

    pub fn save_settings(&mut self) {
        let mut cfg = heatlog::config::load_or_create().unwrap_or_default();
        cfg.games = self
            .settings
            .games
            .iter()
            .map(|g| g.trim().to_string())
            .filter(|g| !g.is_empty())
            .collect();
        cfg.interval_secs = self.settings.interval_secs.max(1);
        cfg.check_updates = self.settings.check_updates;
        cfg.include_prereleases = self.settings.include_prereleases;
        cfg.delete_after_days = self.settings.delete_after_days;
        cfg.record_processes = self.settings.record_processes;
        cfg.temp_source = self.settings.temp_source.clone();
        cfg.pawnio_safety_check = self.settings.pawnio_safety_check;
        cfg.pawnio_if_heatlog_unmaintained = self.settings.pawnio_if_heatlog_unmaintained;
        cfg.record_fps = self.settings.record_fps;
        cfg.heat_alerts = self.settings.heat_alerts;
        cfg.on_close = self.settings.on_close.as_str().to_string();
        self.on_close = self.settings.on_close;
        match heatlog::config::save(&cfg) {
            Ok(()) => {
                self.settings_flash = Some(Status::new("Saved".to_string()));
                self.settings.new_game.clear();
                self.settings_base = self.settings.clone();
                self.send(worker::Cmd::Settings {
                    games: cfg.games,
                    interval_secs: cfg.interval_secs,
                });
                // Reprobe re-reads the config, so a changed temperature
                // source applies straight away.
                self.send(worker::Cmd::Reprobe);
                self.sync_tray_icon();
            }
            Err(e) => self.error = Some(format!("could not save settings: {e:#}")),
        }
    }

    /// Installs the update inside heatlog: the dialog takes over from
    /// here. Only releases whose files are all built are ever offered.
    fn start_update(&mut self, ctx: &egui::Context, available: &heatlog::update::Available) {
        if self.recording.is_some() || self.install.is_some() {
            return;
        }
        self.install = Some(updater::start(available, ctx));
    }

    /// Replaces the running program with the one just installed, at the
    /// same path, so a pinned shortcut still points at it.
    fn restart(&self, ctx: &egui::Context) {
        if let Ok(exe) = std::env::current_exe() {
            // This one keeps the slot until it closes; the new one waits.
            let _ = std::process::Command::new(exe)
                .arg(single::HANDOVER_ARG)
                .spawn();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub fn delete_recording(&mut self, path: &std::path::Path, ctx: &egui::Context) {
        self.confirm_delete = None;
        match heatlog::session::delete(path) {
            Ok(()) => {
                self.set_status("Recording deleted");
                self.recordings = recordings::Recordings::load(ctx);
            }
            Err(e) => self.error = Some(format!("could not delete: {e:#}")),
        }
    }

    pub fn delete_all_recordings(&mut self, ctx: &egui::Context) {
        self.confirm_delete_all = false;
        let paths: Vec<std::path::PathBuf> = self
            .recordings
            .rows
            .iter()
            .map(|r| r.path.clone())
            .collect();
        let total = paths.len();
        for path in paths {
            if let Err(e) = heatlog::session::delete(&path) {
                self.error = Some(format!("could not delete: {e:#}"));
                break;
            }
        }
        self.set_status(&format!("Deleted {total} recording(s)"));
        self.recordings = recordings::Recordings::load(ctx);
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                worker::Event::Ready(info) => {
                    // A fresh probe answers whatever the status line was
                    // waiting for, so it must not linger.
                    if self.recording.is_none() {
                        self.status = None;
                    }
                    self.info = Some(*info);
                }
                worker::Event::Tick(sample) => {
                    push(&mut self.hist.cpu_pct, f64::from(sample.cpu.usage_pct));
                    push(
                        &mut self.hist.cpu_ghz,
                        sample.cpu.per_core_mhz.iter().copied().max().unwrap_or(0) as f64 / 1000.0,
                    );
                    if let Some(t) = sample.cpu_temp_c {
                        push(&mut self.hist.cpu_temp_c, f64::from(t));
                    }
                    if let Some(gpu) = &sample.gpu {
                        // Only what this GPU reports: an empty history is
                        // what tells the pages to leave a chart out.
                        if let Some(temp) = gpu.temp_c {
                            push(&mut self.hist.gpu_temp_c, f64::from(temp));
                        }
                        push(&mut self.hist.gpu_util_pct, f64::from(gpu.util_pct));
                        if let Some(power) = gpu.power_w {
                            push(&mut self.hist.gpu_power_w, power);
                        }
                        if let Some(mhz) = gpu.core_mhz {
                            push(&mut self.hist.gpu_ghz, f64::from(mhz) / 1000.0);
                        }
                    }
                    if let Some(gpu) = &sample.gpu2 {
                        push(&mut self.hist.gpu2_util_pct, f64::from(gpu.util_pct));
                    }
                    if let Some(rpm) = sample.fastest_fan() {
                        push(&mut self.hist.fan_rpm, f64::from(rpm));
                    }
                    push(&mut self.hist.ram_gb, sample.ram_used_mib as f64 / 1024.0);
                    if let Some(rec) = &mut self.recording {
                        rec.samples += 1;
                    }
                    let mut sample = *sample;
                    self.stale = hold::hold(
                        &mut sample,
                        self.latest.as_ref(),
                        &mut self.seen,
                        Instant::now(),
                    );
                    self.prev = self.latest.take();
                    self.sample_at = Instant::now();
                    self.latest = Some(sample);
                }
                worker::Event::RecordingStarted { game, started } => {
                    self.status = None;
                    self.recording = Some(RecordingUi {
                        started,
                        samples: 0,
                        game,
                    });
                }
                worker::Event::RecordingStopped { path, samples } => {
                    self.recording = None;
                    self.set_status(&format!(
                        "Saved {samples} samples to {}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    self.recordings = recordings::Recordings::load(ctx);
                    let game = heatlog::session::read(&path)
                        .ok()
                        .and_then(|s| heatlog::report::game_of(&s));
                    if let Some((app, _)) = &game {
                        self.library.learn(app, ctx);
                    }
                    self.game_offer = game
                        .filter(|(game, listed)| {
                            !listed
                                && !self
                                    .settings_base
                                    .games
                                    .iter()
                                    .any(|g| g.eq_ignore_ascii_case(game))
                        })
                        .map(|(game, _)| game);
                }
                worker::Event::RecordingDiscarded => {
                    self.recording = None;
                    self.set_status("Recording too short, not saved");
                }
                worker::Event::Error(e) => self.error = Some(e),
                worker::Event::Hint(hint) => self.hint = Some(hint),
                worker::Event::HintResolved => self.hint = None,
            }
        }
    }

    /// How far the display has glided from the previous sample to the
    /// latest one, eased: 0 just after a sample arrives, 1 once settled.
    /// Gliding costs extra frames, so it only happens while someone is
    /// looking: in the background the numbers simply step once a second.
    pub fn blend(&self) -> f32 {
        if !self.focused {
            return 1.0;
        }
        let t = (self.sample_at.elapsed().as_secs_f32() / 0.4).clamp(0.0, 1.0);
        // smoothstep
        t * t * (3.0 - 2.0 * t)
    }

    /// A value glided between the two most recent samples.
    pub fn smooth(&self, pick: impl Fn(&Sample) -> f32) -> f32 {
        let Some(latest) = &self.latest else {
            return 0.0;
        };
        let now = pick(latest);
        match &self.prev {
            Some(prev) => {
                let was = pick(prev);
                was + (now - was) * self.blend()
            }
            None => now,
        }
    }
}

impl eframe::App for App {
    /// See-through around the start-up screen's rounded corners; the
    /// window is opaque from then on.
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        match self.splash.is_some() || self.offscreen {
            true => [0.0; 4],
            false => visuals.panel_fill.to_normalized_gamma_f32(),
        }
    }

    /// The sensor thread is not joined on exit, so its PresentMon trace
    /// session would outlive heatlog; end it here.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        heatlog::sensors::presentmon::end_session();
        if let Some(hwnd) = self.hwnd {
            alert::clear(hwnd);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pace_frame();
        self.drain_events(ctx);
        self.recordings.drain();
        self.library.drain(ctx);
        #[cfg(feature = "shots")]
        if self.splash.is_none() {
            shots::tick(self, ctx);
        }
        if let Ok(answer) = self.update_rx.try_recv() {
            self.update_checked = Some(match answer {
                Ok(found) => {
                    self.update = found;
                    Ok(())
                }
                Err(reason) => Err(reason),
            });
        }
        if let Some(rx) = &self.notes_rx {
            if let Ok(notes) = rx.try_recv() {
                self.notes_rx = None;
                if let Some(whats_new) = &mut self.whats_new {
                    whats_new.notes = notes;
                }
            }
        }
        if let Some(install) = &mut self.install {
            install.drain();
        }
        if let Some(rx) = &self.install_rx {
            if let Ok(result) = rx.try_recv() {
                let app = self.installing.take();
                self.install_rx = None;
                match result {
                    Ok(()) => {
                        self.install_error = None;
                        self.set_status(match app {
                            Some("PawnIO") => {
                                "PawnIO installed - restart heatlog as administrator to use it."
                            }
                            _ => "HWiNFO installed - start it and tick Shared Memory Support.",
                        });
                        if app == Some("PawnIO") {
                            // A different driver is installed now, so the
                            // last safety verdict is about the wrong
                            // version. Check the new one straight away
                            // rather than at the next start-up.
                            self.send(worker::Cmd::CheckDriver);
                        }
                        self.send(worker::Cmd::Reprobe);
                    }
                    Err(reason) => {
                        self.status = None;
                        self.install_error = Some(reason);
                    }
                }
            }
        }
        if self.send_to_tray(ctx) {
            return;
        }
        if let Some(splash) = &mut self.splash {
            if let Some(info) = &self.info {
                splash.sensors = splash::Step::Done;
                splash.sensors_found = sensors_found(info);
                // A source that is set up delivers within seconds. With
                // none, only PawnIO's first try (right after the first
                // sample) can still find one; after that, nothing will
                // before the next look in 15 s.
                let reading = self.latest.as_ref().is_some_and(|s| s.cpu_temp_c.is_some());
                let possible = info.cpu_temp_source.is_some()
                    || info.avail.starting.is_some()
                    || (info.caps.pawnio_usable() && self.prev.is_none());
                splash.temps(reading, possible, info.cpu_temp_source, info.avail.starting);
            }
            if let Some(answer) = &self.update_checked {
                splash.updates = match answer {
                    Ok(()) => splash::Step::Done,
                    Err(e) => splash::Step::Failed(short_reason(e)),
                };
            }
            if splash.show(ctx) {
                self.splash = None;
                open_main_window(ctx);
            }
            return;
        }
        if !self.ready_marked && self.latest.is_some() {
            // For measuring start-up: the first reading is on screen.
            self.ready_marked = true;
            if let Some(path) = std::env::var_os("HEATLOG_READY_FILE") {
                let _ = std::fs::write(path, "");
            }
        }
        if self.pending_close {
            // The elevated copy needs a moment to appear; closing
            // instantly makes it look as though nothing happened.
            if self.status_text().is_none() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        if ctx.input(|i| i.viewport().minimized) == Some(true) {
            return; // nothing to draw, and no repaints to schedule
        }

        // A monitor must be cheap: the window repaints when a sample
        // arrives (once a second, from the worker), and only briefly in
        // between while a value is still gliding or the record dot is
        // pulsing. Nothing here runs at the display's refresh rate.
        self.focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        if self.blend() < 1.0 {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        if self.recording.is_some() && self.focused {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        let now = Instant::now();
        for status in [self.status.as_ref(), self.settings_flash.as_ref()]
            .into_iter()
            .flatten()
            .chain(self.view.as_ref().and_then(|v| v.export_status()))
        {
            if let Some(after) = status.repaint_in(now) {
                ctx.request_repaint_after(after);
            }
        }
        // While the setup page is open the user is in the middle of
        // installing or starting another app: look again on our own so
        // nothing needs a restart, or even a button press.
        if self.page == Page::TempSetup {
            if self.last_probe.elapsed() >= Duration::from_secs(3) {
                self.last_probe = Instant::now();
                self.send(worker::Cmd::Reprobe);
            }
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::R)) {
            self.toggle_recording();
        }

        self.sidebar(ctx);
        self.dialogs(ctx);
        let p = theme::pal_ctx(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(p.bg).inner_margin(egui::Margin {
                left: 32.0,
                right: 32.0,
                top: 28.0,
                bottom: 0.0,
            }))
            .show(ctx, |ui| {
                self.banners(ui, ctx);
                let live = self.view.is_none()
                    && self.comparison.is_none()
                    && matches!(
                        self.page,
                        Page::Overview | Page::Cpu | Page::Gpu | Page::Memory
                    );
                if live {
                    // Stays put while the page scrolls under it.
                    overview::live_header(ui, self);
                }
                let settings_open =
                    self.view.is_none() && self.comparison.is_none() && self.page == Page::Settings;
                let panel = ui.max_rect();
                // One scroll for whatever page is showing: without it a
                // page taller than the window hides its own buttons.
                // Each page keeps its own scroll position; one shared
                // offset opened every page part-way down.
                let scroll_id = match &self.view {
                    Some(_) => "report".to_string(),
                    None => format!("page-{:?}", self.page),
                };
                let area = egui::ScrollArea::vertical()
                    .id_salt(scroll_id)
                    .auto_shrink(false);
                #[cfg(feature = "shots")]
                let area = match shots::scroll() {
                    Some(y) => area.vertical_scroll_offset(y),
                    None => area,
                };
                area.show(ui, |ui| {
                    // Room for the scrollbar, so it never sits on a card.
                    ui.set_max_width(ui.available_width() - 12.0);
                    self.page_body(ui);
                    // Room to scroll the last card clear of the save bar.
                    ui.add_space(if settings_open { 110.0 } else { 28.0 });
                });
                if settings_open {
                    pages::settings_bar(ui, panel, self);
                }
            });
        focus_ring(ctx);
    }
}

/// A ring round whatever has keyboard focus. Tab moves focus between
/// controls and Enter or Space presses the one ringed; a mouse click does
/// not focus a button, so the ring shows only while using the keyboard
/// (and on the text field being typed in).
fn focus_ring(ctx: &egui::Context) {
    let Some(response) = ctx
        .memory(|m| m.focused())
        .and_then(|id| ctx.read_response(id))
    else {
        return;
    };
    // Clipped to what is on screen: a control scrolled away gets no ring.
    let rect = response.interact_rect;
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("focus-ring"),
    ));
    painter.rect_stroke(
        rect.expand(3.0),
        theme::CONTROL_ROUNDING + 3.0,
        egui::Stroke::new(2.0_f32, theme::pal_ctx(ctx).accent),
    );
}

impl App {
    /// Whether heatlog is part-way through replacing its own files.
    pub fn install_busy(&self) -> bool {
        self.install.as_ref().is_some_and(|i| i.busy())
    }

    pub fn toggle_recording(&mut self) {
        if self.recording.is_some() {
            self.send(worker::Cmd::Stop);
        } else if !self.install_busy() {
            // Not while heatlog is replacing its own files.
            self.send(worker::Cmd::Record);
        }
    }

    /// Switches theme now and keeps the choice for next time.
    pub fn set_theme(&mut self, ctx: &egui::Context, choice: theme::Choice) {
        self.theme = choice;
        choice.apply(ctx);
        let mut cfg = heatlog::config::load_or_create().unwrap_or_default();
        cfg.theme = choice.as_str().to_string();
        if let Err(e) = heatlog::config::save(&cfg) {
            self.error = Some(format!("could not save the theme: {e:#}"));
        }
    }

    fn page_body(&mut self, ui: &mut egui::Ui) {
        if let Some(c) = &mut self.comparison {
            if compare::compare_view(ui, c) {
                self.comparison = None;
            }
            return;
        }
        if let Some(loaded) = &mut self.view {
            match view::session_view(ui, loaded) {
                view::Action::None => {}
                view::Action::Back => self.view = None,
                view::Action::Delete(path) => {
                    self.view = None;
                    self.delete_recording(&path, ui.ctx());
                }
                view::Action::AddGame(game) => self.add_game(game),
                view::Action::Compare(a, b) => match compare::load(&a, &b) {
                    Ok(c) => {
                        self.view = None;
                        self.comparison = Some(Box::new(c));
                    }
                    Err(e) => self.error = Some(format!("{e:#}")),
                },
                view::Action::Optimise(id) => {
                    self.optimise.focus = Some(id);
                    self.go(Nav::Page(Page::Optimise));
                }
            }
            return;
        }
        let nav = match self.page {
            Page::Overview => overview::overview(ui, self),
            Page::TempSetup => pages::temp_setup(ui, self),
            Page::Cpu => {
                pages::cpu(ui, self);
                None
            }
            Page::Gpu => {
                pages::gpu(ui, self);
                None
            }
            Page::Memory => {
                pages::memory(ui, self);
                None
            }
            Page::Recordings => {
                recordings::recordings(ui, self);
                None
            }
            Page::Settings => pages::settings(ui, self),
            Page::Library => library::library(ui, self),
            Page::Optimise => {
                optimise::page(ui, self);
                None
            }
        };
        if let Some(nav) = nav {
            self.go(nav);
        }
    }

    /// Opens a page, or a recording's report.
    pub fn go(&mut self, nav: Nav) {
        let leaving = self.page == Page::Settings
            && self.view.is_none()
            && self.comparison.is_none()
            && !matches!(nav, Nav::Page(Page::Settings));
        if leaving && self.settings_changed() {
            self.unsaved_ask = Some(Some(nav));
            return;
        }
        match nav {
            Nav::Page(page) => {
                if page == Page::Library {
                    self.library.open = None;
                }
                self.page = page;
                self.view = None;
                self.comparison = None;
                self.picking = None;
                // A question asked on one page is not left waiting on another.
                self.confirm_delete = None;
                self.confirm_delete_all = false;
            }
            Nav::Open(path) => match view::load_session(&path) {
                Ok(mut loaded) => {
                    loaded.pattern = (loaded.summary.game.as_deref())
                        .and_then(|game| self.recordings.pattern(game));
                    loaded.offer_game = !loaded.summary.game_listed
                        && loaded.summary.game.as_deref().is_some_and(|game| {
                            !self
                                .settings_base
                                .games
                                .iter()
                                .any(|g| g.eq_ignore_ascii_case(game))
                        });
                    loaded.did_it_help = loaded.summary.game.as_deref().and_then(|game| {
                        let same_game: Vec<_> = (self.recordings.rows.iter())
                            .filter(|r| r.path != path)
                            .filter(|r| {
                                let g = (r.game.as_deref())
                                    .or_else(|| r.extra.as_ref()?.game.as_deref());
                                g.is_some_and(|g| g.eq_ignore_ascii_case(game))
                            })
                            .map(|r| (r.started, r.path.clone()))
                            .collect();
                        let changes = heatlog::tweaks::changes();
                        let (before, change) =
                            optimise::before_change(loaded.summary.started, &same_game, &changes)?;
                        Some((optimise::sentence(change), before.clone()))
                    });
                    self.view = Some(Box::new(loaded));
                }
                Err(e) => self.error = Some(format!("{e:#}")),
            },
        }
    }

    /// The update offer, hints and errors, above whichever page shows.
    fn banners(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = theme::pal(ui);
        if let Some(available) = self.update.clone().filter(|_| self.install.is_none()) {
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Update available: {}{}",
                            available.version,
                            if available.prerelease {
                                " (pre-release)"
                            } else {
                                ""
                            }
                        ))
                        .font(theme::font::semibold(14.0)),
                    );
                    // Never mid-recording: the update replaces the
                    // running files.
                    let recording = self.recording.is_some();
                    ui.add_enabled_ui(!recording, |ui| {
                        if kit::primary_button(ui, "Update now", egui::Vec2::ZERO)
                            .on_disabled_hover_text("Stop recording first")
                            .clicked()
                        {
                            self.start_update(ctx, &available);
                        }
                    });
                    if kit::outline_button(ui, "Later").clicked() {
                        self.update = None;
                    }
                });
            });
            ui.add_space(theme::GAP);
        }
        if let Some(game) = self.game_offer.clone() {
            match view::game_offer(ui, &game) {
                Some(true) => self.add_game(game),
                Some(false) => self.game_offer = None,
                None => {}
            }
        }
        for (text, color, is_error) in [
            (self.hint.clone(), p.amber, false),
            (self.error.clone(), p.accent, true),
        ] {
            let Some(text) = text else { continue };
            let mut dismiss = false;
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icons::WARNING_CIRCLE).color(color).size(18.0));
                    ui.add(egui::Label::new(RichText::new(&text).color(color)).wrap());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        dismiss = kit::outline_button(ui, "Dismiss").clicked();
                    });
                });
            });
            if dismiss {
                match is_error {
                    true => self.error = None,
                    false => self.hint = None,
                }
            }
            ui.add_space(theme::GAP);
        }
    }

    /// The update and "what's new" dialogs, drawn over the app.
    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(going) = &self.unsaved_ask {
            let answer = close::unsaved(ctx);
            if !matches!(answer, close::Unsaved::Nothing) {
                let going = going.clone();
                self.unsaved_ask = None;
                match answer {
                    close::Unsaved::Save => self.save_settings(),
                    close::Unsaved::Discard => self.discard_settings(),
                    _ => return,
                }
                // A failed save keeps the changes, so stay put.
                if !self.settings_changed() {
                    match going {
                        Some(nav) => self.go(nav),
                        None => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    }
                }
            }
            return; // one dialog at a time
        }
        if let Some(ask) = &mut self.close_ask {
            match close::dialog(ctx, ask, self.recording.is_some()) {
                close::Choice::Nothing => {}
                close::Choice::Cancel => self.close_ask = None,
                close::Choice::Pick(choice, remember) => self.close_chosen(ctx, choice, remember),
            }
            return; // one dialog at a time
        }
        if let Some(install) = &mut self.install {
            match updater::dialog(ctx, install) {
                updater::Action::Nothing => {}
                updater::Action::Close => {
                    // An installed update is no longer on offer; a failed
                    // or cancelled one can be tried again.
                    if install.installed() {
                        self.update = None;
                    }
                    self.install = None;
                }
                updater::Action::Restart => self.restart(ctx),
            }
            return; // one dialog at a time
        }
        // Only once the notes have arrived, so the dialog does not flash
        // up empty.
        if self.notes_rx.is_none() {
            if let Some(whats_new) = &self.whats_new {
                if updater::whats_new_dialog(ctx, whats_new) {
                    self.whats_new = None;
                }
            }
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        let p = theme::pal_ctx(ctx);
        egui::SidePanel::left("nav")
            .exact_width(SIDEBAR_WIDTH)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(p.sidebar)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(14.0, 22.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(icons::FIRE).size(26.0).color(p.accent));
                    ui.label(
                        RichText::new("heatlog")
                            .font(theme::font::heading(24.0))
                            .color(p.text),
                    );
                });
                ui.add_space(22.0);
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    let version = heatlog::update::current_version();
                    let state = match (&self.update, &self.update_checked) {
                        (Some(_), _) => " · update available",
                        (None, Some(Ok(()))) => " · up to date",
                        (None, Some(Err(_))) => " · couldn't check for updates",
                        (None, None) => "",
                    };
                    let version_label = ui.label(
                        RichText::new(format!("v{version}{state}"))
                            .font(theme::font::body(13.0))
                            .color(p.muted),
                    );
                    if let Some(Err(reason)) = &self.update_checked {
                        version_label.on_hover_text(reason);
                    }
                    ui.add_space(6.0);
                    // Theme is in Settings too: on a short window it gives
                    // way, so every page fits without scrolling the list.
                    let nav_h: f32 = (self.nav_items().iter())
                        .map(|item| nav_height(item, false) + 4.0)
                        .sum();
                    if ui.available_height() >= nav_h + 90.0 {
                        if let Some(choice) = kit::segmented(
                            ui,
                            &theme::Choice::ALL,
                            self.theme,
                            ui.available_width(),
                        ) {
                            self.set_theme(ctx, choice);
                        }
                        ui.add_space(2.0);
                        kit::eyebrow(ui, "Theme");
                        ui.add_space(12.0);
                    }
                    if let Some(status) = self.status_text() {
                        let status = status.to_string();
                        ui.add(
                            egui::Label::new(
                                RichText::new(status)
                                    .font(theme::font::body(13.0))
                                    .color(p.muted.gamma_multiply(self.status_alpha())),
                            )
                            .wrap(),
                        );
                        ui.add_space(8.0);
                    }
                    if self.recording.is_some() {
                        self.recording_card(ui);
                    }
                    // The pages fill what is left above, and scroll when a
                    // short window has too little room for them all.
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("nav")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let compact = ui.available_height() < nav_h;
                                let mut clicked = None;
                                for item in self.nav_items() {
                                    let selected = self.view.is_none() && self.page == item.page
                                        || (self.view.is_some() && item.page == Page::Recordings);
                                    if nav_item(ui, selected, &item, compact) {
                                        clicked = Some(item.page);
                                    }
                                    ui.add_space(4.0);
                                }
                                if let Some(page) = clicked {
                                    self.go(Nav::Page(page));
                                }
                            });
                    });
                });
            });
    }

    /// Shown in the sidebar while recording, on every page.
    fn recording_card(&mut self, ui: &mut egui::Ui) {
        let p = theme::pal(ui);
        let Some(rec) = &self.recording else {
            return;
        };
        let pulse = ((ui.input(|i| i.time) * 3.5).sin() * 0.5 + 0.5) as f32;
        let elapsed = fmt_time(rec.started.elapsed().as_secs());
        let game = rec.game.as_deref().map(names::display_name);
        let mut stop = false;
        egui::Frame::none()
            .fill(p.card)
            .stroke(egui::Stroke::new(1.0_f32, p.record))
            .rounding(theme::CONTROL_ROUNDING + 2.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("\u{25CF}")
                            .size(14.0)
                            .color(p.record.gamma_multiply(0.45 + 0.55 * pulse)),
                    );
                    ui.label(RichText::new("Recording").font(theme::font::medium(14.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(elapsed).font(theme::font::mono(13.0)));
                    });
                });
                if let Some(game) = game {
                    kit::clipped(ui, kit::muted(ui, game));
                }
                stop = kit::primary_button(
                    ui,
                    &format!("{}  Stop", icons::STOP),
                    egui::vec2(ui.available_width(), 32.0),
                )
                .clicked();
            });
        if stop {
            self.send(worker::Cmd::Stop);
        }
        ui.add_space(12.0);
    }

    fn nav_items(&self) -> Vec<NavItem<'_>> {
        let latest = self.latest.as_ref();
        let cpu_sub = latest.map(|s| match s.cpu_temp_c {
            Some(t) => format!("{:.0}% · {t:.0} °C", s.cpu.usage_pct),
            None => format!("{:.0}% usage", s.cpu.usage_pct),
        });
        let gpu_sub = match latest.and_then(|s| s.gpu.as_ref()) {
            Some(gpu) => Some(match gpu.temp_c {
                Some(temp) => format!("{}% · {temp} °C", gpu.util_pct),
                None => format!("{}% usage", gpu.util_pct),
            }),
            None => Some("not detected".to_string()),
        };
        let ram_total = self.info.as_ref().map(|i| i.ram_total_mib).unwrap_or(0) as f64 / 1024.0;
        let mem_sub = latest.map(|s| {
            let used = s.ram_used_mib as f64 / 1024.0;
            if ram_total > 0.0 {
                format!("{used:.1}/{ram_total:.1} GB")
            } else {
                format!("{used:.1} GB")
            }
        });
        let count = self.recordings.rows.len();
        vec![
            NavItem::plain(Page::Overview, icons::GAUGE, "Overview"),
            NavItem {
                page: Page::Cpu,
                icon: icons::CPU,
                title: "CPU",
                sub: cpu_sub,
                graph: Some((&self.hist.cpu_pct, 100.0)),
            },
            NavItem {
                page: Page::Gpu,
                icon: icons::GRAPHICS_CARD,
                title: "GPU",
                sub: gpu_sub,
                graph: (!self.hist.gpu_util_pct.is_empty())
                    .then_some((&self.hist.gpu_util_pct, 100.0)),
            },
            NavItem {
                page: Page::Memory,
                icon: icons::MEMORY,
                title: "Memory",
                sub: mem_sub,
                graph: Some((&self.hist.ram_gb, ram_total.max(1.0))),
            },
            NavItem::plain(Page::Library, icons::GAME_CONTROLLER, "Library"),
            NavItem::plain(Page::Optimise, icons::LIGHTNING, "Optimise"),
            NavItem {
                page: Page::Recordings,
                icon: icons::LIST_BULLETS,
                title: "Recordings",
                sub: Some(format!("{count} saved")),
                graph: None,
            },
            NavItem::plain(Page::Settings, icons::GEAR_SIX, "Settings"),
        ]
    }
}

const SIDEBAR_WIDTH: f32 = 248.0;

struct NavItem<'a> {
    page: Page,
    icon: &'static str,
    title: &'static str,
    sub: Option<String>,
    graph: Option<(&'a VecDeque<f64>, f64)>,
}

impl NavItem<'_> {
    fn plain(page: Page, icon: &'static str, title: &'static str) -> Self {
        Self {
            page,
            icon,
            title,
            sub: None,
            graph: None,
        }
    }
}

/// One sidebar row, painted directly: icon, title, a live value, and a
/// small graph on the right. Text that does not fit ends in "...".
/// The height of a sidebar row; `compact` for a short window.
fn nav_height(item: &NavItem, compact: bool) -> f32 {
    match (item.sub.is_some(), compact) {
        (true, false) => 60.0,
        (true, true) => 50.0,
        (false, _) => 46.0,
    }
}

fn nav_item(ui: &mut egui::Ui, selected: bool, item: &NavItem, compact: bool) -> bool {
    use theme::font;
    let p = theme::pal(ui);
    let height = nav_height(item, compact);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, theme::CONTROL_ROUNDING + 2.0, p.raised);
    } else if response.hovered() {
        painter.rect_filled(
            rect,
            theme::CONTROL_ROUNDING + 2.0,
            p.raised.gamma_multiply(0.6),
        );
    }
    let graph_w = if item.graph.is_some() { 64.0 } else { 0.0 };
    let text_left = rect.left() + 46.0;
    let text_w = rect.right() - 12.0 - graph_w - 8.0 - text_left;
    painter.text(
        egui::pos2(rect.left() + 24.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        item.icon,
        egui::FontId::proportional(20.0),
        if selected { p.text } else { p.muted },
    );
    let elided = |text: &str, font: egui::FontId, color: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_w.max(10.0));
        ui.painter().layout_job(job)
    };
    let title = elided(item.title, font::medium(15.0), p.text);
    match &item.sub {
        Some(sub) => {
            let sub = elided(sub, font::mono(12.5), p.muted);
            painter.galley(egui::pos2(text_left, rect.center().y - 19.0), title, p.text);
            painter.galley(egui::pos2(text_left, rect.center().y + 3.0), sub, p.muted);
        }
        None => {
            let y = rect.center().y - title.size().y / 2.0;
            painter.galley(egui::pos2(text_left, y), title, p.text);
        }
    }
    if let Some((data, y_max)) = item.graph {
        let graph = egui::Rect::from_min_size(
            egui::pos2(rect.right() - 12.0 - graph_w, rect.center().y - 12.0),
            egui::vec2(graph_w, 24.0),
        );
        kit::spark(
            ui.painter(),
            graph,
            data.iter().copied(),
            HISTORY,
            y_max,
            p.accent,
            0.35,
        );
    }
    response.clicked()
}

/// Turns the start-up screen into the main window: framed, resizable,
/// full size and centred on the same monitor.
fn open_main_window(ctx: &egui::Context) {
    use egui::ViewportCommand as V;
    let size = egui::vec2(1280.0, 800.0);
    ctx.send_viewport_cmd(V::Decorations(true));
    ctx.send_viewport_cmd(V::Resizable(true));
    // Below this the sidebar and one column of cards stop fitting.
    ctx.send_viewport_cmd(V::MinInnerSize(egui::vec2(880.0, 600.0)));
    ctx.send_viewport_cmd(V::InnerSize(size));
    if let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) {
        let at = ((monitor - size) / 2.0).max(egui::Vec2::ZERO);
        ctx.send_viewport_cmd(V::OuterPosition(at.to_pos2()));
    }
    ctx.request_repaint();
}

/// The sources the start-up screen lists, e.g. "PawnIO, NVIDIA, Windows".
fn sensors_found(info: &worker::Info) -> String {
    let gpu = info.gpu.as_ref().map(|g| match g.source {
        "NVML" => "NVIDIA",
        other => other,
    });
    let mut found: Vec<&str> = info.cpu_temp_source.into_iter().chain(gpu).collect();
    if !found.contains(&"Windows") {
        found.push("Windows");
    }
    found.join(", ")
}

/// A failed update check in a few words, for the start-up screen.
fn short_reason(error: &str) -> String {
    let e = error.to_ascii_lowercase();
    if ["dns", "resolve", "connect", "timed out", "network"]
        .iter()
        .any(|w| e.contains(w))
    {
        "no internet connection".to_string()
    } else {
        "could not reach GitHub".to_string()
    }
}

/// Asks GitHub for a newer release, off the UI thread. Opt-out via
/// settings; nothing else here ever reaches the internet.
fn spawn_update_check(
    cfg: &heatlog::config::Config,
    ctx: egui::Context,
) -> Receiver<Result<Option<heatlog::update::Available>, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    if cfg.check_updates {
        let prereleases = cfg.include_prereleases;
        std::thread::spawn(move || {
            let answer = heatlog::update::check(prereleases).map_err(|e| format!("{e:#}"));
            let _ = tx.send(answer);
            ctx.request_repaint();
        });
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::Status;
    use std::time::{Duration, Instant};

    #[test]
    fn a_status_line_stops_claiming_a_state_the_app_has_left() {
        let status = Status::new("Starting LibreHardwareMonitor...".to_string());
        let now = Instant::now();
        assert_eq!(status.get(now), Some("Starting LibreHardwareMonitor..."));
        assert_eq!(
            status.get(now + Duration::from_secs(2)),
            Some("Starting LibreHardwareMonitor...")
        );
        assert_eq!(status.alpha(now + Duration::from_secs(2)), 1.0);
        // Fading, and asking to be drawn again soon so the fade happens.
        let fading = now + Duration::from_millis(3600);
        assert!(status.alpha(fading) < 0.6);
        assert_eq!(status.repaint_in(fading), Some(Duration::from_millis(50)));
        assert_eq!(status.get(now + Duration::from_secs(30)), None);
        assert_eq!(status.repaint_in(now + Duration::from_secs(30)), None);
    }
}
