//! The scroll wheel scrolls the page, never the number in a field.
//!
//! GTK gives every `SpinButton` a scroll controller that steps its value.
//! In a dialog that scrolls (the connection editor, Settings, templates), a
//! field passing under the pointer while the user scrolls the page took the
//! wheel instead: the page stopped and the field's value changed, which for a
//! port meant a connection silently saved with another port.
//!
//! [`install`] adds one capture-phase scroll controller to every toplevel
//! window, not only the application's: the connection editor and other
//! dialogs open in windows of their own, which `GtkApplication` never lists.
//! The controller sees each scroll before any widget inside the window. When
//! the pointer is over a spin button, focused or not, it scrolls the page
//! that holds the button itself and stops the event there, so the button
//! never receives it. Typing and the arrow keys still change the value. One
//! hook for all windows, so a field added later behaves the same without a
//! call of its own.

use gtk4::glib;
use gtk4::prelude::*;

/// CSS class marking a window that already has the controller.
const HOOKED: &str = "rustconn-wheel-hooked";

/// Hooks every toplevel window, open now or later.
pub fn install() {
    let toplevels = gtk4::Window::toplevels();
    attach_range(&toplevels, 0, toplevels.n_items());
    toplevels.connect_items_changed(|toplevels, position, _removed, added| {
        attach_range(toplevels, position, position + added);
    });
}

fn attach_range(toplevels: &gtk4::gio::ListModel, from: u32, to: u32) {
    for index in from..to {
        if let Some(window) = toplevels.item(index).and_downcast::<gtk4::Window>() {
            attach(&window);
        }
    }
}

fn attach(window: &gtk4::Window) {
    if window.has_css_class(HOOKED) {
        return;
    }
    window.add_css_class(HOOKED);
    let controller = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
    controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
    controller.connect_scroll(|controller, dx, dy| {
        let Some(spin) = spin_button_under_pointer(controller) else {
            return glib::Propagation::Proceed;
        };
        if let Some(page) = spin
            .ancestor(gtk4::ScrolledWindow::static_type())
            .and_downcast::<gtk4::ScrolledWindow>()
        {
            let wheel = controller.unit() == gtk4::gdk::ScrollUnit::Wheel;
            scroll_by(&page.hadjustment(), dx, wheel);
            scroll_by(&page.vadjustment(), dy, wheel);
        }
        glib::Propagation::Stop
    });
    window.add_controller(controller);
}

/// The spin button the scroll event `controller` is handling points at.
fn spin_button_under_pointer(controller: &gtk4::EventControllerScroll) -> Option<gtk4::SpinButton> {
    let (x, y) = controller.current_event()?.position()?;
    let window = controller.widget()?;
    // The event is in surface coordinates; the window's own are shifted by
    // its client-side decorations.
    let (dx, dy) = window.native()?.surface_transform();
    window
        .pick(x - dx, y - dy, gtk4::PickFlags::DEFAULT)?
        .ancestor(gtk4::SpinButton::static_type())?
        .downcast()
        .ok()
}

/// Moves `adjustment` by `delta`: pixels for a touchpad, or wheel clicks
/// turned into pixels the way `GtkScrolledWindow` does.
fn scroll_by(adjustment: &gtk4::Adjustment, delta: f64, wheel: bool) {
    if delta == 0.0 {
        return;
    }
    adjustment.set_value(adjustment.value() + pixels(delta, adjustment.page_size(), wheel));
}

/// One wheel click scrolls `page_size^(2/3)` pixels, as in GTK's own
/// scrolled window; a touchpad reports pixels already.
fn pixels(delta: f64, page_size: f64, wheel: bool) -> f64 {
    if wheel {
        delta * page_size.powf(2.0 / 3.0)
    } else {
        delta
    }
}

#[cfg(test)]
mod tests {
    use super::pixels;

    #[test]
    fn a_wheel_click_scrolls_like_a_scrolled_window() {
        assert!((pixels(1.0, 1000.0, true) - 100.0).abs() < 1e-9);
        assert!((pixels(-2.0, 1000.0, true) + 200.0).abs() < 1e-9);
        assert!((pixels(7.5, 1000.0, false) - 7.5).abs() < 1e-9);
    }
}
