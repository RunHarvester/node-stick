//! The stick itself: Android properties, LTE, Wi-Fi hotspot, mobile data, APNs, LEDs, ADB and traffic counters.
//! Everything goes through the stock Android tools (getprop, svc, content, dumpsys) or the `rh-helper.jar` dex.

use std::{
    collections::BTreeMap,
    fs,
    process::{Command, Stdio},
    time::Duration,
};

use serde_json::{Value, json};

pub const HELPER_JAR: &str = "/system/framework/rh-helper.jar";
pub const ADB_ON: &str = "rndis,serial_smd,diag,adb";
pub const ADB_OFF: &str = "rndis";
const RESOLV_CONF: &str = "/data/rh-stick/resolv.conf";

/// Runs a program without a shell (arguments may come from the panel) and returns its stdout, or "" on failure.
pub fn run(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default()
}

pub fn getprop(name: &str) -> String {
    run("/system/bin/getprop", &[name])
}

pub fn setprop(name: &str, value: &str) {
    run("/system/bin/setprop", &[name, value]);
}

pub fn helper(args: &[&str]) -> String {
    let mut full = vec!["/system/bin", "RhHelper"];
    full.extend_from_slice(args);
    Command::new("/system/bin/app_process")
        .env("CLASSPATH", HELPER_JAR)
        .args(&full)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default()
}

// ---------- Wi-Fi hotspot ----------

pub fn wifi_enabled() -> bool {
    matches!(helper(&["state"]).as_str(), "12" | "13")
}

pub fn set_wifi(enabled: bool) {
    helper(&[if enabled { "on" } else { "off" }]);
}

pub fn wifi_ssid() -> String {
    helper(&["ssid"])
}

pub fn set_wifi_config(ssid: &str, password: &str) -> Result<(), String> {
    if !(1..=32).contains(&ssid.len()) {
        return Err("SSID must be 1 to 32 bytes".into());
    }
    if !(8..=63).contains(&password.len()) {
        return Err("Password must be 8 to 63 characters".into());
    }
    match helper(&["config", ssid, password]).as_str() {
        "saved" => Ok(()),
        _ => Err("The hotspot did not accept the settings".into()),
    }
}

pub fn wifi_clients() -> usize {
    fs::read_to_string("/data/misc/dhcp/dnsmasq.leases")
        .map(|text| text.lines().filter(|line| !line.trim().is_empty()).count())
        .unwrap_or(0)
}

// ---------- ADB ----------

pub fn adb_enabled() -> bool {
    getprop("persist.sys.usb.config").contains("adb")
}

pub fn set_adb(enabled: bool) {
    // The stock boot script keeps whichever of the two configs it finds; USB re-enumerates on change.
    setprop("persist.sys.usb.config", if enabled { ADB_ON } else { ADB_OFF });
    run("/system/bin/sync", &[]);
}

// ---------- Mobile data and LTE ----------

pub fn data_enabled() -> bool {
    run("/system/bin/settings", &["get", "global", "mobile_data"]) != "0"
}

pub fn set_data(enabled: bool) {
    run("/system/bin/svc", &["data", if enabled { "enable" } else { "disable" }]);
}

/// The mobile interface and its IPv4 address from `ip -4 -o addr show`, when data is up.
fn parse_mobile_address(text: &str) -> Option<(String, String)> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let iface = parts.nth(1)?.to_string();
        if !iface.starts_with("rmnet") {
            return None;
        }
        let address = parts.skip_while(|part| *part != "inet").nth(1)?;
        Some((iface, address.split('/').next()?.to_string()))
    })
}

/// The value after `name` on the first line of `dumpsys telephony.registry` that starts with it.
fn registry_field(registry: &str, name: &str) -> String {
    registry
        .lines()
        .find_map(|line| line.trim().strip_prefix(name).map(|rest| rest.trim().to_string()))
        .unwrap_or_default()
}

