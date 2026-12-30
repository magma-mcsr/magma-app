//! The main window: a custom title bar (local page) above the website, plus a settings
//! panel (local page) that slides over the website's right edge.
//!
//! The website is loaded as a separate webview with no IPC access. Only the local pages
//! (title bar and panel) can call native commands.
//!
//! Closing the window to the tray destroys it, website included, so an app that only
//! syncs in the background does not keep a browser engine in memory. Reopening rebuilds
//! the window on the last page, with the same size and position.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::WebviewBuilder;
use tauri::window::WindowBuilder;
use tauri::{App, AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Webview, WebviewUrl, Window, WindowEvent};

use crate::settings::{Settings, Store};
use crate::sync::{Engine, Live, Phase};

pub const SITE_URL: &str = "https://magmamcsr.com";
/// Title bar height and panel width in logical pixels.
const TITLEBAR_HEIGHT: f64 = 36.0;
pub const TITLEBAR_LABEL: &str = "titlebar";
pub const PANEL_LABEL: &str = "panel";
/// A card over the website: "Update required" or "What's new" (notice.html).
const NOTICE_LABEL: &str = "notice";

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Notice {
    /// The server no longer accepts this version: update or quit, no way to close it.
    Required,
    /// What changed in this version.
    WhatsNew,
}

/// Which notice is showing, for the notice page when it loads.
#[derive(Default)]
pub struct NoticeState(Mutex<Option<Notice>>);
pub(crate) const SITE_LABEL: &str = "site";

/// Whether the app view (Replays, or Settings) is showing instead of the website.
#[derive(Default)]
pub struct PanelState(AtomicBool);

