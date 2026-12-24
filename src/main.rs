//! `rh-stick`: the RunHarvester firmware add-on for UZ801-class LTE sticks on their stock Android.
//! Serves the control panel on port 80, keeps `rh-node` running, and owns the hotspot, data watchdog and LEDs that
//! the disabled stock MifiService used to handle.

mod node;
mod sys;

use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::IpAddr,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

const DIR: &str = "/data/rh-stick";
const CONFIG: &str = "/data/rh-stick/config.json";
const INDEX: &str = include_str!("../ui/index.html");
const SESSION_TTL: Duration = Duration::from_secs(12 * 3600);
/// Data counts as stuck after this long without a connection while it is on and the SIM is ready.
const DATA_STUCK: Duration = Duration::from_secs(180);

struct App {
    config: Mutex<Map<String, Value>>,
    /// Held while a password is checked: one guess at a time, however many connections guess.
    login: Mutex<()>,
    sessions: Mutex<HashMap<String, Instant>>,
    status: Mutex<Value>,
    node: node::Node,
}

impl App {
    fn flag(&self, key: &str, default: bool) -> bool {
        self.config
            .lock()
            .unwrap()
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }

    fn save(&self, key: &str, value: Value) {
        let mut config = self.config.lock().unwrap();
        config.insert(key.into(), value);
        write_private(CONFIG, &serde_json::to_string_pretty(&*config).unwrap_or_default());
    }
}

fn write_private(path: &str, text: &str) {
    let tmp = format!("{path}.tmp");
    // Synced before the rename: a stick is unplugged at any time, and an empty config would mean a new password.
    let written = fs::File::create(&tmp).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    if written.is_ok() {
        sys::run("/system/bin/chmod", &["600", &tmp]);
        let _ = fs::rename(&tmp, path);
    }
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut buffer))
        .expect("/dev/urandom");
    buffer.iter().map(|b| format!("{b:02x}")).collect()
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn main() {
    let _ = fs::create_dir_all(format!("{DIR}/bin"));
    let config: Map<String, Value> = fs::read_to_string(CONFIG)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let node_enabled = config.get("node_enabled").and_then(Value::as_bool).unwrap_or(true);
    let app = Arc::new(App {
        config: Mutex::new(config),
        login: Mutex::default(),
        sessions: Mutex::new(HashMap::new()),
        status: Mutex::new(json!({})),
        node: node::Node::start(node_enabled),
    });
    if app
        .config
        .lock()
        .unwrap()
        .get("password")
        .and_then(Value::as_str)
        .unwrap_or("")
        .is_empty()
    {
        // Normally set by install.ps1; without it the panel would be open, so make one up and show it once in logcat.
        let password = random_hex(5);
        eprintln!("rh-stick: no panel password was set; generated {password}");
        app.save("password", json!(password));
    }

    sys::ensure_firewall();
    sys::write_resolv_conf();
    let wifi = app.flag("wifi_enabled", true);
    sys::set_wifi(wifi);

    let background = app.clone();
    thread::spawn(move || housekeeping(&background));

    // The panel may be the only way in (ADB off), so losing the listener must not be the end of it.
    loop {
        match Server::http("0.0.0.0:80") {
            Ok(server) => serve(&server, &app),
            Err(error) => eprintln!("rh-stick: cannot listen on port 80: {error}"),
        }
        eprintln!("rh-stick: opening port 80 again in 5 s");
        thread::sleep(Duration::from_secs(5));
    }
}

/// Answers requests until the listener fails (tiny_http stops accepting after any `accept` error). Each request has its
/// own thread: a client that never sends its body or never reads the answer holds only that one.
fn serve(server: &Server, app: &Arc<App>) {
    for request in server.incoming_requests() {
        let app = app.clone();
        // Without memory for a thread the request is dropped; `thread::spawn` would panic.
        let _ = thread::Builder::new().spawn(move || handle(&app, request));
    }
}

/// Refreshes the status the panel reads, keeps DNS and the hotspot as configured, watches data, drives the LEDs.
fn housekeeping(app: &App) {
    let mut tick: u64 = 0;
    let mut slow = json!({});
    let mut node_status = Default::default();
    let mut data_down_since: Option<Instant> = None;
    loop {
        let lte = sys::lte();
        if tick.is_multiple_of(10) {
            sys::ensure_firewall();
            sys::write_resolv_conf();
            let wifi_on = sys::wifi_enabled();
            let wanted = app.flag("wifi_enabled", true);
            if wifi_on != wanted {
                sys::set_wifi(wanted);
            }
            slow = json!({
                "wifi": { "enabled": wanted, "running": wifi_on, "ssid": sys::wifi_ssid(), "clients": sys::wifi_clients() },
                "sim_info": sys::sim_info(),
            });
        }
        if tick.is_multiple_of(3) {
            node_status = app.node.status_map();
        }

        let sim_ready = lte["sim"] == "READY";
        let connected = lte["data_state"] == "connected";
        if sim_ready && lte["data_enabled"] == true && !connected {
            let since = *data_down_since.get_or_insert_with(Instant::now);
            if since.elapsed() > DATA_STUCK {
                eprintln!("rh-stick: mobile data stuck, toggling it");
                sys::set_data(false);
                thread::sleep(Duration::from_secs(3));
                sys::set_data(true);
                data_down_since = Some(Instant::now());
            }
        } else {
            data_down_since = None;
        }
        sys::set_led("green", connected);
        sys::set_led("red", !sim_ready || lte["operator"].as_str().unwrap_or("").is_empty());
        sys::set_led("wifi", app.flag("wifi_enabled", true));

        *app.status.lock().unwrap() = json!({
            "lte": lte,
            "wifi": slow["wifi"],
            "sim_info": slow["sim_info"],
            "traffic": sys::traffic(),
            "device": sys::device(),
            "adb": sys::adb_enabled(),
            "node": app.node.snapshot(&node_status),
        });
        tick += 1;
        thread::sleep(Duration::from_secs(3));
    }
}

