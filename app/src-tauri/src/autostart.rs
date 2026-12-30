//! Starting the app at login, hidden in the tray (`--background`).
//!
//! Windows: a value under HKCU\Software\Microsoft\Windows\CurrentVersion\Run.
//! Written here rather than with a plugin so the program path is quoted. The install
//! folder ("Magma MCSR") contains a space, and an unquoted path makes Windows try other
//! programs first (C:\...\Local\Magma.exe), a known way to hijack startup entries.
//!
//! The Microsoft Store package cannot use that entry, which Windows ignores for packaged apps.
//! It declares a startup task in its manifest instead, and Windows keeps the on/off state. The
//! user can also change that state in Windows Settings or Task Manager, and then only they can
//! turn it back on.
//!
//! Linux: a `.desktop` file in `~/.config/autostart`, the XDG autostart folder that desktop
//! environments read at login. An AppImage runs from a temporary mount that changes every start,
//! so the entry points at the AppImage file itself (`$APPIMAGE`), not at the running program.

pub use imp::{disable, enable};

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "Magma MCSR";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Id of the startup task in the package manifest.
    const STARTUP_TASK: &str = "MagmaStartup";

    fn startup_task() -> Result<windows::ApplicationModel::StartupTask, String> {
        windows::ApplicationModel::StartupTask::GetAsync(&windows::core::HSTRING::from(STARTUP_TASK))
            .and_then(|task| task.join())
            .map_err(|e| e.to_string())
    }

    fn enable_packaged() -> Result<(), String> {
        use windows::ApplicationModel::StartupTaskState;
        let state = startup_task()?.RequestEnableAsync().and_then(|s| s.join()).map_err(|e| e.to_string())?;
        match state {
            StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => Ok(()),
            _ => Err("Windows has this turned off. Turn on Magma MCSR in Settings > Apps > Startup.".into()),
        }
    }

    /// Start the app at login, hidden in the tray (`--background`).
    pub fn enable() -> Result<(), String> {
        if crate::packaged::is_packaged() {
            return enable_packaged();
        }
        // A development build shares its settings with the installed app; never point the
        // startup entry at it.
        if cfg!(debug_assertions) {
            log!("[autostart] development build: startup entry left unchanged");
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let command = wide(&format!("\"{}\" --background", exe.display()));
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                wide(VALUE_NAME).as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        };
        if status == ERROR_SUCCESS { Ok(()) } else { Err(format!("could not write the startup entry (error {status})")) }
    }

    pub fn disable() -> Result<(), String> {
        if crate::packaged::is_packaged() {
            return startup_task()?.Disable().map_err(|e| e.to_string());
        }
        if cfg!(debug_assertions) {
            log!("[autostart] development build: startup entry left unchanged");
            return Ok(());
        }
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(VALUE_NAME).as_ptr()) };
        // Already gone is fine.
        if status == ERROR_SUCCESS || status == 2 { Ok(()) } else { Err(format!("could not remove the startup entry (error {status})")) }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::path::PathBuf;

    const FILE_NAME: &str = "magma-mcsr.desktop";

    fn entry_path() -> Result<PathBuf, String> {
        let config = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            Some(dir) => PathBuf::from(dir),
            None => PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?).join(".config"),
        };
        Ok(config.join("autostart").join(FILE_NAME))
    }

    /// The program to start: the AppImage file when running from one, otherwise this program.
    fn program() -> Result<PathBuf, String> {
        if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(appimage));
        }
        std::env::current_exe().map_err(|e| e.to_string())
    }

    /// Quotes an argument for the Exec key of a desktop entry (Desktop Entry Specification,
    /// "The Exec key"): inside double quotes, `"`, `` ` ``, `$` and `\` take a backslash.
    fn quote(arg: &str) -> String {
        let mut out = String::from("\"");
        for c in arg.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
        out
    }

    pub fn enable() -> Result<(), String> {
        // A development build shares its settings with the installed app; never point the
        // startup entry at it.
        if cfg!(debug_assertions) {
            log!("[autostart] development build: startup entry left unchanged");
            return Ok(());
        }
        let program = program()?;
        let program = program.to_str().ok_or("the program path is not valid UTF-8")?;
        let path = entry_path()?;
        std::fs::create_dir_all(path.parent().ok_or("no autostart folder")?).map_err(|e| e.to_string())?;
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Magma MCSR\nComment=Uploads your MCSR Ranked replays in the background\nExec={} --background\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            quote(program)
        );
        std::fs::write(&path, entry).map_err(|e| format!("could not write the startup entry: {e}"))
    }

    pub fn disable() -> Result<(), String> {
        if cfg!(debug_assertions) {
            log!("[autostart] development build: startup entry left unchanged");
            return Ok(());
        }
        match std::fs::remove_file(entry_path()?) {
            Ok(()) => Ok(()),
            // Already gone is fine.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("could not remove the startup entry: {e}")),
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn quotes_exec_arguments() {
            assert_eq!(super::quote("/home/a b/Magma.AppImage"), "\"/home/a b/Magma.AppImage\"");
            assert_eq!(super::quote("/x/$y`z\"\\"), "\"/x/\\$y\\`z\\\"\\\\\"");
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub fn enable() -> Result<(), String> {
        Err("Starting at login is not supported on this system yet.".into())
    }

    pub fn disable() -> Result<(), String> {
        Ok(())
    }
}
