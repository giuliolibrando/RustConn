//! Proxmox VE page: a folder that lists the guests of a Proxmox VE host.
//!
//! Reached from the **Proxmox VE** card of the protocol page. It asks for the
//! host and how to log in to it, and hands back a [`ProxmoxFolderRequest`]:
//! the window creates a dynamic folder with those credentials and refreshes it,
//! so every VM and container of the cluster appears as a connection.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use rustconn_core::models::ProxmoxSource;
use secrecy::SecretString;

use crate::i18n::i18n;

/// What the Proxmox page asks the window to create.
pub struct ProxmoxFolderRequest {
    /// Name of the new folder
    pub name: String,
    /// The host and SSH user the folder lists the guests of
    pub source: ProxmoxSource,
    /// Private key the folder logs in with; `None` uses the agent and the
    /// default keys
    pub key_path: Option<PathBuf>,
    /// Password the folder logs in with, saved to the secret backend
    pub password: Option<SecretString>,
}

/// The Proxmox VE page of the wizard.
pub struct ProxmoxPage {
    pub page: adw::NavigationPage,
    name_row: adw::EntryRow,
    host_row: adw::EntryRow,
    port_row: adw::SpinRow,
    user_row: adw::EntryRow,
    key_row: adw::EntryRow,
    password_row: adw::PasswordEntryRow,
    create_btn: gtk4::Button,
    on_create: Rc<RefCell<Option<Box<dyn Fn()>>>>,
}

impl ProxmoxPage {
    /// Builds the page.
    #[must_use]
    pub fn new() -> Rc<Self> {
        let host_group = adw::PreferencesGroup::builder()
            .title(i18n("Proxmox VE Host"))
            .description(i18n(
                "A folder lists the virtual machines and containers of the cluster. Containers open with pct enter; virtual machines over SSH through the host, or on their serial console.",
            ))
            .build();
        let name_row = adw::EntryRow::builder()
            .title(i18n("Folder Name"))
            .text("Proxmox")
            .build();
        let host_row = adw::EntryRow::builder().title(i18n("Host")).build();
        let port_row = adw::SpinRow::builder()
            .title(i18n("SSH Port"))
            .adjustment(&gtk4::Adjustment::new(22.0, 1.0, 65535.0, 1.0, 10.0, 0.0))
            .build();
        let user_row = adw::EntryRow::builder()
            .title(i18n("SSH User"))
            .text("root")
            .build();
        user_row.set_tooltip_text(Some(&i18n("pct and qm need root")));
        host_group.add(&name_row);
        host_group.add(&host_row);
        host_group.add(&port_row);
        host_group.add(&user_row);

        let auth_group = adw::PreferencesGroup::builder()
            .title(i18n("Authentication"))
            .description(i18n(
                "Leave both empty to use the SSH agent and your default keys. The host key must already be known: connect to the host once first.",
            ))
            .build();
        let key_row = adw::EntryRow::builder().title(i18n("SSH Key")).build();
        let browse_btn = gtk4::Button::from_icon_name("document-open-symbolic");
        browse_btn.set_valign(gtk4::Align::Center);
        browse_btn.add_css_class("flat");
        browse_btn.set_tooltip_text(Some(&i18n("Select SSH Key")));
        browse_btn.update_property(&[gtk4::accessible::Property::Label(&i18n("Select SSH Key"))]);
        key_row.add_suffix(&browse_btn);
        let password_row = adw::PasswordEntryRow::builder()
            .title(i18n("Password"))
            .build();
        auth_group.add(&key_row);
        auth_group.add(&password_row);

        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 24);
        content.set_margin_top(12);
        content.set_margin_bottom(12);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.append(&host_group);
        content.append(&auth_group);
        let clamp = adw::Clamp::builder()
            .maximum_size(600)
            .tightening_threshold(400)
            .child(&content)
            .build();
        let scrolled = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vexpand(true)
            .child(&clamp)
            .build();