/// Which page the app view shows: "replays" (the Replays tab) or "settings" (the gear, with About).
pub struct PanelPage(Mutex<&'static str>);
impl Default for PanelPage {
    fn default() -> Self {
        Self(Mutex::new("replays"))
    }
}

/// The last file the website downloaded, shown in the title bar until it is opened.
#[derive(Default)]
pub struct LastDownload(Mutex<Option<std::path::PathBuf>>);

/// What to restore when the window is opened again after being closed to the tray.
#[derive(Default)]
pub struct WindowMemory(Mutex<Remembered>);

#[derive(Default, Clone)]
struct Remembered {
    /// Last page on the Magma website.
    url: Option<String>,
    position: Option<PhysicalPosition<i32>>,
    /// The normal (not maximized) size. On Windows of the whole window, elsewhere of its inside.
    size: Option<PhysicalSize<u32>>,
    maximized: bool,
}

pub fn setup(app: &mut App) -> tauri::Result<()> {
    build_tray(app)?;
    // Started at login: stay in the tray. The window, and the website in it, is only
    // created when the user opens it.
    if !crate::packaged::started_at_login() {
        open_main(app.handle())?;
    }
    Ok(())
}

fn open_main(app: &AppHandle) -> tauri::Result<()> {
    let remembered = app.state::<WindowMemory>().0.lock().expect("window memory").clone();
    let site_url = remembered.url.as_deref().and_then(|u| u.parse().ok()).unwrap_or_else(|| SITE_URL.parse().expect("valid URL"));
    // A notice to show over the website first ("Update required", or "What's new" once after an
    // update). Without one the window opens on Replays. Decided before the title bar and panel
    // load, so whenever they ask they hear the right tab; the event sent when it is shown can
    // arrive before they listen.
    let notice = if app.state::<Engine>().live().update_required {
        Some(Notice::Required)
    } else if app.state::<crate::update::Updates>().take_updated() {
        Some(Notice::WhatsNew)
    } else {
        None
    };
    app.state::<PanelState>().0.store(notice.is_none(), Ordering::Relaxed);
    *app.state::<PanelPage>().0.lock().expect("panel page") = "replays";

    let window = WindowBuilder::new(app, "main")
        .title("Magma MCSR")
        .inner_size(1280.0, 800.0)
        .min_inner_size(480.0, 500.0)
        // Never larger than the screen: at 200% scaling 1280x800 can be, which would put the
        // title bar's buttons out of reach.
        .prevent_overflow()
        .decorations(false)
        .visible(false)
        .build()?;
    let position = remembered.position.filter(|p| on_a_monitor(app, *p));
    restore_geometry(&window, position, remembered.size);
    if remembered.maximized {
        #[cfg(windows)]
        if let (Some(position), Some(size)) = (position, remembered.size) {
            crate::placement::set_normal_rect(&window, position, size);
        }
        let _ = window.maximize();
    }

    let size = window.inner_size()?.to_logical::<f64>(window.scale_factor()?);
    let content_h = (size.height - TITLEBAR_HEIGHT).max(0.0);
    let bar = window.add_child(
        WebviewBuilder::new(TITLEBAR_LABEL, WebviewUrl::App("titlebar.html".into())),
        LogicalPosition::new(0.0, 0.0),
        LogicalSize::new(size.width, TITLEBAR_HEIGHT),
    )?;
    let site = window.add_child(
        // Let files dropped on the website reach the page itself (the Run Analyzer takes
        // dropped worlds), as in a browser. The app does nothing with dropped files.
        WebviewBuilder::new(SITE_LABEL, WebviewUrl::External(site_url))
            .disable_drag_drop_handler()
            .on_new_window(new_window_handler(app.clone()))
            .on_download(download_handler(app.clone()))
            .initialization_script(REMEMBER_POINTER_JS)
            .user_agent(&site_user_agent())
            .on_navigation(navigation_handler(app.clone())),
        LogicalPosition::new(0.0, TITLEBAR_HEIGHT),
        LogicalSize::new(size.width, content_h),
    )?;
    // The app's own view (the "Replays" tab). Added last so it sits on top of the website, which stays
    // loaded underneath while the app is shown.
    let panel = window.add_child(
        // Tauri intercepts drag events for file drops on Windows, which breaks HTML
        // drag-and-drop (used to reorder players). The app view never takes file drops.
        WebviewBuilder::new(PANEL_LABEL, WebviewUrl::App("panel.html".into()))
            .disable_drag_drop_handler()
            .background_color(tauri::window::Color(18, 18, 20, 255)),
        LogicalPosition::new(0.0, TITLEBAR_HEIGHT),
        LogicalSize::new(size.width, content_h),
    )?;
    panel.hide()?;
    #[cfg(target_os = "linux")]
    for webview in [&bar, &site, &panel] {
        crate::linux_layout::adopt(webview);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = &bar;

    let handle = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
            if let Some(w) = handle.get_window("main") {
                layout(&handle, &w);
                let _ = handle.emit_to(TITLEBAR_LABEL, "window-maximized", w.is_maximized().unwrap_or(false));
            }
            // Entering or leaving fullscreen resizes the window before the window reports
            // its new fullscreen state, so lay out once more after it settles.
            let later = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(150));
                let again = later.clone();
                let _ = later.run_on_main_thread(move || {
                    if let Some(w) = again.get_window("main") {
                        layout(&again, &w);
                    }
                });
            });
        }
        // The window is destroyed; sync keeps running (see the exit handling in lib.rs).
        WindowEvent::CloseRequested { .. } => {
            if let Some(w) = handle.get_window("main") {
                remember_geometry(&handle, &w);
            }
            handle.state::<PanelState>().0.store(false, Ordering::Relaxed);
            #[cfg(target_os = "linux")]
            {
                let settings = handle.state::<Store>().get();
                if settings.run_in_tray && !settings.tray_notice_shown {
                    crate::notify::still_running(&handle);
                }
            }
        }
        _ => {}
    });

    watch_location(app.clone(), site);
    window.show()?;
    let _ = window.set_focus();

    // The app opens on Replays: people install it to keep their replays, and the website is a
    // second tab (on first run, Replays starts with setting up sync). A notice comes first: shown
    // over the website, it would be hidden behind Replays (0.2.0 opened on Replays after an update
    // with "What's new" out of sight).
    match notice {
        Some(n) => show_notice(app, n),
        None => show_page(app, "replays"),
    }
    Ok(())
}

