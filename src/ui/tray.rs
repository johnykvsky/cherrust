//! The icon in the system tray: a StatusNotifierItem and its menu, spoken
//! over D-Bus. Desktops without such a tray simply do not show it.

use super::{APP_ID, App};
use gtk4::{gio, glib, prelude::*};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const MENU_PATH: &str = "/MenuBar";

const INTERFACES: &str = r#"<node>
<interface name="org.kde.StatusNotifierItem">
  <property name="Category" type="s" access="read"/>
  <property name="Id" type="s" access="read"/>
  <property name="Title" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="IconName" type="s" access="read"/>
  <property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
  <property name="ItemIsMenu" type="b" access="read"/>
  <property name="Menu" type="o" access="read"/>
  <method name="Activate"><arg type="i"/><arg type="i"/></method>
  <method name="SecondaryActivate"><arg type="i"/><arg type="i"/></method>
  <method name="ContextMenu"><arg type="i"/><arg type="i"/></method>
  <method name="Scroll"><arg type="i"/><arg type="s"/></method>
  <signal name="NewTitle"/>
  <signal name="NewToolTip"/>
</interface>
<interface name="com.canonical.dbusmenu">
  <property name="Version" type="u" access="read"/>
  <property name="TextDirection" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="IconThemePath" type="as" access="read"/>
  <method name="GetLayout">
    <arg type="i"/><arg type="i"/><arg type="as"/>
    <arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/>
  </method>
  <method name="GetGroupProperties">
    <arg type="ai"/><arg type="as"/><arg type="a(ia{sv})" direction="out"/>
  </method>
  <method name="GetProperty">
    <arg type="i"/><arg type="s"/><arg type="v" direction="out"/>
  </method>
  <method name="Event"><arg type="i"/><arg type="s"/><arg type="v"/><arg type="u"/></method>
  <method name="EventGroup">
    <arg type="a(isvu)"/><arg type="ai" direction="out"/>
  </method>
  <method name="AboutToShow"><arg type="i"/><arg type="b" direction="out"/></method>
  <method name="AboutToShowGroup">
    <arg type="ai"/><arg type="ai" direction="out"/><arg type="ai" direction="out"/>
  </method>
  <signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal>
</interface>
</node>"#;

/// The menu entries by id. 0 is the menu itself.
const SHOW: i32 = 1;
const QUIT: i32 = 2;
const ENTRIES: [(i32, &str); 2] = [(SHOW, "_Show"), (QUIT, "_Quit")];

/// The icon, which is removed on drop.
pub struct Tray {
    connection: gio::DBusConnection,
    objects: Vec<gio::RegistrationId>,
    name: Option<gio::OwnerId>,
    watcher: Option<gio::WatcherId>,
    /// Whether the tray accepted the icon.
    registered: Rc<Cell<bool>>,
}

