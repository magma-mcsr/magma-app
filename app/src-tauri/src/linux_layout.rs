//! Placing the window's webviews on Linux.
//!
//! On Windows and macOS each webview is a child view with its own position and size. On Linux,
//! Tauri packs every webview of a window into one vertical GTK box, which splits the window
//! between them in equal parts and ignores the positions and sizes the app sets. So here each
//! webview is moved into a `gtk::Layout`, a container that places children at given positions
//! and lets them overlap (the settings panel and notices cover the website), and `place` sets
//! the position and size directly.
//!
//! A `gtk::Layout` rather than a `gtk::Fixed`: a Fixed asks for enough room for all its children,
//! which would stop the window from getting smaller than its current size.
//!
//! The webviews also cover the whole window, which has no border of its own, so nothing would be
//! left to grab for resizing it. `resize_from_edges` lets the outermost pixels do that.

use gtk::gdk;
use gtk::glib::Propagation;
use gtk::prelude::*;
use tauri::Webview;

/// How close to the window's edge the pointer resizes it, in logical pixels.
const EDGE: f64 = 5.0;
/// Corners reach a little further along the edges, so they are easier to hit.
const CORNER: f64 = 14.0;

/// Move a webview just added to the window into the window's layout container (created on first
/// use). Runs on the main thread after the calls queued before it.
pub fn adopt(webview: &Webview) {
    let _ = webview.with_webview(|platform| {
        let view = platform.inner();
        let Some(parent) = view.parent() else { return };
        if parent.is::<gtk::Layout>() {
            return;
        }
        let Ok(vbox) = parent.downcast::<gtk::Box>() else { return };
        let layout = match vbox.children().into_iter().find_map(|c| c.downcast::<gtk::Layout>().ok()) {
            Some(layout) => layout,
            None => {
                let layout = gtk::Layout::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
                vbox.pack_start(&layout, true, true, 0);
                layout.show();
                layout
            }
        };
        vbox.remove(&view);
        // Added last, drawn on top: the order webviews are added in is the order they stack in.
        layout.put(&view, 0, 0);
        resize_from_edges(&view);
    });
}

/// The window edge under a point in a webview, unless the window is maximized or fullscreen.
fn edge_at(view: &impl IsA<gtk::Widget>, (x, y): (f64, f64)) -> Option<(gtk::Window, gdk::WindowEdge)> {
    let window = view.toplevel()?.downcast::<gtk::Window>().ok()?;
    let fullscreen = window.window().is_some_and(|w| w.state().contains(gdk::WindowState::FULLSCREEN));
    if window.is_maximized() || fullscreen || !window.is_resizable() {
        return None;
    }
    let (x, y) = view.translate_coordinates(&window, x as i32, y as i32)?;
    let (x, y) = (x as f64, y as f64);
    let (right, bottom) = (window.allocated_width() as f64 - x, window.allocated_height() as f64 - y);
    if x.min(y).min(right).min(bottom) > EDGE {
        return None;
    }
    use gdk::WindowEdge::*;
    let edge = match (x <= CORNER, right <= CORNER, y <= CORNER, bottom <= CORNER) {
        (true, _, true, _) => NorthWest,
        (_, true, true, _) => NorthEast,
        (true, _, _, true) => SouthWest,
        (_, true, _, true) => SouthEast,
        (true, ..) => West,
        (_, true, ..) => East,
        (_, _, true, _) => North,
        _ => South,
    };
    Some((window, edge))
}

/// Resize the window when it is dragged by its edge. The page never sees those presses.
fn resize_from_edges(view: &(impl IsA<gtk::Widget> + Clone)) {
    view.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::POINTER_MOTION_MASK);
    view.connect_button_press_event(|view, event| {
        if event.button() != 1 {
            return Propagation::Proceed;
        }
        let Some((window, edge)) = edge_at(view, event.position()) else { return Propagation::Proceed };
        let (x, y) = event.root();
        window.begin_resize_drag(edge, event.button() as i32, x as i32, y as i32, event.time());
        Propagation::Stop
    });
    let on_edge = std::cell::Cell::new(false);
    view.connect_motion_notify_event(move |view, event| {
        let edge = edge_at(view, event.position()).map(|(_, edge)| edge);
        let Some(surface) = view.window() else { return Propagation::Proceed };
        if let Some(edge) = edge {
            use gdk::WindowEdge::*;
            let name = match edge {
                NorthWest => "nw-resize",
                North => "n-resize",
                NorthEast => "ne-resize",
                West => "w-resize",
                East => "e-resize",
                SouthWest => "sw-resize",
                South => "s-resize",
                _ => "se-resize",
            };
            surface.set_cursor(gdk::Cursor::from_name(&surface.display(), name).as_ref());
            on_edge.set(true);
            return Propagation::Stop;
        }
        if on_edge.replace(false) {
            surface.set_cursor(None);
        }
        Propagation::Proceed
    });
}

/// Set a webview's position and size, in logical pixels (what GTK works in).
pub fn place(webview: &Webview, x: i32, y: i32, width: i32, height: i32) {
    let _ = webview.with_webview(move |platform| {
        let view = platform.inner();
        let Some(layout) = view.parent().and_then(|p| p.downcast::<gtk::Layout>().ok()) else { return };
        layout.move_(&view, x, y);
        view.set_size_request(width.max(1), height.max(1));
    });
}
