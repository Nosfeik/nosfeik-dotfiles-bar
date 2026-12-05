//! A tiny SNI/dbusmenu peer shared by the example and private-bus test.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
pub type Log = Arc<Mutex<Vec<String>>>;
pub struct Fake {
    pub status: Arc<Mutex<String>>,
    pub log: Log,
}
#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Fake {
    fn activate(&self, _x: i32, _y: i32) -> zbus::fdo::Result<()> {
        self.log.lock().unwrap().push("activate".into());
        Err(zbus::fdo::Error::NotSupported("try menu".into()))
    }
    fn secondary_activate(&self, _x: i32, _y: i32) {
        self.log.lock().unwrap().push("secondary".into());
    }
    fn scroll(&self, delta: i32, orientation: String) {
        self.log
            .lock()
            .unwrap()
            .push(format!("scroll:{delta}:{orientation}"));
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "fake-tray"
    }
    #[zbus(property)]
    fn title(&self) -> &str {
        "Telegram · prueba SNI"
    }
    #[zbus(property)]
    fn status(&self) -> String {
        self.status.lock().unwrap().clone()
    }
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        "telegram"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        "dialog-warning"
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        let mut bytes = Vec::new();
        for y in 0..24 {
            for x in 0..24 {
                let inside = (x - 12i32).pow(2) + (y - 12i32).pow(2) < 120;
                bytes.extend_from_slice(if inside {
                    &[255, 45, 165, 225]
                } else {
                    &[0, 0, 0, 0]
                });
            }
        }
        vec![(24, 24, bytes)]
    }
    #[zbus(property)]
    #[allow(clippy::type_complexity)]
    fn tool_tip(&self) -> (String, Vec<(i32, i32, Vec<u8>)>, String, String) {
        (
            "telegram".into(),
            vec![],
            "Telegram".into(),
            "Fake SNI item".into(),
        )
    }
    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        "/Menu".try_into().unwrap()
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
}
pub struct Menu {
    pub log: Log,
}
type Props = HashMap<String, OwnedValue>;
fn props(label: &str) -> Props {
    HashMap::from([("label".into(), Value::from(label).try_to_owned().unwrap())])
}
fn node(id: i32, p: Props, children: Vec<OwnedValue>) -> OwnedValue {
    Value::from((id, p, children)).try_to_owned().unwrap()
}
#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    fn about_to_show(&self, id: i32) -> bool {
        self.log.lock().unwrap().push(format!("show:{id}"));
        false
    }
    fn get_layout(
        &self,
        parent: i32,
        _depth: i32,
        _names: Vec<String>,
    ) -> (u32, (i32, Props, Vec<OwnedValue>)) {
        let mut check = props("_Notifications");
        check.insert(
            "toggle-type".into(),
            Value::from("checkmark").try_to_owned().unwrap(),
        );
        check.insert("toggle-state".into(), 1i32.into());
        let mut radio = props("_Online");
        radio.insert(
            "toggle-type".into(),
            Value::from("radio").try_to_owned().unwrap(),
        );
        radio.insert("toggle-state".into(), 1i32.into());
        let mut disabled = props("Unavailable action");
        disabled.insert("enabled".into(), false.into());
        let mut separator = Props::new();
        separator.insert(
            "type".into(),
            Value::from("separator").try_to_owned().unwrap(),
        );
        let mut submenu = props("_Account");
        submenu.insert(
            "children-display".into(),
            Value::from("submenu").try_to_owned().unwrap(),
        );
        let children = if parent == 5 {
            vec![node(6, props("_Work account"), vec![])]
        } else {
            vec![
                node(1, props("_Open Telegram"), vec![]),
                node(2, check, vec![]),
                node(3, radio, vec![]),
                node(4, disabled, vec![]),
                node(5, submenu, vec![node(6, props("_Work account"), vec![])]),
                node(7, separator, vec![]),
                node(8, props("_Quit"), vec![]),
            ]
        };
        (1, (parent, Props::new(), children))
    }
    fn event(&self, id: i32, event: String, _data: OwnedValue, _timestamp: u32) {
        self.log.lock().unwrap().push(format!("event:{id}:{event}"));
    }
}
pub fn connect() -> zbus::Result<(Connection, Arc<Mutex<String>>, Log)> {
    let status = Arc::new(Mutex::new("Active".into()));
    let log = Log::default();
    let c = Connection::session()?;
    c.object_server().at(
        "/StatusNotifierItem",
        Fake {
            status: status.clone(),
            log: log.clone(),
        },
    )?;
    c.object_server().at("/Menu", Menu { log: log.clone() })?;
    Ok((c, status, log))
}
pub fn register(c: &Connection) -> zbus::Result<()> {
    let p = Proxy::new(
        c,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )?;
    p.call("RegisterStatusNotifierItem", &("/StatusNotifierItem",))
}