fn remember_geometry(app: &AppHandle, window: &Window) {
    let memory = app.state::<WindowMemory>();
    let mut m = memory.0.lock().expect("window memory");
    m.maximized = window.is_maximized().unwrap_or(false);
    // A maximized or minimized window reports the wrong size; keep the last normal one.
    if !m.maximized && !window.is_minimized().unwrap_or(false) {
        #[cfg(windows)]
        let size = window.outer_size();
        #[cfg(not(windows))]
        let size = window.inner_size();
        m.size = size.ok();
        m.position = window.outer_position().ok();
    }
    // Windows knows the size a maximized window goes back to.
    #[cfg(windows)]
    if m.maximized {
        if let Some((position, size)) = crate::placement::normal_rect(window) {
            m.size = Some(size);
            m.position = Some(position);
        }
    }
}

/// Give the window the size and position it had. Both are of the whole window on Windows, set
/// directly: Tauri's calls count a title bar this window does not have, and return before the
/// change is made, so maximizing right after them would lose it.
fn restore_geometry(window: &Window, position: Option<PhysicalPosition<i32>>, size: Option<PhysicalSize<u32>>) {
    #[cfg(windows)]
    match size {
        Some(size) => crate::placement::set_outer_rect(window, position, size),
        None => crate::placement::fit_work_area(window),
    }
    #[cfg(not(windows))]
    {
        if let Some(size) = size {
            let _ = window.set_size(size);
        }
        if let Some(position) = position {
            let _ = window.set_position(position);
        }
    }
}

/// A saved position is only used if it is still on a connected monitor.
fn on_a_monitor(app: &AppHandle, p: PhysicalPosition<i32>) -> bool {
    app.available_monitors().unwrap_or_default().iter().any(|m| {
        let (pos, size) = (m.position(), m.size());
        p.x >= pos.x && p.y >= pos.y && p.x < pos.x + size.width as i32 && p.y < pos.y + size.height as i32
    })
}

/// Links that open a new window or tab on the website:
/// - other Magma pages open in this window, like a single-tab browser
/// - small popup windows from Magma itself (sized with window.open features) stay popups
/// - everything else opens in the user's default browser
fn new_window_handler(app: AppHandle) -> impl Fn(tauri::Url, tauri::webview::NewWindowFeatures) -> tauri::webview::NewWindowResponse<tauri::Wry> + Send + 'static {
    use tauri::webview::NewWindowResponse;
    move |url, features| {
        let magma = url.host_str().is_some_and(|h| h == "magmamcsr.com" || h.ends_with(".magmamcsr.com"));
        if magma && features.size().is_some() {
            return NewWindowResponse::Allow;
        }
        if magma {
            if let Some(site) = app.get_webview(SITE_LABEL) {
                let _ = site.navigate(url);
            }
        } else {
            open_externally(&app, &url);
        }
        NewWindowResponse::Deny
    }
}

/// The website's user agent: exactly what Edge sends on Windows, or a WebKitGTK browser on
/// Linux (Google sign-in and other sites expect a normal browser), plus `MagmaApp/<version>`
/// so Magma can tell app visits apart.
fn site_user_agent() -> String {
    // Linux shows the website with WebKitGTK, not WebView2: say so in the format WebKitGTK
    // browsers use (GNOME Web), or the site would see "Chrome 2 on Windows" (webview_version()
    // is the WebKitGTK version there).
    #[cfg(target_os = "linux")]
    return format!(
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 \
         Safari/605.1.15 MagmaApp/{}",
        env!("CARGO_PKG_VERSION")
    );
    #[cfg(not(target_os = "linux"))]
    {
        let major = tauri::webview_version()
            .ok()
            .and_then(|v| v.split('.').next().map(str::to_owned))
            .filter(|m| m.parse::<u32>().is_ok())
            .unwrap_or_else(|| "140".into());
        format!(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0 MagmaApp/{}",
            env!("CARGO_PKG_VERSION")
        )
    }
}

/// Runs in the website: remembers only where the user last pressed, so a download can
/// fly from there into the title bar. Nothing is sent anywhere.
const REMEMBER_POINTER_JS: &str = r#"
addEventListener("pointerdown", (e) => { window.__magmaLastPointer = { x: e.clientX, y: e.clientY }; }, true);
"#;

