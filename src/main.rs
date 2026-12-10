//! `rh-stick`: the RunHarvester firmware add-on for UZ801-class LTE sticks on their stock Android.
//! Serves the control panel on port 80, keeps `rh-node` running, and owns the hotspot, data watchdog and LEDs that
//! the disabled stock MifiService used to handle.

mod node;
mod sys;

use std::{
    collections::HashMap,
    fs,
    io::Read,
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
    if fs::write(&tmp, text).is_ok() {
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

    let server = Arc::new(Server::http("0.0.0.0:80").expect("port 80"));
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let (server, app) = (server.clone(), app.clone());
            thread::spawn(move || {
                while let Ok(request) = server.recv() {
                    handle(&app, request);
                }
            })
        })
        .collect();
    for worker in workers {
        let _ = worker.join();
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

fn handle(app: &App, mut request: Request) {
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
        let password = app
            .config
            .lock()
            .unwrap()
            .get("password")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if password.is_empty() || !same(&text("password"), &password) {
            thread::sleep(Duration::from_secs(1));
            return respond(request, 401, json!({ "error": "Wrong password" }), None);
        }
        let token = random_hex(24);
        let mut sessions = app.sessions.lock().unwrap();
        sessions.retain(|_, at| at.elapsed() < SESSION_TTL);
        sessions.insert(token.clone(), Instant::now());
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
