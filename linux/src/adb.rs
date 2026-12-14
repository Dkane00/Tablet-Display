//! Watches adb for the tablet being plugged in, then sets up the USB tunnel
//! (`adb reverse`) and opens the tablet app.
//!
//! With `wifi = yes` it also uses a tablet that was paired over Android's
//! wireless debugging, for machines whose USB ports and tablet don't get along.

use crate::config::{Config, APP_ACTIVITY, APP_KEY_RECEIVER, APP_PACKAGE};
use crate::key::Keys;
use crate::log;
use std::collections::HashSet;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn adb(cfg: &Config, serial: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(&cfg.adb)
        .arg("-s")
        .arg(serial)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run adb: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!("adb {}: {}{}", args.join(" "), text.trim(), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Wifi adb devices are "address:port", or "adb-...._adb-tls-connect._tcp" when
/// adb found them by itself. Unless asked (`wifi`), they are left alone: taking
/// one over would pull the tablet away from the machine it is plugged into.
fn over_network(serial: &str) -> bool {
    serial.contains(':') || serial.contains("._adb")
}

/// adb serials of the tablets to use: ready, on USB (or wifi, if asked).
fn usb_devices(cfg: &Config) -> Option<Vec<String>> {
    let out = Command::new(&cfg.adb).arg("devices").stdin(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(
        text.lines()
            .skip(1)
            .filter_map(|l| {
                let mut p = l.split_whitespace();
                let serial = p.next()?;
                let state = p.next()?;
                (state == "device" && (cfg.wifi || !over_network(serial))).then(|| serial.to_string())
            })
            .filter(|s| cfg.serial.is_empty() || over_network(s) || *s == cfg.serial)
            // A tablet on wifi that is plugged into a computer belongs to it.
            .filter(|s| !over_network(s) || !plugged_into_computer(&adb(cfg, s, &["shell", "dumpsys", "usb"]).unwrap_or_default()))
            .collect(),
    )
}

/// True if `dumpsys usb` says a computer is talking to the tablet over USB.
/// (Charging alone does not count, nor does a USB link that never starts.)
fn plugged_into_computer(dumpsys: &str) -> bool {
    dumpsys.lines().any(|l| l.trim() == "configured=true")
}

/// The addresses of wireless debugging devices on the network, from
/// `avahi-browse -rtp` output.
fn wireless_addresses(browse: &str) -> Vec<String> {
    let mut found: Vec<String> = browse
        .lines()
        .filter_map(|l| {
            // =;interface;IPv4;name;type;domain;host;address;port;text
            let f: Vec<&str> = l.split(';').collect();
            (f.len() > 8 && f[0] == "=" && f[2] == "IPv4").then(|| format!("{}:{}", f[7], f[8]))
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Connects to tablets announcing wireless debugging. Only ones paired with
/// this machine accept; the port changes whenever wireless debugging restarts,
/// so it is looked up each time.
fn connect_wireless(cfg: &Config) -> Result<(), String> {
    let out = Command::new("timeout")
        .args(["8", "avahi-browse", "-rtp", "_adb-tls-connect._tcp"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not look for wireless tablets: {e}"))?;
    if out.status.code() == Some(127) {
        return Err("wifi = yes needs avahi-browse (the avahi-utils package)".into());
    }
    let devices = Command::new(&cfg.adb).arg("devices").stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    let devices = String::from_utf8_lossy(&devices.stdout).to_string();
    for address in wireless_addresses(&String::from_utf8_lossy(&out.stdout)) {
        let have = devices.lines().any(|l| l.split_whitespace().eq([address.as_str(), "device"]));
        if !have {
            // Fails quietly for tablets that are not paired with us.
            let _ = Command::new("timeout").args(["8", &cfg.adb, "connect", &address]).stdin(Stdio::null()).output();
        }
    }
    Ok(())
}

/// Gives the app its key. The command goes in on stdin, so the key never shows
/// in this computer's process list.
fn send_key(cfg: &Config, serial: &str, key: &str) -> Result<(), String> {
    let mut child = Command::new(&cfg.adb)
        .args(["-s", serial, "shell"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run adb: {e}"))?;
    // --include-stopped-packages: a just installed app has never run.
    let command = format!("am broadcast --include-stopped-packages -n {APP_KEY_RECEIVER} --es key {key}\n");
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(command.as_bytes()).map_err(|e| format!("could not send the key: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| format!("could not run adb: {e}"))?;
    // The receiver answers 1; an app too old to have it leaves 0.
    if String::from_utf8_lossy(&out.stdout).contains("result=1") {
        Ok(())
    } else {
        Err("the app did not take the key — update the app on the tablet".into())
    }
}

fn connect_tablet(cfg: &Config, serial: &str, keys: &Keys) -> Result<bool, String> {
    let has_app = adb(cfg, serial, &["shell", "pm", "path", APP_PACKAGE]).unwrap_or_default();
    if !has_app.contains("package:") {
        return Ok(false); // some other phone or radio — leave it alone
    }
    let port = format!("tcp:{}", cfg.port);
    adb(cfg, serial, &["reverse", &port, &port])?;
    // If this fails (an older app), carry on: the app is turned away when it
    // connects, and that gets the key sent again.
    if let Err(e) = send_key(cfg, serial, &keys.renew(serial)?) {
        log(&format!("tablet {serial}: {e}"));
    }
    adb(cfg, serial, &["shell", "am", "start", "-n", APP_ACTIVITY])?;
    Ok(true)
}

/// Lets the tablet reach a port of this machine over the cable.
pub fn tunnel(cfg: &Config, tablet_port: u16, here: u16) -> Result<(), String> {
    let serials = usb_devices(cfg).ok_or("adb is not answering")?;
    let (from, to) = (format!("tcp:{tablet_port}"), format!("tcp:{here}"));
    let mut done = false;
    for serial in serials {
        if adb(cfg, &serial, &["shell", "pm", "path", APP_PACKAGE]).unwrap_or_default().contains("package:") {
            adb(cfg, &serial, &["reverse", &from, &to])?;
            done = true;
        }
    }
    done.then_some(()).ok_or("no tablet with the app is connected".into())
}

/// Runs forever. A tablet is set up once when it appears; unplugging and
/// plugging back in starts it again. A device without the app is looked at
/// again every few rounds, so the app can be installed while it is plugged in.
pub fn watch(cfg: Config, keys: Arc<Keys>) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut without_app: HashSet<String> = HashSet::new();
    let mut warned = false;
    let mut wifi_warned = false;
    let mut round = 0u32;
    let mut resent: Option<Instant> = None;
    loop {
        // Looking around the network takes a moment: every fifth time is enough.
        if cfg.wifi && round % 5 == 0 {
            if let Err(e) = connect_wireless(&cfg) {
                if !wifi_warned {
                    log(&e);
                    wifi_warned = true;
                }
            }
        }
        if round % 5 == 0 {
            without_app.clear();
        }
        round = round.wrapping_add(1);
        match usb_devices(&cfg) {
            Some(now) => {
                warned = false;
                seen.retain(|s| now.contains(s));
                without_app.retain(|s| now.contains(s));
                keys.keep(&now.iter().cloned().collect());
                // The app may have lost its key (its data was cleared): send it
                // again, but not so often that a stranger's tries keep us busy.
                if resent.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) && keys.rejected.swap(false, Ordering::Relaxed) {
                    for serial in &seen {
                        if let Some(key) = keys.get(serial) {
                            let _ = send_key(&cfg, serial, &key);
                        }
                    }
                    resent = Some(Instant::now());
                }
                for serial in now {
                    if seen.contains(&serial) || without_app.contains(&serial) {
                        continue;
                    }
                    match connect_tablet(&cfg, &serial, &keys) {
                        Ok(true) => {
                            let how = if over_network(&serial) { "found on wifi" } else { "plugged in" };
                            log(&format!("tablet {serial} {how}: tunnel up, app started"));
                            seen.insert(serial);
                        }
                        Ok(false) => {
                            without_app.insert(serial); // not a tablet with our app
                        }
                        Err(e) => log(&format!("tablet {serial}: {e} (will retry)")),
                    }
                }
            }
            None if !warned => {
                log("adb is not answering; will keep trying");
                warned = true;
            }
            None => {}
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wifi_devices_are_not_usb() {
        assert!(super::over_network("192.168.1.5:37123"));
        assert!(super::over_network("adb-R00X000000X-AbCdEf._adb-tls-connect._tcp"));
        assert!(!super::over_network("R00X000000X"));
    }

    #[test]
    fn reads_wireless_tablets() {
        let out = "+;wlan0;IPv4;adb-X-y;_adb-tls-connect._tcp;local\n\
                   =;wlan0;IPv6;adb-X-y;_adb-tls-connect._tcp;local;a.local;fe80::1;43835;\n\
                   =;wlan0;IPv4;adb-X-y;_adb-tls-connect._tcp;local;a.local;10.0.0.5;43835;\n\
                   =;eth0;IPv4;adb-X-y;_adb-tls-connect._tcp;local;a.local;10.0.0.5;43835;\n";
        assert_eq!(super::wireless_addresses(out), ["10.0.0.5:43835"]);
    }

    #[test]
    fn sees_a_tablet_on_a_computer() {
        assert!(super::plugged_into_computer("  connected=true\n      configured=true\n"));
        assert!(!super::plugged_into_computer("      configured=false\n  sink_power=true\n"));
    }
}