/// Runs in the website: a small tag with the file name flies from the last press up to
/// the title bar, where the download notice is.
const DOWNLOAD_FLY_JS: &str = r##"
((targetX, name) => {
  const from = window.__magmaLastPointer || { x: innerWidth / 2, y: innerHeight / 2 };
  const tag = document.createElement("div");
  tag.textContent = name;
  Object.assign(tag.style, {
    position: "fixed", left: from.x + "px", top: from.y + "px", zIndex: "2147483647",
    pointerEvents: "none", padding: "4px 10px", borderRadius: "999px",
    background: "#1a1b1e", border: "1px solid #3a3b40", color: "#f2f2f4",
    font: "12px system-ui, sans-serif", whiteSpace: "nowrap", maxWidth: "200px",
    overflow: "hidden", textOverflow: "ellipsis", boxShadow: "0 4px 16px rgba(0,0,0,.45)",
  });
  document.documentElement.appendChild(tag);
  const dx = targetX - from.x, dy = -14 - from.y;
  const at = (x, y, s) => "translate(calc(-50% + " + x + "px), calc(-50% + " + y + "px)) scale(" + s + ")";
  tag.animate(
    [
      { transform: at(0, 0, 1), opacity: 1 },
      { transform: at(dx * 0.45, dy * 0.45 - 60, 0.95), opacity: 1, offset: 0.45 },
      { transform: at(dx, dy, 0.6), opacity: 0 },
    ],
    { duration: 550, easing: "cubic-bezier(.45,0,.25,1)" },
  ).onfinish = () => tag.remove();
})
"##;

/// Downloads from the website go to the usual Downloads folder. There is no browser
/// download bar, so the title bar shows the finished file instead.
fn download_handler(app: AppHandle) -> impl Fn(Webview, tauri::webview::DownloadEvent<'_>) -> bool + Send + Sync + 'static {
    use tauri::webview::DownloadEvent;
    let file_name = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    move |_, event| {
        match event {
            DownloadEvent::Requested { destination, .. } => {
                let _ = app.emit_to(TITLEBAR_LABEL, "download-started", file_name(destination));
            }
            DownloadEvent::Finished { path, success, .. } => {
                let name = path.as_deref().map(file_name).unwrap_or_default();
                if success {
                    *app.state::<LastDownload>().0.lock().expect("last download") = path;
                }
                let _ = app.emit_to(TITLEBAR_LABEL, "download-finished", serde_json::json!({ "name": name, "success": success }));
            }
            _ => {}
        }
        true
    }
}

/// Only these kinds of links are ever handed to the system. Anything else (file:, ms-*,
/// custom app schemes) is ignored, so a link on the website can never open local files
/// or launch programs.
fn open_externally(app: &AppHandle, url: &tauri::Url) {
    if !matches!(url.scheme(), "http" | "https" | "mailto") {
        log!("[shell] ignored link with scheme {}", url.scheme());
        return;
    }
    use tauri_plugin_opener::OpenerExt;
    if let Err(e) = app.opener().open_url(url.as_str(), None::<&str>) {
        log!("[shell] could not open {url}: {e}");
    }
}

/// Links in the same window: web pages load as usual, mailto: opens the mail app.
fn navigation_handler(app: AppHandle) -> impl Fn(&tauri::Url) -> bool + Send + 'static {
    move |url| {
        if matches!(url.scheme(), "http" | "https" | "about" | "data" | "blob") {
            return true;
        }
        open_externally(&app, url);
        false
    }
}