/// Signal from Android 4.4's `SignalStrength:` line: gsm ber cdmaDbm cdmaEcio evdoDbm evdoEcio evdoSnr lteSs
/// lteRsrp lteRsrq lteRssnr lteCqi ... Unknown values are INT_MAX (or 99 for GSM) and come back as `None`.
/// Returns (RSRP dBm, RSRQ dB, RS-SNR in tenths of dB, GSM RSSI dBm).
fn parse_signal(registry: &str) -> [Option<i64>; 4] {
    let signal: Vec<i64> = registry_field(registry, "mSignalStrength=SignalStrength:")
        .split_whitespace()
        .filter_map(|part| part.parse().ok())
        .collect();
    let lte = |index: usize| signal.get(index).copied().filter(|v| v.abs() < 1000 && *v != -1);
    let rssi = signal
        .first()
        .copied()
        .filter(|asu| (0..=31).contains(asu))
        .map(|asu| asu * 2 - 113);
    [lte(8), lte(9), lte(10), rssi]
}

pub fn lte() -> Value {
    let registry = run("/system/bin/dumpsys", &["telephony.registry"]);
    let field = |name: &str| registry_field(&registry, name);
    let [rsrp, rsrq, rssnr, gsm_rssi] = parse_signal(&registry);
    let address = parse_mobile_address(&run("/system/bin/ip", &["-4", "-o", "addr", "show"]));

    json!({
        "sim": getprop("gsm.sim.state"),
        "operator": getprop("gsm.operator.alpha"),
        "operator_code": getprop("gsm.operator.numeric"),
        "sim_operator": getprop("gsm.sim.operator.alpha"),
        "network_type": getprop("gsm.network.type"),
        "roaming": getprop("gsm.operator.isroaming") == "true",
        "data_state": match field("mDataConnectionState=").as_str() { "2" => "connected", "1" => "connecting", "3" => "suspended", _ => "disconnected" },
        "data_enabled": data_enabled(),
        "rsrp": rsrp,
        "rsrq": rsrq,
        "rssnr": rssnr,
        "rssi": gsm_rssi,
        "interface": address.as_ref().map(|(iface, _)| iface.clone()),
        "ip": address.map(|(_, ip)| ip),
        "dns": [getprop("net.dns1"), getprop("net.dns2")],
    })
}

pub fn sim_info() -> BTreeMap<String, String> {
    helper(&["subinfo"])
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

// ---------- APN ----------

/// `content` prints rows as `Row: 0 _id=1, name=Vodafone, apn=internet, ...`.
fn content_rows(text: &str) -> Vec<BTreeMap<String, String>> {
    text.lines()
        .filter_map(|line| {
            line.strip_prefix("Row: ")
                .map(|rest| rest.split_once(' ').map_or(rest, |(_, fields)| fields))
        })
        .map(|fields| {
            fields
                .split(", ")
                .filter_map(|pair| pair.split_once('='))
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        })
        .collect()
}

pub fn apns() -> Value {
    let numeric = getprop("gsm.sim.operator.numeric");
    let preferred = content_rows(&run(
        "/system/bin/content",
        &[
            "query",
            "--uri",
            "content://telephony/carriers/preferapn",
            "--projection",
            "_id",
        ],
    ))
    .into_iter()
    .next()
    .and_then(|row| row.get("_id").cloned());
    let rows = if numeric.is_empty() {
        Vec::new()
    } else {
        content_rows(&run(
            "/system/bin/content",
            &[
                "query",
                "--uri",
                "content://telephony/carriers",
                "--projection",
                "_id:name:apn:user:type",
                "--where",
                &format!("numeric='{}'", numeric.replace('\'', "")),
            ],
        ))
    };
    json!({ "numeric": numeric, "preferred": preferred, "list": rows })
}

pub fn add_apn(name: &str, apn: &str, user: &str, password: &str) -> Result<(), String> {
    let numeric = getprop("gsm.sim.operator.numeric");
    if numeric.len() < 5 {
        return Err("Insert a SIM card first".into());
    }
    let valid = |text: &str| text.chars().all(|c| c.is_ascii_graphic() && c != ',' && c != ':');
    if name.is_empty() || apn.is_empty() || !valid(apn) || !valid(user) || !valid(password) || name.contains(',') {
        return Err("Name and APN are required; no commas or colons".into());
    }
    let (mcc, mnc) = numeric.split_at(3);
    let binds = [
        format!("name:s:{name}"),
        format!("apn:s:{apn}"),
        format!("numeric:s:{numeric}"),
        format!("mcc:s:{mcc}"),
        format!("mnc:s:{mnc}"),
        "type:s:default,supl".to_string(),
        format!("user:s:{user}"),
        format!("password:s:{password}"),
        format!("authtype:i:{}", if user.is_empty() { 0 } else { 3 }),
    ];
    let mut args = vec!["insert", "--uri", "content://telephony/carriers"];
    for bind in &binds {
        args.extend_from_slice(&["--bind", bind]);
    }
    run("/system/bin/content", &args);
    Ok(())
}

pub fn select_apn(id: &str) -> Result<(), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err("Bad APN id".into());
    }
    run(
        "/system/bin/content",
        &[
            "insert",
            "--uri",
            "content://telephony/carriers/preferapn",
            "--bind",
            &format!("apn_id:i:{id}"),
        ],
    );
    Ok(())
}

