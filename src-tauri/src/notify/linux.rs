//! The freedesktop notification service, over D-Bus.
use super::{Desktop, OnClick};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::blocking::{Connection, Proxy, connection::Builder, fdo::DBusProxy};
use zbus::names::BusName;
use zbus::zvariant::Value;

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// A desktop that does not answer costs one notification, not the thread.
const TIMEOUT: Duration = Duration::from_secs(5);

/// The notification each chat has on the desktop.
type Shown = Arc<Mutex<HashMap<String, u32>>>;

struct Link {
    proxy: Proxy<'static>,
    /// The service reads the body as markup, so an answer's `<` must be escaped.
    markup: bool,
    /// The service's connection: another one is a restarted service, which knows none of the ids.
    owner: Option<String>,
}

impl Link {
    fn owner_now(&self) -> Option<String> {
        let bus = DBusProxy::new(self.proxy.connection()).ok()?;
        bus.get_name_owner(BusName::try_from(SERVICE).ok()?).ok().map(|o| o.to_string())
    }
}

pub struct Linux {
    /// The bus to use (None: the session's; tests have their own).
    address: Option<String>,
    icon: Option<PathBuf>,
    on_click: OnClick,
    shown: Shown,
    link: Option<Link>,
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

impl Linux {
    pub(super) fn new(address: Option<String>, icon: Option<PathBuf>, on_click: OnClick) -> Self {
        Self { address, icon, on_click, shown: Shown::default(), link: None }
    }

    fn connect(&self) -> zbus::Result<Link> {
        let builder = match &self.address {
            Some(a) => Builder::address(a.as_str())?,
            None => Builder::session()?,
        };
        let conn: Connection = builder.method_timeout(TIMEOUT).build()?;
        let proxy = Proxy::new_owned(conn, SERVICE, PATH, SERVICE)?;
        let signals = proxy.receive_all_signals()?;
        let (shown, on_click) = (self.shown.clone(), self.on_click.clone());
        std::thread::Builder::new().name("notify-clicks".into()).spawn(move || {
            for m in signals {
                let header = m.header();
                let name = header.member().map(|n| n.to_string()).unwrap_or_default();
                // Every program's notifications are heard here: only ours have a chat.
                let chat = |id: u32| shown.lock().unwrap().iter().find(|(_, n)| **n == id).map(|(c, _)| c.clone());
                match name.as_str() {
                    "ActionInvoked" => {
                        if let Ok((id, _key)) = m.body().deserialize::<(u32, String)>() {
                            if let Some(conv) = chat(id) {
                                on_click(&conv);
                            }
                        }
                    }
                    "NotificationClosed" => {
                        if let Ok((id, _why)) = m.body().deserialize::<(u32, u32)>() {
                            shown.lock().unwrap().retain(|_, n| *n != id);
                        }
                    }
                    _ => {}
                }
            }
        })?;
        Ok(Link { proxy, markup: false, owner: None })
    }

    /// Notice a service that was restarted, or left when idle: a new one counts its ids from the
    /// start, so an old id may be another chat's by now, or another program's.
    fn follow_service(&mut self) -> zbus::Result<()> {
        let Some(link) = &mut self.link else { return Ok(()) };
        let owner = link.owner_now();
        if owner.is_some() && owner == link.owner {
            return Ok(());
        }
        self.shown.lock().unwrap().clear();
        // Starts the service where the bus can.
        let caps: Vec<String> = link.proxy.call("GetCapabilities", &())?;
        link.markup = caps.iter().any(|c| c == "body-markup");
        link.owner = link.owner_now();
        Ok(())
    }