/// Set a webview's position and size in physical pixels. Linux needs its own placing (see
/// linux_layout.rs); elsewhere Tauri's calls do it.
fn place(webview: &Webview, x: i32, y: i32, size: PhysicalSize<u32>, scale: f64) {
    let _ = webview.set_position(PhysicalPosition::new(x, y));
    let _ = webview.set_size(size);
    #[cfg(target_os = "linux")]
    {
        let logical = |v: f64| (v / scale).round() as i32;
        crate::linux_layout::place(webview, logical(x as f64), logical(y as f64), logical(size.width as f64), logical(size.height as f64));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = scale;
}

/// Title bar on top, website below, panel over the website's right edge.
/// While a video on the website is fullscreen, the website fills the whole window.
fn layout(app: &AppHandle, window: &Window) {
    // A minimized window reports no usable size; it is laid out again when restored.
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) else { return };
    if window.is_fullscreen().unwrap_or(false) {
        for label in [TITLEBAR_LABEL, PANEL_LABEL] {
            if let Some(w) = app.get_webview(label) {
                let _ = w.hide();
            }
        }
        for label in [SITE_LABEL, NOTICE_LABEL] {
            if let Some(w) = app.get_webview(label) {
                place(&w, 0, 0, size, scale);
            }
        }
        return;
    }
    if let Some(bar) = app.get_webview(TITLEBAR_LABEL) {
        let _ = bar.show();
    }
    if app.state::<PanelState>().0.load(Ordering::Relaxed) {
        if let Some(panel) = app.get_webview(PANEL_LABEL) {
            let _ = panel.show();
        }
    }
    let bar_h = ((TITLEBAR_HEIGHT * scale).round() as u32).min(size.height);
    let content_h = size.height - bar_h;
    if let Some(bar) = app.get_webview(TITLEBAR_LABEL) {
        place(&bar, 0, 0, PhysicalSize::new(size.width, bar_h), scale);
    }
    if let Some(site) = app.get_webview(SITE_LABEL) {
        place(&site, 0, bar_h as i32, PhysicalSize::new(size.width, content_h), scale);
    }
    // A notice covers the website, so it is hidden while the app is the view.
    let app_view = app.state::<PanelState>().0.load(Ordering::Relaxed);
    if let Some(notice) = app.get_webview(NOTICE_LABEL) {
        place(&notice, 0, bar_h as i32, PhysicalSize::new(size.width, content_h), scale);
        let _ = if app_view { notice.hide() } else { notice.show() };
    }
    if let Some(panel) = app.get_webview(PANEL_LABEL) {
        place(&panel, 0, bar_h as i32, PhysicalSize::new(size.width, content_h), scale);
    }
}

/// Cover the website with a notice. Without an open window there is nobody to show it
/// to, so nothing happens. "Update required" replaces "What's new", never the other way.
pub fn show_notice(app: &AppHandle, notice: Notice) {
    let Some(window) = app.get_window("main") else { return };
    {
        let state = app.state::<NoticeState>();
        let mut current = state.0.lock().expect("notice");
        if *current == Some(Notice::Required) && notice == Notice::WhatsNew {
            return;
        }
        *current = Some(notice);
    }
    let _ = app.emit_to(TITLEBAR_LABEL, "notice", Some(notice));
    // Rebuilt every time, so the page loads in the right mode.
    if let Some(old) = app.get_webview(NOTICE_LABEL) {
        let _ = old.close();
    }
    {
        let builder = WebviewBuilder::new(NOTICE_LABEL, WebviewUrl::App("notice.html".into()))
            .disable_drag_drop_handler()
            // Same dark as the page, so it does not flash white while loading.
            .background_color(tauri::window::Color(11, 11, 13, 255));
        match window.add_child(builder, LogicalPosition::new(0.0, TITLEBAR_HEIGHT), LogicalSize::new(100.0, 100.0)) {
            #[cfg(target_os = "linux")]
            Ok(notice) => crate::linux_layout::adopt(&notice),
            #[cfg(not(target_os = "linux"))]
            Ok(_) => {}
            Err(e) => {
                log!("[shell] could not show the update notice: {e}");
                return;
            }
        }
    }
    set_panel(app, false);
    layout(app, &window);
}

pub fn set_panel(app: &AppHandle, open: bool) {
    let Some(panel) = app.get_webview(PANEL_LABEL) else { return };
    app.state::<PanelState>().0.store(open, Ordering::Relaxed);
    // Lay out first: a notice over the website makes room for the panel, or takes it back.
    if let Some(w) = app.get_window("main") {
        layout(app, &w);
    }
    if open {
        let _ = panel.show();
        let _ = panel.set_focus();
    } else {
        let _ = panel.hide();
    }
    let _ = app.emit_to(TITLEBAR_LABEL, "panel-open", open);
}

/// Show the app view on one of its pages, and tell the title bar and the app view which.
pub fn show_page(app: &AppHandle, page: &'static str) {
    *app.state::<PanelPage>().0.lock().expect("panel page") = page;
    let _ = app.emit_to(PANEL_LABEL, "panel-page", page);
    let _ = app.emit_to(TITLEBAR_LABEL, "panel-page", page);
    set_panel(app, true);
}

