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
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, GetWindowRect, SetWindowPlacement, SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
        SW_HIDE, WINDOWPLACEMENT,
    };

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

    fn outer_rect(hwnd: HWND) -> Option<RECT> {
        let mut r = RECT::default();
        (unsafe { GetWindowRect(hwnd, &mut r) } != 0).then_some(r)
    }

    /// Set the size, and the position if there is one, of the whole window. Done when it returns.
    pub fn set_outer_rect(window: &tauri::Window, position: Option<tauri::PhysicalPosition<i32>>, size: tauri::PhysicalSize<u32>) {
        let Some(hwnd) = hwnd(window) else { return };
        let (x, y) = position.map_or((0, 0), |p| (p.x, p.y));
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | if position.is_none() { SWP_NOMOVE } else { 0 };
        // Twice at most: moving to a monitor with another scale makes the window resize itself.
        for _ in 0..2 {
            unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), x, y, size.width as i32, size.height as i32, flags) };
            if outer_rect(hwnd).is_some_and(|r| r.right - r.left == size.width as i32 && r.bottom - r.top == size.height as i32) {
                break;
            }
        }
    }

    /// Tell Windows where a window goes when it stops being maximized. Needed for a window that is
    /// maximized before it is first shown: Windows only notes its normal size when it sees the
    /// window being maximized, and otherwise uses the size it was created with.
    pub fn set_normal_rect(window: &tauri::Window, position: tauri::PhysicalPosition<i32>, size: tauri::PhysicalSize<u32>) {
        let Some(hwnd) = hwnd(window) else { return };
        let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if unsafe { GetWindowPlacement(hwnd, &mut placement) } == 0 {
            return;
        }
        // From screen to workspace coordinates, the opposite of normal_rect.
        let Some(primary) = monitor_info(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }) else { return };
        let left = position.x - (primary.rcWork.left - primary.rcMonitor.left);
        let top = position.y - (primary.rcWork.top - primary.rcMonitor.top);
        placement.rcNormalPosition = RECT { left, top, right: left + size.width as i32, bottom: top + size.height as i32 };
        // The window is not shown yet; keep it that way.
        placement.showCmd = SW_HIDE as u32;
        unsafe { SetWindowPlacement(hwnd, &placement) };
    }

    /// Shrink and move a new window that does not fit between the screen's edges and the taskbar.
    pub fn fit_work_area(window: &tauri::Window) {
        let Some(hwnd) = hwnd(window) else { return };
        let Some(info) = monitor_info(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }) else { return };
        let (Some(r), work) = (outer_rect(hwnd), info.rcWork) else { return };
        let width = (r.right - r.left).min(work.right - work.left);
        let height = (r.bottom - r.top).min(work.bottom - work.top);
        let x = r.left.clamp(work.left, work.right - width);
        let y = r.top.clamp(work.top, work.bottom - height);
        if (x, y, width, height) != (r.left, r.top, r.right - r.left, r.bottom - r.top) {
            set_outer_rect(window, Some(tauri::PhysicalPosition::new(x, y)), tauri::PhysicalSize::new(width as u32, height as u32));
        }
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