fn respond(request: Request, code: u16, body: Value, cookie: Option<String>) {
    let mut response = Response::from_string(body.to_string())
        .with_status_code(code)
        .with_header(Header::from_bytes("Content-Type", "application/json").unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
    if let Some(cookie) = cookie {
        response = response.with_header(Header::from_bytes("Set-Cookie", cookie).unwrap());
    }
    let _ = request.respond(response);
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn session_of(request: &Request) -> Option<String> {
    header(request, "Cookie")?
        .split(';')
        .find_map(|part| part.trim().strip_prefix("rhs="))
        .map(str::to_string)
}

/// The panel is for the USB link and the hotspot. A connection from a public address is the node itself, asked by a
/// proxy job to open the stick's own public IP: that goes over loopback, past the firewall rule for the mobile side.
fn is_local(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(ip) if ip.is_private() || ip.is_loopback() || ip.is_link_local())
}

fn handle(app: &App, mut request: Request) {
    if !request.remote_addr().is_some_and(|peer| is_local(peer.ip())) {
        return respond(request, 403, json!({ "error": "local network only" }), None);
    }
    let method = request.method().clone();
    let path = request.url().split('?').next().unwrap_or("/").to_string();

    if method == Method::Get && (path == "/" || path == "/index.html") {
        let response = Response::from_string(INDEX)
            .with_header(Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap())
            .with_header(Header::from_bytes("X-Frame-Options", "DENY").unwrap())
            .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
        let _ = request.respond(response);
        return;
    }
    if !path.starts_with("/api/") {
        return respond(request, 404, json!({ "error": "not found" }), None);
    }

    let mut body = String::new();
    if method == Method::Post {
        // Same-site pages cannot set this header without CORS, so it doubles as CSRF protection.
        if header(&request, "X-RH") != Some("1") {
            return respond(request, 403, json!({ "error": "missing header" }), None);
        }
        let _ = request.as_reader().take(64 * 1024).read_to_string(&mut body);
    }
    let input: Map<String, Value> = serde_json::from_str(&body).unwrap_or_default();
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or("").to_string();

    if path == "/api/login" && method == Method::Post {
        let accepted = {
            let _turn = app.login.lock().unwrap();
            let password = app
                .config
                .lock()
                .unwrap()
                .get("password")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let accepted = !password.is_empty() && same(&text("password"), &password);
            if !accepted {
                thread::sleep(Duration::from_secs(1));
            }
            accepted
        };
        if !accepted {
            return respond(request, 401, json!({ "error": "Wrong password" }), None);
        }
        let token = random_hex(24);
        {
            let mut sessions = app.sessions.lock().unwrap();
            sessions.retain(|_, at| at.elapsed() < SESSION_TTL);
            sessions.insert(token.clone(), Instant::now());
        }
        let cookie = format!(
            "rhs={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
            SESSION_TTL.as_secs()
        );
        return respond(request, 200, json!({ "ok": true }), Some(cookie));
    }

    let authorized = session_of(&request)
        .and_then(|token| {
            app.sessions
                .lock()
                .unwrap()
                .get(&token)
                .map(|at| at.elapsed() < SESSION_TTL)
        })
        .unwrap_or(false);
    if !authorized {
        return respond(request, 401, json!({ "error": "Sign in" }), None);
    }

    let result: Result<Value, String> = match (method, path.as_str()) {
        (Method::Get, "/api/status") => Ok(app.status.lock().unwrap().clone()),
        (Method::Post, "/api/logout") => {
            if let Some(token) = session_of(&request) {
                app.sessions.lock().unwrap().remove(&token);
            }
            Ok(json!({ "ok": true }))
        }
        (Method::Get, "/api/node/log") => Ok(json!({ "lines": app.node.log() })),
        (Method::Post, "/api/node") => {
            let enabled = input.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            app.save("node_enabled", json!(enabled));
            app.node.set_enabled(enabled);
            Ok(json!({ "ok": true }))
        }
        (Method::Post, "/api/node/restart") => {
            app.node.restart();
            Ok(json!({ "ok": true }))
        }
        (Method::Post, "/api/node/login/start") => app.node.login_start().map(|_| json!({ "ok": true })),
        (Method::Get, "/api/node/login") => Ok(app.node.login_state()),
        (Method::Post, "/api/node/login/code") => app.node.login_code(&text("code")).map(|_| json!({ "ok": true })),
        (Method::Post, "/api/node/login/cancel") => {
            app.node.login_cancel();
            Ok(json!({ "ok": true }))
        }
        (Method::Post, "/api/node/logout") => Ok(json!({ "output": app.node.logout() })),
        (Method::Post, "/api/node/limits") => app.node.set_limits(&input).map(|output| json!({ "output": output })),
        (Method::Post, "/api/wifi") => {
            let mut outcome = Ok(json!({ "ok": true }));
            if input.contains_key("ssid") {
                outcome = sys::set_wifi_config(&text("ssid"), &text("password")).map(|_| json!({ "ok": true }));
            }
            if let Some(enabled) = input.get("enabled").and_then(Value::as_bool) {
                app.save("wifi_enabled", json!(enabled));
                sys::set_wifi(enabled);
            }
            outcome
        }
        (Method::Post, "/api/data") => {
            sys::set_data(input.get("enabled").and_then(Value::as_bool).unwrap_or(true));
            Ok(json!({ "ok": true }))
        }
        (Method::Get, "/api/apn") => Ok(sys::apns()),
        (Method::Post, "/api/apn") => match text("action").as_str() {
            "add" => sys::add_apn(&text("name"), &text("apn"), &text("user"), &text("password")),
            "select" => sys::select_apn(&text("id")),
            "delete" => sys::delete_apn(&text("id")),
            _ => Err("Unknown action".into()),
        }
        .map(|_| json!({ "ok": true })),
        (Method::Post, "/api/adb") => {
            sys::set_adb(input.get("enabled").and_then(Value::as_bool).unwrap_or(true));
            Ok(json!({ "ok": true }))
        }
        (Method::Post, "/api/password") => {
            let current = app
                .config
                .lock()
                .unwrap()
                .get("password")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let new = text("new");
            if !same(&text("old"), &current) {
                Err("The current password is wrong".into())
            } else if new.chars().count() < 6 {
                Err("Use at least 6 characters".into())
            } else {
                app.save("password", json!(new));
                // Whoever signed in with the old password is out; this browser stays in.
                let current = session_of(&request);
                app.sessions
                    .lock()
                    .unwrap()
                    .retain(|token, _| Some(token) == current.as_ref());
                Ok(json!({ "ok": true }))
            }
        }
        (Method::Post, "/api/reboot") => {
            sys::reboot();
            Ok(json!({ "ok": true }))
        }
        _ => Err("not found".into()),
    };
    match result {
        Ok(value) => respond(request, 200, value, None),
        Err(error) => respond(request, 400, json!({ "error": error }), None),
    }
}

#[cfg(test)]
mod tests {
    use std::net::{SocketAddr, TcpStream};

    use super::*;

    fn app() -> Arc<App> {
        Arc::new(App {
            config: Mutex::new(Map::from_iter([("password".to_string(), json!("secret"))])),
            login: Mutex::default(),
            sessions: Mutex::default(),
            status: Mutex::default(),
            node: node::Node::start(false),
        })
    }

    fn started() -> (Arc<Server>, SocketAddr, thread::JoinHandle<()>) {
        let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
        let address = server.server_addr().to_ip().unwrap();
        let served = server.clone();
        let worker = thread::spawn(move || serve(&served, &app()));
        (server, address, worker)
    }

    #[test]
    fn stalled_requests_do_not_block_the_panel() {
        let (_server, address, _worker) = started();
        let stalled: Vec<_> = (0..8)
            .map(|_| {
                let mut stream = TcpStream::connect(address).unwrap();
                stream
                    .write_all(b"POST /api/login HTTP/1.1\r\nHost: x\r\nX-RH: 1\r\nContent-Length: 5000\r\n\r\n")
                    .unwrap();
                stream
            })
            .collect();
        thread::sleep(Duration::from_millis(300));

        let mut stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut start = [0u8; 12];
        stream.read_exact(&mut start).expect("the panel answers");
        assert_eq!(&start, b"HTTP/1.1 200");
        drop(stalled);
    }

    #[test]
    fn only_local_peers_may_open_the_panel() {
        for ip in ["192.168.100.7", "10.0.0.2", "127.0.0.1", "169.254.1.1"] {
            assert!(is_local(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["203.0.113.9", "100.64.0.1", "2001:db8::1"] {
            assert!(!is_local(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn serving_ends_with_the_listener_so_it_can_be_opened_again() {
        let (server, _, worker) = started();
        // tiny_http reports a failed `accept` once and then never delivers another request.
        server.unblock();
        thread::sleep(Duration::from_secs(1));
        assert!(worker.is_finished());
    }
}