pub fn delete_apn(id: &str) -> Result<(), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err("Bad APN id".into());
    }
    run(
        "/system/bin/content",
        &[
            "delete",
            "--uri",
            "content://telephony/carriers",
            "--where",
            &format!("_id={id}"),
        ],
    );
    Ok(())
}

// ---------- Traffic, device, DNS, LEDs ----------

/// Bytes received and sent per interface since boot.
pub fn traffic() -> Value {
    parse_net_dev(&fs::read_to_string("/proc/net/dev").unwrap_or_default())
}

fn parse_net_dev(text: &str) -> Value {
    let mut ifaces = serde_json::Map::new();
    for line in text.lines().skip(2) {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let numbers: Vec<u64> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        if numbers.len() >= 9 && numbers[0] + numbers[8] > 0 {
            ifaces.insert(name.trim().to_string(), json!({ "rx": numbers[0], "tx": numbers[8] }));
        }
    }
    Value::Object(ifaces)
}

pub fn device() -> Value {
    let uptime = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|text| text.split_whitespace().next()?.parse::<f64>().ok())
        .unwrap_or(0.0);
    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mem = |key: &str| {
        meminfo
            .lines()
            .find_map(|line| line.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let load = fs::read_to_string("/proc/loadavg").unwrap_or_default();
    json!({
        "model": getprop("ro.product.model"),
        "serial": getprop("ro.serialno"),
        "firmware": getprop("ro.build.display.id"),
        "android": getprop("ro.build.version.release"),
        "uptime_s": uptime as u64,
        "mem_total_kb": mem("MemTotal:"),
        "mem_free_kb": mem("MemFree:") + mem("Cached:") + mem("Buffers:"),
        "load": load.split_whitespace().next().unwrap_or("0"),
        "temp_c": fs::read_to_string("/sys/class/thermal/thermal_zone0/temp").ok().and_then(|t| t.trim().parse::<i64>().ok()),
        "rh_stick": env!("CARGO_PKG_VERSION"),
    })
}

/// musl reads /etc/resolv.conf (a link to this file); Android keeps its resolvers in properties.
pub fn write_resolv_conf() {
    let mut servers: Vec<String> = ["net.dns1", "net.dns2", "net.rmnet0.dns1", "net.rmnet0.dns2"]
        .iter()
        .map(|prop| getprop(prop))
        .filter(|ip| !ip.is_empty() && ip.parse::<std::net::IpAddr>().is_ok())
        .collect();
    servers.dedup();
    servers.extend(["1.1.1.1".to_string(), "8.8.8.8".to_string()]);
    let text: String = servers.iter().take(3).map(|ip| format!("nameserver {ip}\n")).collect();
    if fs::read_to_string(RESOLV_CONF).ok().as_deref() != Some(text.as_str()) {
        let _ = fs::write(RESOLV_CONF, text);
    }
}

/// Nothing on the mobile side may open a connection to the stick (the panel listens on every interface).
pub fn ensure_firewall() {
    let rule = ["INPUT", "-i", "rmnet+", "-m", "state", "--state", "NEW", "-j", "DROP"];
    let check = Command::new("/system/bin/iptables")
        .arg("-C")
        .args(rule)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !check.map(|status| status.success()).unwrap_or(false) {
        let mut insert = vec!["-I"];
        insert.extend_from_slice(&rule);
        run("/system/bin/iptables", &insert);
    }
}

pub fn set_led(name: &str, on: bool) {
    let path = format!("/sys/class/leds/{name}/brightness");
    let want = if on { "255" } else { "0" };
    let current = fs::read_to_string(&path).unwrap_or_default();
    if (current.trim() != "0") != on {
        let _ = fs::write(path, want);
    }
}

pub fn reboot() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(1));
        run("/system/bin/reboot", &[]);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // Trimmed `dumpsys telephony.registry` of a stick registered on LTE.
    const REGISTRY: &str = "last known state:
  mCallState=0
  mDataConnectionState=2
  mSignalStrength=SignalStrength: 99 0 -120 -160 -120 -1 -1 26 -95 -11 128 2147483647 gsm|lte