/// A match page on Magma. With the season, the page opens right away instead of looking it up
/// on MCSR Ranked's API first (which shares the API limit with the app's own requests).
pub fn match_path(nickname: &str, match_id: i64, season: Option<i64>) -> String {
    match season {
        Some(s) => format!("/ranked/player/{nickname}/matches/{match_id}?season={s}"),
        None => format!("/ranked/player/{nickname}/matches/{match_id}"),
    }
}

/// Show the window on a match page, opening the window if it was closed to the tray.
pub fn show_match(app: &AppHandle, nickname: &str, match_id: i64, season: Option<i64>) {
    show_main(app);
    if let (Some(site), Ok(url)) = (app.get_webview(SITE_LABEL), format!("{SITE_URL}{}", match_path(nickname, match_id, season)).parse()) {
        let _ = site.navigate(url);
    }
    set_panel(app, false);
}

pub(crate) fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    } else if let Err(e) = open_main(app) {
        log!("[shell] could not open the window: {e}");
    }
}

fn build_tray(app: &App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Magma MCSR", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main").tooltip("Magma MCSR").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, event| match event.id.as_ref() {
        "open" => show_main(app),
        "quit" => crate::update::quit(app),
        _ => {}
    })
    .on_tray_icon_event(|tray, event| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
            show_main(tray.app_handle());
        }
    })
    .build(app)?;
    Ok(())
}

// ---------- sync status (the Replays tab's dot in the title bar, and the app view) ----------

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    /// "setup" | "paused" | "busy" | "warning" | "ready"
    pub state: &'static str,
    pub label: String,
}

pub fn status_for(s: &Settings, live: &Live) -> SyncStatus {
    let status = |state, label: String| SyncStatus { state, label };
    if s.players.is_empty() {
        return status("setup", "Set up replay sync".into());
    }
    if live.update_required {
        return status("warning", "Update required".into());
    }
    if s.paused {
        return status("paused", "Paused".into());
    }
    match live.phase {
        Phase::Checking => status("busy", "Checking for new matches".into()),
        // The 15-second check of the first player's new matches downloads outside a counted round
        // (0.2.0 showed "Downloading 1 of 0")
        Phase::Downloading if live.done >= live.total => status("busy", "Downloading your new match".into()),
        Phase::Downloading if live.expiring > 0 => {
            status("warning", format!("Downloading {} of {} · {} expiring", live.done + 1, live.total, live.expiring))
        }
        Phase::Downloading => status("busy", format!("Downloading {} of {}", live.done + 1, live.total)),
        Phase::Idle if live.pending_uploads > 0 => status("ready", format!("Synced · {} to upload", live.pending_uploads)),
        Phase::Idle => status("ready", "Synced".into()),
    }
}

pub fn broadcast_status(app: &AppHandle, s: &Settings) {
    let status = status_for(s, &app.state::<Engine>().live());
    let _ = app.emit_to(TITLEBAR_LABEL, "sync-status", status.clone());
    let _ = app.emit_to(PANEL_LABEL, "sync-status", status);
}

// ---------- website location ----------

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SiteLocation {
    path: String,
    host: String,
    external: bool,
}