    /// The service or the bus failed: the next notification starts anew.
    fn give_up(&mut self, e: zbus::Error) {
        eprintln!("edgemate: notifications: {e}");
        self.shown.lock().unwrap().clear();
        if let Some(link) = self.link.take() {
            // Also ends the thread that waits for clicks on it.
            let _ = link.proxy.connection().clone().close();
        }
    }
}

impl Desktop for Linux {
    fn show(&mut self, conv: &str, body: &str) {
        if self.link.is_none() {
            match self.connect() {
                Ok(link) => self.link = Some(link),
                Err(e) => return self.give_up(e),
            }
        }
        if let Err(e) = self.follow_service() {
            return self.give_up(e);
        }
        let Some(link) = &self.link else { return };
        let body = if link.markup { escape(body) } else { body.to_string() };
        let icon = self.icon.as_ref().filter(|p| p.exists()).and_then(|p| tauri::Url::from_file_path(p).ok()).map_or_else(|| "edgemate".to_string(), String::from);
        let hints: HashMap<&str, Value> = HashMap::from([("desktop-entry", Value::from("Edgemate"))]);
        // "default" is a click on the notification itself: no button is drawn for it.
        let actions = ["default", "Open"];
        // Held until the id is known, so a click that comes at once finds its chat.
        let mut shown = self.shown.lock().unwrap();
        let old = shown.get(conv).copied().unwrap_or(0);
        let args = ("Edgemate", old, icon.as_str(), "Edgemate", body.as_str(), &actions[..], hints, -1i32);
        match link.proxy.call::<_, _, u32>("Notify", &args) {
            Ok(id) => {
                shown.insert(conv.to_string(), id);
            }
            Err(e) => {
                drop(shown);
                self.give_up(e);
            }
        }
    }

