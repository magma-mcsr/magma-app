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

use gtk::prelude::*;
use tauri::Webview;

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
