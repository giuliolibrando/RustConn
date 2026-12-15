//! Choosing an entry the user already keeps in the vault for a connection.
//!
//! By default a connection's Vault password lives in an entry RustConn writes
//! itself. The "Vault Entry" row lets the user point the connection at any
//! login entry of the vault instead — one they keep for that server anyway —
//! which RustConn then only reads (see `Connection::vault_entry`).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::prelude::*;
use libadwaita as adw;
use rustconn_core::config::SecretSettings;
use rustconn_core::models::VaultEntryRef;
use rustconn_core::secret::VaultEntrySummary;

use crate::i18n::i18n;

type ChangeHandler = Box<dyn Fn(Option<&VaultEntryRef>)>;

/// The "Vault Entry" row of the connection dialog.
#[derive(Clone)]
pub struct VaultEntryRow {
    pub row: adw::ActionRow,
    /// "Choose…": the dialog wires it once it knows the backend.
    pub choose: gtk4::Button,
    clear: gtk4::Button,
    chosen: Rc<RefCell<Option<VaultEntryRef>>>,
    handlers: Rc<RefCell<Vec<ChangeHandler>>>,
}

impl VaultEntryRow {
    #[must_use]
    pub fn new() -> Self {
        let row = adw::ActionRow::builder()
            .title(i18n("Vault Entry"))
            .visible(false)
            .build();
        let choose = gtk4::Button::builder()
            .label(i18n("Choose…"))
            .valign(gtk4::Align::Center)
            .build();
        let clear = gtk4::Button::builder()
            .icon_name("edit-clear-symbolic")
            .tooltip_text(i18n("Use RustConn's own entry"))
            .valign(gtk4::Align::Center)
            .css_classes(["flat"])
            .build();
        clear.update_property(&[gtk4::accessible::Property::Label(&i18n(
            "Use RustConn's own entry",
        ))]);
        row.add_suffix(&clear);
        row.add_suffix(&choose);
        let this = Self {
            row,
            choose,
            clear,
            chosen: Rc::default(),
            handlers: Rc::default(),
        };
        {
            let this = this.clone();
            this.clear.clone().connect_clicked(move |_| this.set(None));
        }
        this.show();
        this
    }

    /// The entry chosen, `None` for RustConn's own.
    #[must_use]
    pub fn get(&self) -> Option<VaultEntryRef> {
        self.chosen.borrow().clone()
    }

    /// Chooses `entry` (`None`: RustConn's own) and tells the handlers.
    pub fn set(&self, entry: Option<VaultEntryRef>) {
        *self.chosen.borrow_mut() = entry;
        self.show();
        let chosen = self.chosen.borrow().clone();
        for handler in self.handlers.borrow().iter() {
            handler(chosen.as_ref());
        }
    }

    /// Calls `handler` whenever the choice changes.
    pub fn connect_changed(&self, handler: impl Fn(Option<&VaultEntryRef>) + 'static) {
        self.handlers.borrow_mut().push(Box::new(handler));
    }

    fn show(&self) {
        let chosen = self.chosen.borrow();
        match chosen.as_ref() {
            Some(entry) => self.row.set_subtitle(&glib_escape(&entry.name)),
            None => self
                .row
                .set_subtitle(&i18n("RustConn's own entry, saved with the connection")),
        }
        self.clear.set_visible(chosen.is_some());
    }
}

impl Default for VaultEntryRow {
    fn default() -> Self {
        Self::new()
    }
}

fn glib_escape(text: &str) -> String {
    gtk4::glib::markup_escape_text(text).to_string()
}

/// The second line of an entry in the list: its username and host.
fn entry_subtitle(entry: &VaultEntrySummary) -> String {
    match (entry.username.as_deref(), entry.host.as_deref()) {
        (Some(user), Some(host)) => format!("{user} · {host}"),
        (Some(one), None) | (None, Some(one)) => one.to_owned(),
        (None, None) => String::new(),
    }
}

/// Whether `entry` matches what is typed in the search field.
fn matches(entry: &VaultEntrySummary, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || [
            Some(entry.name.as_str()),
            entry.username.as_deref(),
            entry.host.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|field| field.to_lowercase().contains(&query))
}