";

    #[test]
    fn signal_and_data_state_come_from_the_registry() {
        assert_eq!(parse_signal(REGISTRY), [Some(-95), Some(-11), Some(128), None]);
        assert_eq!(registry_field(REGISTRY, "mDataConnectionState="), "2");
        assert_eq!(parse_signal(""), [None, None, None, None]);
    }

    #[test]
    fn gsm_asu_becomes_dbm() {
        let gsm = "  mSignalStrength=SignalStrength: 20 0 -120 -160 -120 -1 -1 99 2147483647 2147483647 2147483647 2147483647 gsm|lte";
        assert_eq!(parse_signal(gsm), [None, None, None, Some(-73)]);
    }

    #[test]
    fn only_the_mobile_interface_counts() {
        let text = "1: lo    inet 127.0.0.1/8 scope host lo\n\
                    23: br0    inet 192.168.100.1/24 brd 192.168.100.255 scope global br0\n\
                    3: rmnet0    inet 10.64.12.7/30 scope global rmnet0";
        assert_eq!(parse_mobile_address(text), Some(("rmnet0".into(), "10.64.12.7".into())));
        assert_eq!(parse_mobile_address("1: lo    inet 127.0.0.1/8 scope host lo"), None);
    }

    #[test]
    fn content_rows_split_into_fields() {
        let text =
            "Row: 0 _id=5, name=Vodafone HU, apn=internet.vodafone.net, user=NULL\nRow: 1 _id=9, name=MMS, apn=mms";
        let rows = content_rows(text);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["_id"], "5");
        assert_eq!(rows[0]["name"], "Vodafone HU");
        assert_eq!(rows[1]["apn"], "mms");
        assert!(content_rows("No result found.").is_empty());
    }

    #[test]
    fn net_dev_keeps_interfaces_with_traffic() {
        let text = "Inter-|   Receive |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes\n\
                      lo:       0       0    0    0    0     0          0         0        0 0 0 0 0 0 0 0\n\
                  rmnet0: 1000      10    0    0    0     0          0         0      500 5 0 0 0 0 0 0\n";
        assert_eq!(parse_net_dev(text), json!({ "rmnet0": { "rx": 1000, "tx": 500 } }));
    }
}