/// The website is a single-page app, so route changes do not fire navigation events.
/// Poll its URL and tell the title bar when it changes.
fn watch_location(app: AppHandle, site: Webview) {
    std::thread::spawn(move || {
        let mut last = String::new();
        let mut was_fullscreen = false;
        // Placement of a window that was maximized when a video went fullscreen, put back
        // when it leaves fullscreen.
        let saved: std::sync::Arc<Mutex<Option<crate::placement::Placement>>> = Default::default();
        let mut tick: u32 = 0;
        loop {
            // Fullscreen is checked often so the switch looks immediate; the URL less often.
            std::thread::sleep(Duration::from_millis(50));
            tick = tick.wrapping_add(1);

            // A video on the website going fullscreen makes the window fullscreen, but a
            // maximized window stays clipped to the work area and reports no resize. Watch
            // the state here and fix the window up when it changes.
            let Some(w) = app.get_window("main") else { break };
            let fullscreen = w.is_fullscreen().unwrap_or(false);
            if fullscreen != was_fullscreen {
                was_fullscreen = fullscreen;
                let handle = app.clone();
                let saved = saved.clone();
                let _ = app.run_on_main_thread(move || {
                    let Some(w) = handle.get_window("main") else { return };
                    let mut saved = saved.lock().expect("placement");
                    // Only Windows needs this; other window managers take a maximized window
                    // fullscreen and back on their own.
                    if cfg!(windows) && fullscreen && w.is_maximized().unwrap_or(false) {
                        // Un-maximize to a monitor-sized window first, so nothing visibly moves.
                        *saved = crate::placement::expand_normal(&w);
                        let _ = w.set_fullscreen(false);
                        let _ = w.unmaximize();
                        let _ = w.set_fullscreen(true);
                    } else if !fullscreen {
                        if let Some(p) = saved.take() {
                            crate::placement::restore(&w, &p);
                        }
                    }
                    layout(&handle, &w);
                });
            }

            if !tick.is_multiple_of(8) {
                continue;
            }
            let Ok(url) = site.url() else { break };
            let current = url.as_str().to_owned();
            if current == last {
                continue;
            }
            last = current;
            let host = url.host_str().unwrap_or_default().to_owned();
            if host.ends_with("magmamcsr.com") {
                app.state::<WindowMemory>().0.lock().expect("window memory").url = Some(last.clone());
            }
            let location = SiteLocation {
                path: url.path().to_owned(),
                external: !host.ends_with("magmamcsr.com"),
                host,
            };
            let _ = app.emit_to(TITLEBAR_LABEL, "site-location", location);
        }
    });
}

// ---------- title bar commands ----------

/// Title bar buttons. Rejected unless the call comes from the title bar webview.
#[tauri::command]
pub fn titlebar(webview: Webview, action: &str) -> Result<(), String> {
    if webview.label() != TITLEBAR_LABEL {
        return Err("not allowed".into());
    }
    let app = webview.app_handle();
    let window = webview.window();
    let site = || app.get_webview(SITE_LABEL).ok_or_else(|| "site webview missing".to_string());
    // While a notice covers the website: "Update required" keeps the website buttons and
    // the panel off (the title bar greys them out). "What's new" closes for the website
    // buttons, which would otherwise act unseen behind it, and makes room for the panel.
    if matches!(action, "back" | "forward" | "reload" | "panel" | "tab-app" | "settings") {
        let notice = *app.state::<NoticeState>().0.lock().expect("notice");
        match notice {
            Some(Notice::Required) => return Ok(()),
            Some(Notice::WhatsNew) if !matches!(action, "panel" | "tab-app" | "settings") => {
                // Closing a webview from a synchronous command can deadlock; do it async.
                let handle = app.clone();
                tauri::async_runtime::spawn(async move { hide_notice(&handle) });
            }
            _ => {}
        }
    }
    let result = match action {
        // The title bar has loaded. A window reopened maximized was so before it could listen.
        "ready" => app.emit_to(TITLEBAR_LABEL, "window-maximized", window.is_maximized().unwrap_or(false)),
        "back" => site()?.eval("history.back()"),
        "forward" => site()?.eval("history.forward()"),
        "reload" => site()?.eval("location.reload()"),
        "panel" => {
            let open = !app.state::<PanelState>().0.load(Ordering::Relaxed);
            set_panel(app, open);
            Ok(())
        }
        "tab-app" => {
            show_page(app, "replays");
            Ok(())
        }
        "settings" => {
            show_page(app, "settings");
            Ok(())
        }
        "tab-site" => {
            set_panel(app, false);
            Ok(())
        }
        "minimize" => window.minimize(),
        "maximize" => match window.is_maximized() {
            Ok(true) => window.unmaximize(),
            _ => window.maximize(),
        },
        "close" => window.close(),
        "drag" => window.start_dragging(),
        "update" => return crate::update::install_ready(app),
        "show-download" => {
            let Some(path) = app.state::<LastDownload>().0.lock().expect("last download").clone() else {
                return Ok(());
            };
            use tauri_plugin_opener::OpenerExt;
            return app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string());
        }
        _ => return Err(format!("unknown action {action}")),
    };
    result.map_err(|e| e.to_string())
}