/// The chooser's widgets and state, for loading (again, after an unlock).
#[derive(Clone)]
struct ChooserUi {
    list: gtk4::ListBox,
    stack: gtk4::Stack,
    status: adw::StatusPage,
    search: gtk4::SearchEntry,
    entries: Rc<RefCell<Vec<VaultEntrySummary>>>,
    secret_settings: Rc<SecretSettings>,
}

/// Reads the entries on a worker thread and shows them. A vault that cannot
/// be read is usually locked: the master password field is offered right
/// here, so the user does not have to leave the dialog to unlock it.
fn load_entries(ui: ChooserUi) {
    ui.status.set_icon_name(Some("dialog-password-symbolic"));
    ui.status.set_title(&i18n("Reading the vault…"));
    ui.status.set_description(None);
    ui.status.set_child(Some(&crate::spinner::sized(32, 32)));
    ui.stack.set_visible_child_name("status");
    let settings = (*ui.secret_settings).clone();
    gtk4::glib::spawn_future_local(async move {
        let result =
            gtk4::gio::spawn_blocking(move || crate::vault_ops::list_vault_entries(&settings))
                .await
                .unwrap_or_else(|_| Err("the vault reader stopped unexpectedly".to_owned()));
        match result {
            Ok(found) if found.is_empty() => {
                ui.status.set_child(None::<&gtk4::Widget>);
                ui.status.set_title(&i18n("No Login Entries"));
                ui.status
                    .set_description(Some(&i18n("This vault holds no login entries.")));
            }
            Ok(found) => {
                while let Some(row) = ui.list.first_child() {
                    ui.list.remove(&row);
                }
                for entry in &found {
                    let row = adw::ActionRow::builder()
                        .title(glib_escape(&entry.name))
                        .subtitle(glib_escape(&entry_subtitle(entry)))
                        .activatable(true)
                        .build();
                    ui.list.append(&row);
                }
                *ui.entries.borrow_mut() = found;
                ui.stack.set_visible_child_name("list");
                ui.search.grab_focus();
            }
            Err(e) => {
                tracing::warn!(error = %e, "Could not list the vault's entries");
                offer_unlock(&ui);
            }
        }
    });
}

