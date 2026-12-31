//! A desktop notification when a match the first listed player just finished is analyzed.
//! Only those matches: with many players listed, anything else would notify all the time.
//! Clicking it opens the app on that match.

use tauri::AppHandle;

/// Show "Analysis ready" for a match; a click shows the window on the match page.
pub fn analysis_ready(app: &AppHandle, nickname: &str, match_id: i64, season: Option<i64>, summary: &str) {
    #[cfg(windows)]
    {
        use tauri_winrt_notification::Toast;
        // An installed app has its own identity (the installer's shortcut, or the package); a
        // development build has none, so Windows only shows notifications that borrow PowerShell's.
        let packaged_id = crate::packaged::app_user_model_id();
        let app_id = match &packaged_id {
            Some(id) => id.as_str(),
            None if cfg!(debug_assertions) => Toast::POWERSHELL_APP_ID,
            None => "com.magmamcsr.app",
        };
        let handle = app.clone();
        let nickname = nickname.to_owned();
        let shown = Toast::new(app_id)
            .title("Analysis ready")
            .text1(summary)
            .text2("Click to open it on Magma")
            .on_activated(move |_| {
                let app = handle.clone();
                let nickname = nickname.clone();
                let _ = handle.run_on_main_thread(move || crate::shell::show_match(&app, &nickname, match_id, season));
                Ok(())
            })
            .show();
        if let Err(e) = shown {
            log!("[notify] {e}");
        }
    }
    // Linux: the freedesktop notification service that desktop environments provide. Waiting for
    // the click blocks, so it waits on its own thread.
    #[cfg(target_os = "linux")]
    {
        let handle = app.clone();
        let nickname = nickname.to_owned();
        let summary = summary.to_owned();
        std::thread::spawn(move || {
            let shown = notify_rust::Notification::new()
                .appname("Magma MCSR")
                .summary("Analysis ready")
                .body(&format!("{summary}\nClick to open it on Magma"))
                .action("default", "Open")
                .show();
            match shown {
                Ok(notification) => notification.wait_for_action(|action| {
                    if action == "default" {
                        let app = handle.clone();
                        let _ = handle.run_on_main_thread(move || crate::shell::show_match(&app, &nickname, match_id, season));
                    }
                }),
                Err(e) => log!("[notify] {e}"),
            }
        });
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = (app, nickname, match_id, season, summary);
}

/// Linux: the first time the window is closed to the tray, say that the app is still running.
/// Plain GNOME (Fedora, for one) shows no tray icon, so without this the app would seem gone.
/// Opening the app again shows the window (single instance, see lib.rs).
#[cfg(target_os = "linux")]
pub fn still_running(app: &AppHandle) {
    use tauri::Manager;
    let app = app.clone();
    std::thread::spawn(move || {
        // Once the window is gone: GNOME may not show a banner for the app that has the focus.
        std::thread::sleep(std::time::Duration::from_secs(1));
        let shown = notify_rust::Notification::new()
            .appname("Magma MCSR")
            .summary("Magma MCSR is still running")
            // GNOME's banner shows only the first line, so how to get the window back comes first.
            .body("Open Magma MCSR again to see the window. Your replays keep syncing in the background. To quit, use the tray icon, or turn off \"Keep running in the tray\" in Settings and close the window.")
            .show();
        match shown {
            // Only once it was really shown; without a notification service, try again next time.
            Ok(_) => {
                let _ = app.state::<crate::settings::Store>().update(|s| s.tray_notice_shown = true);
            }
            Err(e) => log!("[notify] {e}"),
        }
    });
}