        // Same footer as the wizard's last page: the action at the end.
        let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        footer.set_margin_top(6);
        footer.set_margin_bottom(6);
        footer.set_margin_start(12);
        footer.set_margin_end(12);
        let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        footer.append(&spacer);
        let create_btn = gtk4::Button::with_label(&i18n("Create Folder"));
        create_btn.add_css_class("suggested-action");
        create_btn.set_sensitive(false);
        create_btn.set_tooltip_text(Some(&i18n("Create the folder and list the guests")));
        footer.append(&create_btn);

        let toolbar_view = adw::ToolbarView::new();
        toolbar_view.add_top_bar(&adw::HeaderBar::new());
        toolbar_view.set_content(Some(&scrolled));
        toolbar_view.add_bottom_bar(&footer);
        let page = adw::NavigationPage::builder()
            .title(i18n("Proxmox VE"))
            .child(&toolbar_view)
            .build();

        let this = Rc::new(Self {
            page,
            name_row,
            host_row,
            port_row,
            user_row,
            key_row,
            password_row,
            create_btn,
            on_create: Rc::new(RefCell::new(None)),
        });

        // Create needs a name and a host.
        let update = {
            let weak = Rc::downgrade(&this);
            move || {
                if let Some(p) = weak.upgrade() {
                    p.create_btn.set_sensitive(
                        !p.name_row.text().trim().is_empty()
                            && !p.host_row.text().trim().is_empty(),
                    );
                }
            }
        };
        let u = update.clone();
        this.name_row.connect_changed(move |_| u());
        this.host_row.connect_changed(move |_| update());

        let on_create = Rc::clone(&this.on_create);
        this.create_btn.connect_clicked(move |_| {
            if let Some(ref cb) = *on_create.borrow() {
                cb();
            }
        });

        let key_row = this.key_row.clone();
        browse_btn.connect_clicked(move |btn| choose_key(btn, &key_row));

        this
    }

    /// Calls `f` when the user clicks **Create**.
    pub fn connect_create<F: Fn() + 'static>(&self, f: F) {
        *self.on_create.borrow_mut() = Some(Box::new(f));
    }

    /// What the page asks to create.
    #[must_use]
    pub fn request(&self) -> ProxmoxFolderRequest {
        let user = self.user_row.text().trim().to_string();
        let key = self.key_row.text().trim().to_string();
        let password = self.password_row.text();
        ProxmoxFolderRequest {
            name: self.name_row.text().trim().to_string(),
            source: ProxmoxSource {
                host: self.host_row.text().trim().to_string(),
                port: self.port_row.value() as u16,
                username: (!user.is_empty()).then_some(user),
            },
            key_path: (!key.is_empty()).then(|| PathBuf::from(key)),
            password: (!password.is_empty()).then(|| SecretString::from(password.to_string())),
        }
    }
}

/// Opens a file chooser in `~/.ssh` and puts the chosen key in `row`.
fn choose_key(anchor: &gtk4::Button, row: &adw::EntryRow) {
    let file_dialog = gtk4::FileDialog::builder()
        .title(i18n("Select SSH Key"))
        .modal(true)
        .build();
    if let Some(home) = std::env::var_os("HOME") {
        let ssh_dir = PathBuf::from(home).join(".ssh");
        if ssh_dir.exists() {
            file_dialog.set_initial_folder(Some(&gtk4::gio::File::for_path(&ssh_dir)));
        }
    }
    let root = anchor
        .root()
        .and_then(|r| r.downcast::<gtk4::Window>().ok());
    let row = row.clone();
    file_dialog.open(root.as_ref(), gtk4::gio::Cancellable::NONE, move |result| {
        if let Ok(file) = result
            && let Some(path) = file.path()
        {
            let path = if rustconn_core::is_flatpak() && rustconn_core::is_portal_path(&path) {
                rustconn_core::copy_key_to_flatpak_ssh(&path).unwrap_or(path)
            } else {
                path
            };
            row.set_text(&path.to_string_lossy());
        }
    });
}
