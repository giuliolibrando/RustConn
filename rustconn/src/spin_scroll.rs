//! The scroll wheel scrolls the page, never the number in a field.
//!
//! GTK gives every `SpinButton` a scroll controller that steps its value.
//! In a dialog that scrolls (the connection editor, Settings, templates), a
//! field passing under the pointer while the user scrolls the page took the
//! wheel instead: the page stopped and the field's value changed, which for a
//! port meant a connection silently saved with another port.
//!
//! [`install`] adds one capture-phase scroll controller to every window of the
//! application. It sees each scroll before any widget inside the window does,
//! and when the pointer is over a spin button it removes that button's own
//! scroll controller, once. The event then goes on as if the field were not
//! there and scrolls the page. Typing and the arrow keys still change the
//! value. One hook for all windows, so a field added later behaves the same
//! without its own call.

use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;

/// CSS class marking a spin button whose scroll controller is gone, so the
/// controller list is not looked through again on every scroll.
const RELEASED: &str = "rustconn-wheel-scrolls-page";

/// Hooks every window `app` has now or opens later.
pub fn install(app: &adw::Application) {
    for window in app.windows() {
        attach(&window);
    }
    app.connect_window_added(|_, window| attach(window));
}

fn attach(window: &gtk4::Window) {
    let controller = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
    controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
    controller.connect_scroll(|controller, _, _| {
        if let Some(spin) = spin_button_under_pointer(controller) {
            release(&spin);
        }
        glib::Propagation::Proceed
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

/// Takes the scroll controllers off `spin`, so the wheel passes it by.
fn release(spin: &gtk4::SpinButton) {
    if spin.has_css_class(RELEASED) {
        return;
    }
    let controllers = spin.observe_controllers();
    let scrolls: Vec<gtk4::EventControllerScroll> = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .filter_map(|item| item.downcast().ok())
        .collect();
    for scroll in &scrolls {
        spin.remove_controller(scroll);
    }
    spin.add_css_class(RELEASED);
}