/// Shows the master password field in the chooser; unlocking loads the list.
fn offer_unlock(ui: &ChooserUi) {
    ui.status.set_icon_name(Some("system-lock-screen-symbolic"));
    ui.status.set_title(&i18n("The Vault Is Locked"));
    ui.status.set_description(Some(&i18n(
        "Enter the master password to list its entries.",
    )));

    let password = adw::PasswordEntryRow::builder()
        .title(i18n("Master Password"))
        .build();
    let fields = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    fields.append(&password);
    let unlock = gtk4::Button::builder()
        .label(i18n("Unlock"))
        .halign(gtk4::Align::Center)
        .css_classes(["suggested-action", "pill"])
        .build();
    let error = gtk4::Label::builder()
        .css_classes(["error"])
        .wrap(true)
        .visible(false)
        .build();
    let form = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .width_request(320)
        .halign(gtk4::Align::Center)
        .build();
    form.append(&fields);
    form.append(&error);
    form.append(&unlock);
    ui.status.set_child(Some(&form));

    let submit = {
        let ui = ui.clone();
        let password = password.clone();
        let unlock = unlock.clone();
        let error = error.clone();
        move || {
            let typed = secrecy::SecretString::from(password.text().to_string());
            if secrecy::ExposeSecret::expose_secret(&typed).is_empty() {
                return;
            }
            unlock.set_sensitive(false);
            error.set_visible(false);
            let dir = ui.secret_settings.bitwarden_data_dir.clone();
            let ui = ui.clone();
            let unlock = unlock.clone();
            let error = error.clone();
            gtk4::glib::spawn_future_local(async move {
                let worker_dir = dir.clone();
                let result = gtk4::gio::spawn_blocking(move || {
                    rustconn_core::secret::unlock_vault_blocking_in(worker_dir.as_deref(), &typed)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|_| Err(String::new()));
                match result {
                    Ok(session) => {
                        rustconn_core::secret::set_session_key_in(dir.as_deref(), session);
                        load_entries(ui);
                    }
                    Err(reason) => {
                        tracing::warn!(error = %reason, "Could not unlock the vault from the entry chooser");
                        error.set_text(&if reason.contains("Invalid master password") {
                            i18n("Invalid password")
                        } else if reason.contains("not logged in") {
                            i18n("This account is not signed in. Sign it in from Credential Backends first.")
                        } else {
                            i18n("Unlock failed")
                        });
                        error.set_visible(true);
                        unlock.set_sensitive(true);
                    }
                }
            });
        }
    };
    let submit = Rc::new(submit);
    {
        let submit = submit.clone();
        unlock.connect_clicked(move |_| submit());
    }
    password.connect_entry_activated(move |_| submit());
    password.grab_focus();
}

/// Opens the list of the vault's login entries; `on_pick` gets the one the
/// user activates. The vault is unlocked and read on a worker thread.
pub fn present_chooser(
    parent: &impl IsA<gtk4::Widget>,
    secret_settings: SecretSettings,
    on_pick: impl Fn(&VaultEntrySummary) + 'static,
) {
    let dialog = adw::Dialog::builder()
        .title(i18n("Choose a Vault Entry"))
        .content_width(520)
        .content_height(600)
        .build();
    let header = adw::HeaderBar::new();
    let search = gtk4::SearchEntry::builder()
        .placeholder_text(i18n("Search by name, user or host"))
        .hexpand(true)
        .build();
    header.set_title_widget(Some(&search));

    let list = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .css_classes(["boxed-list"])
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .valign(gtk4::Align::Start)
        .build();
    let scrolled = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vexpand(true)
        .child(&adw::Clamp::builder().maximum_size(600).child(&list).build())
        .build();
    let status = adw::StatusPage::builder()
        .icon_name("dialog-password-symbolic")
        .title(i18n("Reading the vault…"))
        .child(&crate::spinner::sized(32, 32))
        .build();
    let stack = gtk4::Stack::new();
    stack.add_named(&status, Some("status"));
    stack.add_named(&scrolled, Some("list"));
    stack.set_visible_child_name("status");

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&stack));
    dialog.set_child(Some(&toolbar));

    let entries: Rc<RefCell<Vec<VaultEntrySummary>>> = Rc::default();
    {
        let entries = entries.clone();
        let search = search.clone();
        list.set_filter_func(move |row| {
            let index = usize::try_from(row.index()).unwrap_or(usize::MAX);
            entries
                .borrow()
                .get(index)
                .is_none_or(|entry| matches(entry, &search.text()))
        });
    }
    {
        let list = list.clone();
        search.connect_search_changed(move |_| list.invalidate_filter());
    }
    {
        let entries = entries.clone();
        let dialog = dialog.clone();
        list.connect_row_activated(move |_, row| {
            let index = usize::try_from(row.index()).unwrap_or(usize::MAX);
            let picked = entries.borrow().get(index).cloned();
            if let Some(entry) = picked {
                on_pick(&entry);
                dialog.close();
            }
        });
    }

    load_entries(ChooserUi {
        list,
        stack,
        status,
        search,
        entries,
        secret_settings: Rc::new(secret_settings),
    });

    dialog.present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::{entry_subtitle, matches};
    use rustconn_core::secret::VaultEntrySummary;

    fn entry(name: &str, user: Option<&str>, host: Option<&str>) -> VaultEntrySummary {
        VaultEntrySummary {
            id: "1".to_owned(),
            name: name.to_owned(),
            username: user.map(str::to_owned),
            host: host.map(str::to_owned),
        }
    }

    #[test]
    fn search_looks_at_name_user_and_host_ignoring_case() {
        let e = entry("Web Server", Some("root"), Some("web.example.org"));
        assert!(matches(&e, ""));
        assert!(matches(&e, "web s"));
        assert!(matches(&e, "ROOT"));
        assert!(matches(&e, "example"));
        assert!(!matches(&e, "db"));
    }

    #[test]
    fn the_subtitle_shows_what_there_is() {
        assert_eq!(
            entry_subtitle(&entry("a", Some("root"), Some("h"))),
            "root · h"
        );
        assert_eq!(entry_subtitle(&entry("a", None, Some("h"))), "h");
        assert_eq!(entry_subtitle(&entry("a", None, None)), "");
    }
}