impl Tray {
    /// Must be called with a session bus; the icon appears once there is a tray.
    pub fn new(app: &Rc<App>) -> Result<Tray, glib::Error> {
        let connection = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let mut tray = Tray {
            connection: connection.clone(),
            objects: Vec::new(),
            name: None,
            watcher: None,
            registered: Default::default(),
        };
        let node = gio::DBusNodeInfo::for_xml(INTERFACES)?;
        let interface = |name| node.lookup_interface(name).expect("described above");

        let (weak, titled) = (Rc::downgrade(app), Rc::downgrade(app));
        let item = connection
            .register_object(ITEM_PATH, &interface(ITEM))
            .method_call(move |_, _, _, _, method, _, call| {
                call.return_value(None);
                if matches!(method, "Activate" | "SecondaryActivate") {
                    activate(&weak, SHOW);
                }
            })
            .property(move |_, _, _, _, name| item_property(&titled, name))
            .build()?;
        tray.objects.push(item);

        let weak = Rc::downgrade(app);
        let menu = connection
            .register_object(MENU_PATH, &interface(MENU))
            .method_call(move |_, _, _, _, method, args, call| {
                let (reply, clicked) = menu_call(method, &args);
                call.return_value(reply.as_ref());
                if let Some(id) = clicked {
                    activate(&weak, id);
                }
            })
            .property(|_, _, _, _, name| match name {
                "Version" => 3u32.to_variant(),
                "TextDirection" => "ltr".to_variant(),
                "Status" => "normal".to_variant(),
                _ => Vec::<String>::new().to_variant(),
            })
            .build()?;
        tray.objects.push(menu);

        // An own name, because trays drop the icon when its name goes away.
        let name = format!("{ITEM}-{}-1", std::process::id());
        tray.name = Some(gio::bus_own_name_on_connection(
            &connection,
            &name,
            gio::BusNameOwnerFlags::NONE,
            |_, _| {},
            |_, _| {},
        ));
        let (accepted, gone) = (tray.registered.clone(), tray.registered.clone());
        let weak = Rc::downgrade(app);
        tray.watcher = Some(gio::bus_watch_name_on_connection(
            &connection,
            WATCHER,
            gio::BusNameWatcherFlags::NONE,
            move |connection, _, _| {
                let accepted = accepted.clone();
                connection.call(
                    Some(WATCHER),
                    WATCHER_PATH,
                    WATCHER,
                    "RegisterStatusNotifierItem",
                    Some(&(&name,).to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    -1,
                    gio::Cancellable::NONE,
                    move |result| match result {
                        Ok(_) => accepted.set(true),
                        Err(e) => eprintln!("cannot add the tray icon: {e}"),
                    },
                );
            },
            move |_, _| {
                gone.set(false);
                // Without the icon there would be no way back.
                if let Some(app) = weak.upgrade().filter(|a| a.in_tray.get()) {
                    app.show_window();
                }
            },
        ));
        Ok(tray)
    }

    /// Whether something shows the icon right now.
    pub fn is_shown(&self) -> bool {
        self.registered.get()
            && self
                .connection
                .call_sync(
                    Some(WATCHER),
                    WATCHER_PATH,
                    "org.freedesktop.DBus.Properties",
                    "Get",
                    Some(&(WATCHER, "IsStatusNotifierHostRegistered").to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    1000,
                    gio::Cancellable::NONE,
                )
                .ok()
                .and_then(|reply| reply.child_value(0).as_variant()?.get::<bool>())
                .unwrap_or(false)
    }

    /// Tells the tray that the window title is another one.
    pub fn title_changed(&self) {
        for signal in ["NewTitle", "NewToolTip"] {
            let _ = self
                .connection
                .emit_signal(None, ITEM_PATH, ITEM, signal, None);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if let Some(id) = self.watcher.take() {
            gio::bus_unwatch_name(id);
        }
        if let Some(id) = self.name.take() {
            gio::bus_unown_name(id);
        }
        for id in self.objects.drain(..) {
            let _ = self.connection.unregister_object(id);
        }
    }
}

fn activate(app: &Weak<App>, id: i32) {
    let Some(app) = app.upgrade() else { return };
    match id {
        SHOW => app.show_window(),
        QUIT => app.quit_from_tray(),
        _ => {}
    }
}

fn item_property(app: &Weak<App>, name: &str) -> glib::Variant {
    // Several windows have an icon each: the title tells them apart.
    let title = || {
        app.upgrade()
            .and_then(|a| a.window.title())
            .map_or_else(|| "cherrust".to_string(), Into::into)
    };
    match name {
        "Category" => "ApplicationStatus".to_variant(),
        "Id" => "cherrust".to_variant(),
        "Title" => title().to_variant(),
        "Status" => "Active".to_variant(),
        "IconName" => APP_ID.to_variant(),
        "ToolTip" => ("", Vec::<(i32, i32, Vec<u8>)>::new(), title(), "").to_variant(),
        "ItemIsMenu" => false.to_variant(),
        _ => glib::variant::ObjectPath::try_from(MENU_PATH.to_string())
            .expect("a valid path")
            .to_variant(),
    }
}

type Properties = HashMap<String, glib::Variant>;

fn entry_properties(id: i32) -> Properties {
    let property = match ENTRIES.iter().find(|(i, _)| *i == id) {
        Some((_, label)) => ("label", label.to_variant()),
        None => ("children-display", "submenu".to_variant()),
    };
    HashMap::from([(property.0.to_string(), property.1)])
}

/// The answer to a call of the menu, and the entry it clicked.
fn menu_call(method: &str, args: &glib::Variant) -> (Option<glib::Variant>, Option<i32>) {
    let id = || args.child_value(0).get::<i32>().unwrap_or(0);
    let clicked = |event: &glib::Variant| {
        let id = event.child_value(0).get::<i32>()?;
        (event.child_value(1).str() == Some("clicked")).then_some(id)
    };
    let reply = match method {
        "GetLayout" => {
            let (id, depth) = (id(), args.child_value(1).get::<i32>().unwrap_or(-1));
            let children: Vec<glib::Variant> = ENTRIES
                .iter()
                .filter(|_| id == 0 && depth != 0)
                .map(|&(i, _)| (i, entry_properties(i), Vec::<glib::Variant>::new()).to_variant())
                .collect();
            (1u32, (id, entry_properties(id), children)).to_variant()
        }
        "GetGroupProperties" => {
            // No ids means all of them.
            let ids: Vec<i32> = args.child_value(0).get().unwrap_or_default();
            let all: Vec<(i32, Properties)> = [0, SHOW, QUIT]
                .into_iter()
                .filter(|i| ids.is_empty() || ids.contains(i))
                .map(|i| (i, entry_properties(i)))
                .collect();
            (all,).to_variant()
        }
        "GetProperty" => {
            let name = args.child_value(1);
            let value = entry_properties(id()).remove(name.str().unwrap_or_default());
            (value.unwrap_or_else(|| "".to_variant()),).to_variant()
        }
        "Event" => return (None, clicked(args)),
        "EventGroup" => {
            let clicked = args.child_value(0).iter().find_map(|e| clicked(&e));
            return (Some((Vec::<i32>::new(),).to_variant()), clicked);
        }
        "AboutToShow" => (false,).to_variant(),
        _ => (Vec::<i32>::new(), Vec::<i32>::new()).to_variant(),
    };
    (Some(reply), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_have_the_promised_types() {
        let node = gio::DBusNodeInfo::for_xml(INTERFACES).unwrap();
        assert!(node.lookup_interface(ITEM).is_some());
        assert!(node.lookup_interface(MENU).is_some());
        let none = Vec::<String>::new();
        let ids = vec![SHOW];
        for (method, args, reply) in [
            ("GetLayout", (0, -1, &none).to_variant(), "(u(ia{sv}av))"),
            (
                "GetGroupProperties",
                (&ids, &none).to_variant(),
                "(a(ia{sv}))",
            ),
            ("GetProperty", (SHOW, "label").to_variant(), "(v)"),
            ("AboutToShow", (0,).to_variant(), "(b)"),
            ("AboutToShowGroup", (&ids,).to_variant(), "(aiai)"),
        ] {
            let (value, clicked) = menu_call(method, &args);
            assert_eq!(value.unwrap().type_().as_str(), reply, "{method}");
            assert_eq!(clicked, None);
        }
        for (name, kind) in [("ToolTip", "(sa(iiay)ss)"), ("Menu", "o")] {
            assert_eq!(item_property(&Weak::new(), name).type_().as_str(), kind);
        }
    }

    #[test]
    fn only_clicks_do_something() {
        let event = |kind: &str| (QUIT, kind, 0.to_variant(), 0u32).to_variant();
        assert_eq!(menu_call("Event", &event("clicked")).1, Some(QUIT));
        assert_eq!(menu_call("Event", &event("hovered")).1, None);
        let group = (vec![(QUIT, "clicked", 0.to_variant(), 0u32)],).to_variant();
        assert_eq!(menu_call("EventGroup", &group).1, Some(QUIT));
    }
}