    fn withdraw(&mut self, conv: &str) {
        if !self.shown.lock().unwrap().contains_key(conv) {
            return;
        }
        // A restarted service took them all away: nothing to close.
        if self.link.as_ref().is_some_and(|l| l.owner_now() != l.owner) {
            return self.shown.lock().unwrap().clear();
        }
        let id = self.shown.lock().unwrap().remove(conv);
        if let (Some(id), Some(link)) = (id, &self.link) {
            let _ = link.proxy.call::<_, _, ()>("CloseNotification", &(id,));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::channel;

    /// A bus of the test's own. It knows no services, so nothing of this computer is started on it.
    struct Bus(Child, String, #[allow(dead_code)] tempfile::TempDir);
    impl Bus {
        fn start() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let conf = dir.path().join("bus.conf");
            let policy = r#"<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy>"#;
            std::fs::write(&conf, format!("<busconfig><type>session</type><listen>unix:dir={}</listen><auth>EXTERNAL</auth>{policy}</busconfig>", dir.path().display())).unwrap();
            let mut c = Command::new("dbus-daemon").arg(format!("--config-file={}", conf.display())).args(["--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().expect("dbus-daemon");
            let mut line = String::new();
            BufReader::new(c.stdout.take().unwrap()).read_line(&mut line).unwrap();
            Self(c, line.trim().to_string(), dir)
        }
    }
    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[derive(Debug, PartialEq, Clone)]
    enum Got {
        Notify { replaces: u32, icon: String, title: String, body: String, actions: Vec<String> },
        Close(u32),
    }
    struct Service {
        next: u32,
        got: Arc<Mutex<Vec<Got>>>,
    }
    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Service {
        fn get_capabilities(&self) -> Vec<String> {
            vec!["body".into(), "body-markup".into(), "actions".into()]
        }
        #[allow(clippy::too_many_arguments)]
        fn notify(&mut self, _app: String, replaces: u32, icon: String, title: String, body: String, actions: Vec<String>, _hints: HashMap<String, zbus::zvariant::OwnedValue>, _expire: i32) -> u32 {
            self.got.lock().unwrap().push(Got::Notify { replaces, icon, title, body, actions });
            if replaces != 0 {
                return replaces;
            }
            self.next += 1;
            self.next
        }
        fn close_notification(&mut self, id: u32) {
            self.got.lock().unwrap().push(Got::Close(id));
        }
    }

    #[test]
    fn one_notification_per_chat_and_a_click_names_its_chat() {
        let bus = Bus::start();
        let got: Arc<Mutex<Vec<Got>>> = Default::default();
        let service = Builder::address(bus.1.as_str()).unwrap().name(SERVICE).unwrap().serve_at(PATH, Service { next: 6, got: got.clone() }).unwrap().build().unwrap();
        let (tx, rx) = channel();
        let logo = bus.2.path().join("my logo.png");
        std::fs::write(&logo, "x").unwrap();
        let icon = format!("file://{}/my%20logo.png", bus.2.path().display());
        let mut d = Linux::new(Some(bus.1.clone()), Some(logo), Arc::new(move |c: &str| tx.send(c.to_string()).unwrap()));

        d.show("a", "1 < 2 & 3");
        d.show("b", "other");
        d.show("a", "again");
        {
            let g = got.lock().unwrap();
            assert_eq!(g[0], Got::Notify { replaces: 0, icon, title: "Edgemate".into(), body: "1 &lt; 2 &amp; 3".into(), actions: vec!["default".into(), "Open".into()] });
            assert!(matches!(&g[2], Got::Notify { replaces: 7, body, .. } if body == "again"), "{g:?}");
        }

        let emit = |name: &str, id: u32| match name {
            "ActionInvoked" => service.emit_signal(None::<&str>, PATH, SERVICE, name, &(id, "default")).unwrap(),
            _ => service.emit_signal(None::<&str>, PATH, SERVICE, name, &(id, 2u32)).unwrap(),
        };
        emit("ActionInvoked", 99); // another program's
        emit("ActionInvoked", 8);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "b");

        // One the desktop closed is not replaced or closed again.
        emit("NotificationClosed", 8);
        emit("ActionInvoked", 7);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "a");
        d.withdraw("b");
        d.withdraw("a");
        d.withdraw("a");
        assert_eq!(got.lock().unwrap()[3..], [Got::Close(7)]);
    }

    #[test]
    fn a_restarted_service_starts_with_clean_ids() {
        let bus = Bus::start();
        let got: Arc<Mutex<Vec<Got>>> = Default::default();
        let start = || Builder::address(bus.1.as_str()).unwrap().name(SERVICE).unwrap().serve_at(PATH, Service { next: 0, got: got.clone() }).unwrap().build().unwrap();
        let (tx, rx) = channel();
        let mut d = Linux::new(Some(bus.1.clone()), None, Arc::new(move |c: &str| tx.send(c.to_string()).unwrap()));
        let old = start();
        d.show("a", "one"); // id 1
        d.show("z", "two"); // id 2
        old.close().unwrap();
        let new = start();
        d.show("b", "three"); // id 1 again, of the new service
        new.emit_signal(None::<&str>, PATH, SERVICE, "ActionInvoked", &(1u32, "default")).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "b");
        d.withdraw("a");
        d.withdraw("z");
        assert!(!got.lock().unwrap().iter().any(|g| matches!(g, Got::Close(_))), "nothing of the new service is closed");
        // Gone for good: given up, and found again when it is back.
        new.close().unwrap();
        d.show("c", "lost");
        assert!(d.link.is_none() && d.shown.lock().unwrap().is_empty());
        let _back = start();
        d.show("c", "found");
        assert!(matches!(got.lock().unwrap().last(), Some(Got::Notify { body, .. }) if body == "found"));
    }

    #[test]
    fn a_desktop_without_the_service_is_left_alone() {
        let bus = Bus::start();
        let mut d = Linux::new(Some(bus.1.clone()), None, Arc::new(|_: &str| {}));
        d.show("a", "x");
        assert!(d.link.is_none(), "tried again with the next one");
        d.withdraw("a");
    }

    /// Shows a real notification on this desktop: `cargo test --lib notify::linux -- --ignored`.
    #[test]
    #[ignore]
    fn on_the_real_desktop() {
        let logo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("icons/128x128.png");
        let mut d = Linux::new(None, Some(logo), Arc::new(|c: &str| println!("clicked {c}")));
        d.show("a", &super::super::plain("Đã sửa xong **hai lỗi** trong `chatStore.ts`: tin gửi chèn giờ nằm đúng chỗ & danh sách chat cuộn được."));
        assert!(d.shown.lock().unwrap().contains_key("a"));
        std::thread::sleep(Duration::from_secs(4));
    }
}
