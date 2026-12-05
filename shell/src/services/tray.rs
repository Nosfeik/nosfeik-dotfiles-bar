//! StatusNotifier watcher/host. All remote calls run away from the UI thread.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::zvariant::{OwnedValue, Value as ZValue};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
type Props = HashMap<String, OwnedValue>;
type MenuLayout = (u32, (i32, Props, Vec<OwnedValue>));
type Registry = Arc<Mutex<BTreeMap<String, Item>>>;
static CONNECTION: OnceLock<Connection> = OnceLock::new();
static ITEMS: OnceLock<Registry> = OnceLock::new();

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Icon {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png_path: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub id: String,
    pub service: String,
    pub path: String,
    pub title: String,
    pub status: String,
    pub icon: Icon,
    #[serde(skip)]
    owner: String,
    #[serde(skip)]
    menu: String,
    #[serde(skip)]
    item_is_menu: bool,
}
impl Item {
    pub fn visible(&self) -> bool {
        self.status != "Passive"
    }
}
fn string(p: &Props, k: &str) -> String {
    p.get(k)
        .and_then(|v| <&str>::try_from(v).ok())
        .unwrap_or("")
        .into()
}
fn boolean(p: &Props, k: &str, default: bool) -> bool {
    p.get(k)
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(default)
}
fn integer(p: &Props, k: &str) -> i32 {
    p.get(k).and_then(|v| i32::try_from(v).ok()).unwrap_or(0)
}
/// SNI pixels are straight alpha, network-order ARGB (including on little endian).
pub fn pixmap_rgba(w: i32, h: i32, bytes: &[u8]) -> Option<Vec<u8>> {
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
        return None;
    }
    let len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if bytes.len() != len {
        return None;
    }
    Some(
        bytes
            .as_chunks::<4>().0.iter()
            .flat_map(|p| [p[1], p[2], p[3], p[0]])
            .collect(),
    )
}
fn cache_pixmap(p: &Props, key: &str) -> Option<String> {
    let v = p.get(key)?.try_clone().ok()?;
    let pixels = Vec::<(i32, i32, Vec<u8>)>::try_from(v).ok()?;
    let (w, h, b) = pixels
        .iter()
        .filter(|(w, h, b)| {
            *w > 0 && *h > 0 && *w <= 4096 && *h <= 4096 && b.len() == *w as usize * *h as usize * 4
        })
        .max_by_key(|(w, h, _)| (*w as i64) * (*h as i64))?;
    let rgba = pixmap_rgba(*w, *h, b)?;
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    (w, h, &rgba).hash(&mut hash);
    let dir = super::util::cache_dir().join("tray");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("{:016x}.png", hash.finish()));
    if !path.exists() {
        image::save_buffer(&path, &rgba, *w as u32, *h as u32, image::ColorType::Rgba8).ok()?;
    }
    Some(path.to_string_lossy().into_owned())
}
fn item_proxy<'a>(c: &'a Connection, i: &'a Item) -> zbus::Result<Proxy<'a>> {
    Proxy::new(c, i.service.as_str(), i.path.as_str(), ITEM)
}
fn load(c: &Connection, service: String, path: String) -> zbus::Result<Item> {
    let proxy = Proxy::new(
        c,
        service.as_str(),
        path.as_str(),
        "org.freedesktop.DBus.Properties",
    )?;
    let p: Props = proxy.call("GetAll", &(ITEM,))?;
    drop(proxy);
    let owner = zbus::blocking::fdo::DBusProxy::new(c)?
        .get_name_owner(service.as_str().try_into()?)?
        .to_string();
    let attention = string(&p, "Status") == "NeedsAttention";
    let name = if attention && !string(&p, "AttentionIconName").is_empty() {
        string(&p, "AttentionIconName")
    } else {
        string(&p, "IconName")
    };
    let png_path = if attention {
        cache_pixmap(&p, "AttentionIconPixmap").or_else(|| {
            if string(&p, "AttentionIconName").is_empty() {
                cache_pixmap(&p, "IconPixmap")
            } else {
                None
            }
        })
    } else {
        cache_pixmap(&p, "IconPixmap")
    };
    // Read ToolTip as well: some clients provide the title only in this struct.
    let tooltip = p
        .get("ToolTip")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| <(String, Vec<(i32, i32, Vec<u8>)>, String, String)>::try_from(v).ok());
    let mut title = string(&p, "Title");
    if title.is_empty() {
        title = tooltip.map(|t| t.2).unwrap_or_else(|| string(&p, "Id"));
    }
    let theme_path = string(&p, "IconThemePath");
    let menu = p
        .get("Menu")
        .and_then(|v| <&zbus::zvariant::ObjectPath>::try_from(v).ok())
        .map(ToString::to_string)
        .unwrap_or_default();
    Ok(Item {
        id: string(&p, "Id"),
        service,
        path,
        title,
        status: string(&p, "Status"),
        icon: Icon {
            name: Some(name).filter(|s| !s.is_empty()),
            theme_path: Some(theme_path).filter(|s| !s.is_empty()),
            png_path,
        },
        owner,
        menu,
        item_is_menu: boolean(&p, "ItemIsMenu", false),
    })
}
fn publish(items: &Registry) {
    crate::bus::publish(
        "tray",
        &json!({"items":items.lock().unwrap().values().collect::<Vec<_>>()}),
    );
}
enum Event {
    Register(String, String),
    Signal(zbus::Message),
}
struct Watcher {
    tx: mpsc::Sender<Event>,
    items: Registry,
}
#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(
        &self,
        service: String,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<()> {
        let sender = header
            .sender()
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("missing sender".into()))?
            .to_string();
        let (service, path) = if service.starts_with('/') {
            (sender, service)
        } else {
            (service, "/StatusNotifierItem".into())
        };
        self.tx
            .send(Event::Register(service, path))
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }
    fn register_status_notifier_host(&self, _service: String) {}
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items
            .lock()
            .unwrap()
            .values()
            .map(|i| format!("{}{}", i.service, i.path))
            .collect()
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
    #[zbus(signal)]
    async fn status_notifier_item_registered(
        ctxt: &zbus::SignalContext<'_>,
        service: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        ctxt: &zbus::SignalContext<'_>,
        service: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_registered(ctxt: &zbus::SignalContext<'_>) -> zbus::Result<()>;
}
pub fn start() {
    std::thread::spawn(|| {
        if let Err(e) = serve() {
            eprintln!("aylur-shell: tray: {e}");
        }
    });
}
fn serve() -> zbus::Result<()> {
    let c = Connection::session()?;
    let items = ITEMS.get_or_init(Default::default).clone();
    let (tx, rx) = mpsc::channel();
    c.object_server().at(
        PATH,
        Watcher {
            tx: tx.clone(),
            items: items.clone(),
        },
    )?;
    let mut own = c
        .request_name_with_flags(WATCHER, zbus::fdo::RequestNameFlags::DoNotQueue.into())
        .map(|r| r == zbus::fdo::RequestNameReply::PrimaryOwner)
        .unwrap_or(false);
    let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
    c.request_name(host.as_str())?;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::MessageType::Signal)
        .build();
    let signals = MessageIterator::for_match_rule(rule, &c, Some(256))?;
    let signal_tx = tx.clone();
    std::thread::spawn(move || {
        for msg in signals.flatten() {
            if signal_tx.send(Event::Signal(msg)).is_err() {
                break;
            }
        }
    });
    let watcher = Proxy::new(&c, WATCHER, PATH, WATCHER)?;
    let _: Result<(), _> = watcher.call("RegisterStatusNotifierHost", &(host,));
    if own {
        let _ = c.emit_signal(
            None::<&str>,
            PATH,
            WATCHER,
            "StatusNotifierHostRegistered",
            &(),
        );
    }
    if !own {
        if let Ok(registered) = watcher.get_property::<Vec<String>>("RegisteredStatusNotifierItems")
        {
            for s in registered {
                if let Some(n) = s.find('/') {
                    let _ = tx.send(Event::Register(s[..n].into(), s[n..].into()));
                }
            }
        }
    }
    let _ = CONNECTION.set(c.clone());
    publish(&items);
    for event in rx {
        match event {
            Event::Register(service, path) => {
                if let Ok(i) = load(&c, service, path) {
                    let key = format!("{}{}", i.service, i.path);
                    let fresh = items.lock().unwrap().insert(key.clone(), i).is_none();
                    if own && fresh {
                        let _ = c.emit_signal(
                            None::<&str>,
                            PATH,
                            WATCHER,
                            "StatusNotifierItemRegistered",
                            &(key,),
                        );
                    }
                    publish(&items);
                }
            }
            Event::Signal(msg) => {
                let h = msg.header();
                let member = h.member().map(|m| m.as_str()).unwrap_or("");
                let iface = h.interface().map(|m| m.as_str()).unwrap_or("");
                if iface == "org.freedesktop.DBus" && member == "NameOwnerChanged" {
                    if let Ok((name, old, new)) =
                        msg.body().deserialize::<(String, String, String)>()
                    {
                        if !old.is_empty() && old != new {
                            let removed: Vec<String> = items
                                .lock()
                                .unwrap()
                                .iter()
                                .filter(|(_, i)| i.service == name || i.owner == name)
                                .map(|(k, _)| k.clone())
                                .collect();
                            for key in removed {
                                items.lock().unwrap().remove(&key);
                                if own {
                                    let _ = c.emit_signal(
                                        None::<&str>,
                                        PATH,
                                        WATCHER,
                                        "StatusNotifierItemUnregistered",
                                        &(key,),
                                    );
                                }
                            }
                            publish(&items);
                        }
                        if !own && name == WATCHER && new.is_empty() {
                            own = c
                                .request_name_with_flags(
                                    WATCHER,
                                    zbus::fdo::RequestNameFlags::DoNotQueue.into(),
                                )
                                .is_ok_and(|r| r == zbus::fdo::RequestNameReply::PrimaryOwner);
                            if own {
                                let _ = c.emit_signal(
                                    None::<&str>,
                                    PATH,
                                    WATCHER,
                                    "StatusNotifierHostRegistered",
                                    &(),
                                );
                            }
                        }
                        if !own && name == WATCHER && !new.is_empty() {
                            let _: Result<(), _> = watcher.call(
                                "RegisterStatusNotifierHost",
                                &(format!("org.kde.StatusNotifierHost-{}", std::process::id()),),
                            );
                        }
                    }
                } else if iface == WATCHER && !own && member == "StatusNotifierItemRegistered" {
                    if let Ok(s) = msg.body().deserialize::<String>() {
                        if let Some(n) = s.find('/') {
                            let _ = tx.send(Event::Register(s[..n].into(), s[n..].into()));
                        }
                    }
                } else if iface == WATCHER && !own && member == "StatusNotifierItemUnregistered" {
                    if let Ok(s) = msg.body().deserialize::<String>() {
                        items.lock().unwrap().remove(&s);
                        publish(&items);
                    }
                } else if iface == ITEM || iface == "org.freedesktop.DBus.Properties" {
                    let sender = h.sender().map(|s| s.as_str()).unwrap_or("");
                    let path = h.path().map(|s| s.as_str()).unwrap_or("");
                    let targets: Vec<Item> = items
                        .lock()
                        .unwrap()
                        .values()
                        .filter(|i| i.owner == sender && i.path == path)
                        .cloned()
                        .collect();
                    for i in targets {
                        let _ = tx.send(Event::Register(i.service, i.path));
                    }
                }
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub enum Action {
    Activate,
    Secondary,
    Menu(i32),
    Scroll(i32),
    Click(i32),
}
/// Query the actual root pointer so coordinates are physical X11 screen pixels.
fn pointer() -> (i32, i32) {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::ConnectionExt as _;
    x11rb::connect(None)
        .ok()
        .and_then(|(c, s)| c.query_pointer(c.setup().roots[s].root).ok()?.reply().ok())
        .map(|p| (p.root_x as i32, p.root_y as i32))
        .unwrap_or((0, 0))
}
pub fn action(key: String, action: Action) {
    std::thread::spawn(move || {
        let Some(c) = CONNECTION.get() else {
            return;
        };
        let i = ITEMS
            .get()
            .and_then(|items| items.lock().ok()?.get(&key).cloned());
        let Some(i) = i else {
            return;
        };
        let Ok(p) = item_proxy(c, &i) else {
            return;
        };
        let (x, y) = pointer();
        match action {
            Action::Activate => {
                if i.item_is_menu || p.call::<_, _, ()>("Activate", &(x, y)).is_err() {
                    open_menu(c, &i, 0);
                }
            }
            Action::Secondary => {
                let _: Result<(), _> = p.call("SecondaryActivate", &(x, y));
            }
            Action::Scroll(delta) => {
                let _: Result<(), _> = p.call("Scroll", &(delta, "vertical"));
            }
            Action::Menu(parent) => open_menu(c, &i, parent),
            Action::Click(id) => {
                if let Ok(m) = Proxy::new(
                    c,
                    i.service.as_str(),
                    i.menu.as_str(),
                    "com.canonical.dbusmenu",
                ) {
                    let _: Result<(), _> = m.call("Event", &(id, "clicked", ZValue::I32(0), 0u32));
                }
            }
        }
    });
}
fn menu_node(id: i32, p: Props, children: Vec<OwnedValue>, depth: usize) -> Value {
    let mut nodes = Vec::new();
    if depth < 16 {
        for child in children {
            if let Ok((id, p, c)) = <(i32, Props, Vec<OwnedValue>)>::try_from(child) {
                nodes.push(menu_node(id, p, c, depth + 1));
            }
        }
    }
    json!({"id":id,"label":string(&p,"label"),"separator":string(&p,"type")=="separator","enabled":boolean(&p,"enabled",true),"visible":boolean(&p,"visible",true),"toggle":string(&p,"toggle-type"),"checked":integer(&p,"toggle-state")==1,"submenu":string(&p,"children-display")=="submenu","children":nodes})
}
fn open_menu(c: &Connection, i: &Item, parent: i32) {
    if i.menu.is_empty() || i.menu == "/" {
        context_menu(c, i);
        return;
    }
    let Ok(m) = Proxy::new(
        c,
        i.service.as_str(),
        i.menu.as_str(),
        "com.canonical.dbusmenu",
    ) else {
        return;
    };
    let _: Result<bool, _> = m.call("AboutToShow", &(parent,));
    let layout: zbus::Result<MenuLayout> =
        m.call("GetLayout", &(parent, -1i32, Vec::<String>::new()));
    if let Ok((_, (id, p, children))) = layout {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        crate::bus::publish(
            "tray_menu",
            &json!({"key":format!("{}{}",i.service,i.path),"title":i.title,"root":menu_node(id,p,children,0),"seq":SEQ.fetch_add(1,std::sync::atomic::Ordering::Relaxed)}),
        );
    } else {
        context_menu(c, i);
    }
}
fn context_menu(c: &Connection, i: &Item) {
    if let Ok(p) = item_proxy(c, i) {
        let _: Result<(), _> = p.call("ContextMenu", &pointer());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn argb_network_order() {
        assert_eq!(
            pixmap_rgba(2, 1, &[128, 255, 3, 4, 0, 1, 2, 3]),
            Some(vec![255, 3, 4, 128, 1, 2, 3, 0])
        );
    }
    #[test]
    fn reject_bad_pixmaps() {
        for (w, h, b) in [
            (0, 1, vec![]),
            (-1, 1, vec![]),
            (2, 2, vec![0; 15]),
            (i32::MAX, 2, vec![]),
        ] {
            assert!(pixmap_rgba(w, h, &b).is_none());
        }
    }
    #[test]
    fn item_model() {
        let i = Item {
            id: "telegram".into(),
            service: ":1.23".into(),
            path: "/StatusNotifierItem".into(),
            status: "Passive".into(),
            ..Default::default()
        };
        assert!(!i.visible());
        let v = serde_json::to_value(&i).unwrap();
        assert!(v.get("owner").is_none());
        assert_eq!(serde_json::from_value::<Item>(v).unwrap(), i);
    }
}
