//! Windows window placement, used so a maximized window can go fullscreen and come
//! back without visibly shrinking in between. Other systems' window managers handle a
//! maximized window going fullscreen themselves, so there this does nothing.

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        MONITOR_DEFAULTTOPRIMARY,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, SetWindowPlacement, WINDOWPLACEMENT};

    /// A window's placement (maximized or not, and its normal size and position).
    #[derive(Clone, Copy)]
    pub struct Placement(WINDOWPLACEMENT);

    // Only touched on the main thread; the raw handle inside is just an id.
    unsafe impl Send for Placement {}

    fn hwnd(window: &tauri::Window) -> Option<HWND> {
        window.hwnd().ok().map(|h| h.0 as HWND)
    }

    fn monitor_info(monitor: windows_sys::Win32::Graphics::Gdi::HMONITOR) -> Option<MONITORINFO> {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then_some(info)
    }

    /// Remember the current placement, then make the window's normal (restored) size
    /// cover its whole monitor, so un-maximizing it does not visibly shrink it.
    pub fn expand_normal(window: &tauri::Window) -> Option<Placement> {
        let hwnd = hwnd(window)?;
        let mut original = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if unsafe { GetWindowPlacement(hwnd, &mut original) } == 0 {
            return None;
        }
        let screen = monitor_info(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })?.rcMonitor;
        // The normal position is in workspace coordinates: offset by the primary
        // monitor's work area (non-zero when the taskbar is on the top or left).
        let primary = monitor_info(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) })?;
        let (dx, dy) = (primary.rcWork.left - primary.rcMonitor.left, primary.rcWork.top - primary.rcMonitor.top);
        let mut expanded = original;
        expanded.rcNormalPosition =
            RECT { left: screen.left - dx, top: screen.top - dy, right: screen.right - dx, bottom: screen.bottom - dy };
        unsafe { SetWindowPlacement(hwnd, &expanded) };
        Some(Placement(original))
    }

    /// Where a maximized window goes when it is restored: position and size on the screen.
    pub fn normal_rect(window: &tauri::Window) -> Option<(tauri::PhysicalPosition<i32>, tauri::PhysicalSize<u32>)> {
        let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if unsafe { GetWindowPlacement(hwnd(window)?, &mut placement) } == 0 {
            return None;
        }
        // From workspace to screen coordinates, see expand_normal.
        let primary = monitor_info(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) })?;
        let (dx, dy) = (primary.rcWork.left - primary.rcMonitor.left, primary.rcWork.top - primary.rcMonitor.top);
        let r = placement.rcNormalPosition;
        Some((
            tauri::PhysicalPosition::new(r.left + dx, r.top + dy),
            tauri::PhysicalSize::new((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32),
        ))
    }

    /// Put back a placement saved by [`expand_normal`].
    pub fn restore(window: &tauri::Window, placement: &Placement) {
        if let Some(hwnd) = hwnd(window) {
            unsafe { SetWindowPlacement(hwnd, &placement.0) };
        }
    }
}

#[cfg(not(windows))]
mod imp {
    /// Nothing to remember outside Windows.
    #[derive(Clone, Copy)]
    pub struct Placement;

    pub fn expand_normal(_window: &tauri::Window) -> Option<Placement> {
        None
    }

    pub fn restore(_window: &tauri::Window, _placement: &Placement) {}
}

pub use imp::*;
