//! Runs `rh-node run`, restarts it when it exits, and drives `rh-node login --manual` for the panel.

use std::{
    collections::{BTreeMap, VecDeque},
    io::{BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

pub const BIN: &str = "/data/rh-stick/bin/rh-node";
pub const DATA_DIR: &str = "/data/rh-stick/node";
/// `rh-node run` exits with 3 when only the owner can fix things (signed out, revoked, started elsewhere).
const NEEDS_OWNER: i32 = 3;
const LOG_LINES: usize = 300;

fn command() -> Command {
    let mut command = Command::new(BIN);
    command
        .env("RH_NODE_DATA_DIR", DATA_DIR)
        .env("RH_NODE_SECRET_STORE", "file")
        .env("HOME", "/data/rh-stick")
        // The log goes to the panel, not a terminal: no ANSI colour codes.
        .env("NO_COLOR", "1")
        .env("RUST_LOG", "info");
    command
}

#[derive(Default)]
struct Inner {
    enabled: bool,
    child: Option<Child>,
    state: String,
    last_exit: Option<i32>,
    started: Option<Instant>,
    log: VecDeque<String>,
    login: Option<Login>,
    /// Bumped to make the supervisor start again at once (after sign-in or a restart request).
    kick: u64,
}

struct Login {
    child: Child,
    stdin: Option<ChildStdin>,
    output: Arc<Mutex<String>>,
}

impl Inner {
    /// Whether a sign-in is still running. Its `login` entry stays until the panel has read the outcome, and a panel
    /// that was closed never does.
    fn login_open(&mut self) -> bool {
        self.login
            .as_mut()
            .is_some_and(|login| matches!(login.child.try_wait(), Ok(None)))
    }
}

#[derive(Clone)]
pub struct Node(Arc<Mutex<Inner>>);

impl Node {
    pub fn start(enabled: bool) -> Node {
        let node = Node(Arc::new(Mutex::new(Inner {
            enabled,
            state: "stopped".into(),
            ..Inner::default()
        })));
        let supervisor = node.clone();
        thread::spawn(move || supervisor.supervise());
        node
    }

    fn push_log(&self, line: String) {
        let mut inner = self.0.lock().unwrap();
        if inner.log.len() >= LOG_LINES {
            inner.log.pop_front();
        }
        inner.log.push_back(line);
    }

    fn supervise(&self) {
        let mut backoff = Duration::from_secs(5);
        loop {
            let (enabled, kick) = {
                let mut inner = self.0.lock().unwrap();
                (inner.enabled && !inner.login_open(), inner.kick)
            };
            if !enabled || self.status_map().get("Signed in").map(String::as_str) != Some("yes") {
                self.set_state(if enabled { "signed_out" } else { "stopped" });
                self.wait_for_kick(kick, Duration::from_secs(5));
                continue;
            }

            // Checked again and started under one lock: while `status` ran, the owner may have switched the node off or
            // opened a sign-in, and neither found a child to stop.
            let mut inner = self.0.lock().unwrap();
            if !inner.enabled || inner.login_open() {
                continue;
            }
            let spawned = command()
                .arg("run")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match spawned {
                Ok(child) => child,
                Err(error) => {
                    drop(inner);
                    self.push_log(format!("rh-stick: cannot start rh-node: {error}"));
                    self.set_state("error");
                    self.wait_for_kick(kick, backoff);
                    continue;
                }
            };
            for stream in [
                child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
                child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
            ]
            .into_iter()
            .flatten()
            {
                let node = self.clone();
                thread::spawn(move || {
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        node.push_log(line);
                    }
                });
            }
            inner.child = Some(child);
            inner.state = "running".into();
            inner.started = Some(Instant::now());
            drop(inner);

            let code = loop {
                thread::sleep(Duration::from_millis(500));
                let mut inner = self.0.lock().unwrap();
                match inner.child.as_mut().map(|child| child.try_wait()) {
                    Some(Ok(Some(status))) => break status.code().unwrap_or(-1),
                    Some(Ok(None)) => continue,
                    _ => break -1,
                }
            };
            let ran_for = {
                let mut inner = self.0.lock().unwrap();
                inner.child = None;
                inner.last_exit = Some(code);
                inner.started.take().map(|at| at.elapsed()).unwrap_or_default()
            };
            self.push_log(format!("rh-stick: rh-node exited with code {code}"));
            if ran_for > Duration::from_secs(300) {
                backoff = Duration::from_secs(5);
            }
            if code == NEEDS_OWNER {
                self.set_state("needs_attention");
                self.wait_for_kick(kick, Duration::from_secs(3600));
            } else {
                self.set_state("restarting");
                self.wait_for_kick(kick, backoff);
                backoff = (backoff * 2).min(Duration::from_secs(300));
            }
        }
    }

    fn set_state(&self, state: &str) {
        self.0.lock().unwrap().state = state.into();
    }

    fn wait_for_kick(&self, seen: u64, limit: Duration) {
        let until = Instant::now() + limit;
        while Instant::now() < until && self.0.lock().unwrap().kick == seen {
            thread::sleep(Duration::from_millis(500));
        }
    }

    /// Stops the running node (SIGTERM, then SIGKILL) and lets the supervisor decide again.
    fn stop_child(&self) {
        let pid = self.0.lock().unwrap().child.as_ref().map(Child::id);
        if let Some(pid) = pid {
            crate::sys::run("/system/bin/kill", &[&pid.to_string()]);
            for _ in 0..20 {
                thread::sleep(Duration::from_millis(250));
                if self.0.lock().unwrap().child.is_none() {
                    return;
                }
            }
            if let Some(child) = self.0.lock().unwrap().child.as_mut() {
                let _ = child.kill();
            }
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.0.lock().unwrap().enabled = enabled;
        if !enabled {
            self.stop_child();
        }
        self.0.lock().unwrap().kick += 1;
    }

    pub fn restart(&self) {
        self.stop_child();
        self.0.lock().unwrap().kick += 1;
    }

    /// `rh-node status` as `key -> value`; nested limit lines keep their own keys.
    pub fn status_map(&self) -> BTreeMap<String, String> {
        let output = command()
            .arg("status")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let text = output
            .map(|out| String::from_utf8_lossy(&out.stdout).to_string())
            .unwrap_or_default();
        text.lines()
            .filter_map(|line| line.split_once(':'))
            .map(|(key, value)| (key.trim().to_string(), value.trim().to_string()))
            .filter(|(_, value)| !value.is_empty())
            .collect()
    }

    pub fn snapshot(&self, status: &BTreeMap<String, String>) -> Value {
        let inner = self.0.lock().unwrap();
        json!({
            "enabled": inner.enabled,
            "state": inner.state,
            "last_exit": inner.last_exit,
            "uptime_s": inner.started.map(|at| at.elapsed().as_secs()),
            "login_open": inner.login.is_some(),
            "status": status,
            "version": crate::sys::run(BIN, &["--version"]),
        })
    }

    pub fn log(&self) -> Vec<String> {
        self.0.lock().unwrap().log.iter().cloned().collect()
    }

    pub fn login_start(&self) -> Result<(), String> {
        self.stop_child();
        let mut inner = self.0.lock().unwrap();
        if let Some(mut old) = inner.login.take() {
            let _ = old.child.kill();
            let _ = old.child.wait();
        }
        let mut child = command()
            .args(["login", "--manual"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("cannot start rh-node: {error}"))?;
        let output = Arc::new(Mutex::new(String::new()));
        for stream in [
            child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
            child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let output = output.clone();
            let node = self.clone();
            thread::spawn(move || {
                let mut stream = stream;
                let mut buffer = [0u8; 512];
                while let Ok(read) = stream.read(&mut buffer) {
                    if read == 0 {
                        break;
                    }
                    output
                        .lock()
                        .unwrap()
                        .push_str(&String::from_utf8_lossy(&buffer[..read]));
                }
                // The sign-in ended: the supervisor looks again, whether or not a panel is open to ask.
                node.0.lock().unwrap().kick += 1;
            });
        }
        let stdin = child.stdin.take();
        inner.login = Some(Login { child, stdin, output });
        Ok(())
    }

    pub fn login_code(&self, code: &str) -> Result<(), String> {
        let code = code.trim();
        if code.is_empty() || code.len() > 200 || code.contains(['\n', '\r']) {
            return Err("Paste the code shown on the page".into());
        }
        let mut inner = self.0.lock().unwrap();
        let stdin = inner
            .login
            .as_mut()
            .and_then(|login| login.stdin.as_mut())
            .ok_or("Start the sign-in first")?;
        stdin
            .write_all(format!("{code}\n").as_bytes())
            .map_err(|error| error.to_string())?;
        if let Some(login) = inner.login.as_mut() {
            login.stdin = None;
        }
        Ok(())
    }

    /// The sign-in output so far, and its exit code once it finished (then the node starts again).
    pub fn login_state(&self) -> Value {
        let mut inner = self.0.lock().unwrap();
        let Some(login) = inner.login.as_mut() else {
            return json!({ "open": false });
        };
        let output = login.output.lock().unwrap().clone();
        let url = output
            .split_whitespace()
            .find(|word| word.starts_with("https://"))
            .map(str::to_string);
        let exit = login
            .child
            .try_wait()
            .ok()
            .flatten()
            .map(|status| status.code().unwrap_or(-1));
        if exit.is_some() {
            inner.login = None;
            inner.kick += 1;
        }
        json!({ "open": exit.is_none(), "output": output, "url": url, "exit": exit })
    }

    pub fn login_cancel(&self) {
        let mut inner = self.0.lock().unwrap();
        if let Some(mut login) = inner.login.take() {
            let _ = login.child.kill();
            let _ = login.child.wait();
        }
        inner.kick += 1;
    }

    pub fn logout(&self) -> String {
        self.stop_child();
        let output = command().arg("logout").stdin(Stdio::null()).output();
        self.0.lock().unwrap().kick += 1;
        output
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .unwrap_or_default()
    }

    /// `rh-node limits set` with the panel's values; see `limit_args`.
    pub fn set_limits(&self, limits: &serde_json::Map<String, Value>) -> Result<String, String> {
        let args = limit_args(limits)?;
        let output = command()
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| error.to_string())?;
        let text = String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            return Err(text.trim().to_string());
        }
        self.restart();
        Ok(text.trim().to_string())
    }
}

/// Arguments for `rh-node limits set` from the panel's JSON. Only known flags pass, and values are limited to plain
/// numbers, `off`, booleans and schedule windows, so nothing the panel sends can become another option.
fn limit_args(limits: &serde_json::Map<String, Value>) -> Result<Vec<String>, String> {
    const FLAGS: [&str; 8] = [
        "max-mbit",
        "upload-mbit",
        "daily-gb",
        "monthly-gb",
        "pause-on-battery",
        "pause-on-metered",
        "allow-udp",
        "allow-local-network",
    ];
    let mut args = vec!["limits".to_string(), "set".to_string()];
    for (key, value) in limits {
        let flag = key.replace('_', "-");
        let text = match value {
            Value::Bool(on) => on.to_string(),
            Value::Number(number) => number.to_string(),
            Value::String(text) => text.trim().to_string(),
            _ => return Err(format!("{key}: bad value")),
        };
        if flag == "schedule" {
            for window in text.split(';').map(str::trim).filter(|w| !w.is_empty()) {
                if !window.chars().all(|c| c.is_ascii_alphanumeric() || " :,-".contains(c)) || window.starts_with('-') {
                    return Err("Schedule: use e.g. mon-fri 09:00-18:00; sat,sun 10:00-22:00".into());
                }
                args.extend(["--schedule".to_string(), window.to_string()]);
            }
            if text.is_empty() {
                args.push("--clear-schedule".to_string());
            }
            continue;
        }
        let plain = !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
        if !FLAGS.contains(&flag.as_str()) || !plain {
            return Err(format!("{key}: bad value"));
        }
        args.extend([format!("--{flag}"), text]);
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(value: Value) -> Result<Vec<String>, String> {
        limit_args(value.as_object().unwrap())
    }

    #[test]
    fn a_finished_sign_in_is_not_open_though_nobody_asked_for_it() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        child.wait().unwrap();
        let mut inner = Inner {
            login: Some(Login {
                child,
                stdin: None,
                output: Arc::default(),
            }),
            ..Inner::default()
        };
        assert!(!inner.login_open());
    }

    #[test]
    fn panel_values_become_limit_flags() {
        let got =
            args(json!({ "max_mbit": "10", "allow_udp": false, "schedule": "mon-fri 09:00-18:00; sat 10:00-12:00" }))
                .unwrap();
        assert_eq!(
            got,
            [
                "limits",
                "set",
                "--allow-udp",
                "false",
                "--max-mbit",
                "10",
                "--schedule",
                "mon-fri 09:00-18:00",
                "--schedule",
                "sat 10:00-12:00"
            ]
        );
        assert_eq!(
            args(json!({ "schedule": "" })).unwrap(),
            ["limits", "set", "--clear-schedule"]
        );
        assert_eq!(
            args(json!({ "daily_gb": "off" })).unwrap(),
            ["limits", "set", "--daily-gb", "off"]
        );
    }

    #[test]
    fn unknown_flags_and_option_injection_are_refused() {
        assert!(args(json!({ "data_dir": "/tmp" })).is_err());
        assert!(args(json!({ "max_mbit": "10 --data-dir /tmp" })).is_err());
        assert!(args(json!({ "max_mbit": "" })).is_err());
        assert!(args(json!({ "schedule": "--data-dir x" })).is_err());
        assert!(args(json!({ "max_mbit": [1] })).is_err());
    }
}