/// Fly a download tag across the website to the title bar notice at `x` (CSS pixels).
#[tauri::command]
pub fn download_fly(webview: Webview, x: f64, name: String) -> Result<(), String> {
    if webview.label() != TITLEBAR_LABEL {
        return Err("not allowed".into());
    }
    let site = webview.app_handle().get_webview(SITE_LABEL).ok_or("site webview missing")?;
    let name = serde_json::to_string(&name).map_err(|e| e.to_string())?;
    site.eval(format!("{DOWNLOAD_FLY_JS}({x}, {name})")).map_err(|e| e.to_string())
}

fn hide_notice(app: &AppHandle) {
    *app.state::<NoticeState>().0.lock().expect("notice") = None;
    let _ = app.emit_to(TITLEBAR_LABEL, "notice", None::<Notice>);
    if let Some(notice) = app.get_webview(NOTICE_LABEL) {
        let _ = notice.close();
    }
}

#[derive(Serialize)]
pub struct NoticeMode {
    mode: Notice,
    version: &'static str,
}

/// Which notice to show, for the notice page when it loads.
#[tauri::command]
pub fn notice_mode(webview: Webview) -> Result<NoticeMode, String> {
    if webview.label() != NOTICE_LABEL {
        return Err("not allowed".into());
    }
    let mode = (*webview.app_handle().state::<NoticeState>().0.lock().expect("notice")).ok_or("no notice")?;
    Ok(NoticeMode { mode, version: env!("CARGO_PKG_VERSION") })
}

/// The notice's buttons. Async: closing a webview from a synchronous command can deadlock.
#[tauri::command]
pub async fn notice_action(webview: Webview, action: String) -> Result<(), String> {
    if webview.label() != NOTICE_LABEL {
        return Err("not allowed".into());
    }
    let app = webview.app_handle();
    let required = *app.state::<NoticeState>().0.lock().expect("notice") == Some(Notice::Required);
    match action.as_str() {
        "update" if required => crate::update::install_now(app),
        "quit" if required => {
            app.exit(0);
            Ok(())
        }
        "close" if !required => {
            hide_notice(app);
            Ok(())
        }
        "github" => {
            use tauri_plugin_opener::OpenerExt;
            app.opener().open_url("https://github.com/magma-mcsr/magma-app/releases", None::<&str>).map_err(|e| e.to_string())
        }
        _ => Err(format!("action {action} not available here")),
    }
}

/// The notice showing now, for the title bar when it first loads.
#[tauri::command]
pub fn notice_state(webview: Webview) -> Result<Option<Notice>, String> {
    if webview.label() != TITLEBAR_LABEL {
        return Err("not allowed".into());
    }
    Ok(*webview.app_handle().state::<NoticeState>().0.lock().expect("notice"))
}

/// Downloaded update waiting to be installed, for the title bar when it first loads.
#[tauri::command]
pub fn update_status(webview: Webview) -> Result<crate::update::UpdateStatus, String> {
    if webview.label() != TITLEBAR_LABEL {
        return Err("not allowed".into());
    }
    Ok(webview.app_handle().state::<crate::update::Updates>().status())
}

/// Current sync status, for the title bar and panel when they first load.
/// Whether the app view is showing and on which page, for a title bar or app view that loads
/// after the app opened on it.
#[derive(serde::Serialize)]
pub struct AppView {
    open: bool,
    page: &'static str,
}

#[tauri::command]
pub fn app_view_open(webview: Webview) -> Result<AppView, String> {
    if webview.label() != TITLEBAR_LABEL && webview.label() != PANEL_LABEL {
        return Err("not allowed".into());
    }
    let app = webview.app_handle();
    Ok(AppView {
        open: app.state::<PanelState>().0.load(Ordering::Relaxed),
        page: *app.state::<PanelPage>().0.lock().expect("panel page"),
    })
}

#[tauri::command]
pub fn sync_status(webview: Webview, store: tauri::State<'_, Store>) -> Result<SyncStatus, String> {
    if webview.label() != TITLEBAR_LABEL && webview.label() != PANEL_LABEL {
        return Err("not allowed".into());
    }
    Ok(status_for(&store.get(), &webview.app_handle().state::<Engine>().live()))
}
