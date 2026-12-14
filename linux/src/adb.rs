//! Watches adb for the tablet being plugged in, then sets up the USB tunnel
//! (`adb reverse`) and opens the tablet app.

use crate::config::{Config, APP_ACTIVITY, APP_PACKAGE};
use crate::log;
use std::collections::HashSet;
use std::process::{Command, Stdio};
use std::time::Duration;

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
/// adb found them by itself. This is a USB tool, and taking one over would pull
/// the tablet away from the machine it is plugged into.
fn over_network(serial: &str) -> bool {
    serial.contains(':') || serial.contains("._adb")
}

/// adb serials of devices attached by USB and ready.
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
                (state == "device" && !over_network(serial)).then(|| serial.to_string())
            })
            .filter(|s| cfg.serial.is_empty() || *s == cfg.serial)
            .collect(),
    )
}

fn connect_tablet(cfg: &Config, serial: &str) -> Result<bool, String> {
    let has_app = adb(cfg, serial, &["shell", "pm", "path", APP_PACKAGE]).unwrap_or_default();
    if !has_app.contains("package:") {
        return Ok(false); // some other phone or radio — leave it alone
    }
    let port = format!("tcp:{}", cfg.port);
    adb(cfg, serial, &["reverse", &port, &port])?;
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
    done.then_some(()).ok_or("no tablet with the app on USB".into())
}

/// Runs forever. Each USB device is checked once when it appears; unplugging
/// and plugging back in starts it again.
pub fn watch(cfg: Config) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut warned = false;
    loop {
        match usb_devices(&cfg) {
            Some(now) => {
                warned = false;
                seen.retain(|s| now.contains(s));
                for serial in now {
                    if seen.contains(&serial) {
                        continue;
                    }
                    match connect_tablet(&cfg, &serial) {
                        Ok(true) => {
                            log(&format!("tablet {serial} plugged in: tunnel up, app started"));
                            seen.insert(serial);
                        }
                        Ok(false) => {
                            seen.insert(serial); // not a tablet with our app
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
}
