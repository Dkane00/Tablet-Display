//! Monitor layout from `xrandr`, and pointing the touch device at one monitor.

use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Monitor {
    pub name: String,
    pub primary: bool,
    pub w: u32,
    pub h: u32,
    pub x: i32,
    pub y: i32,
    pub mm_w: u32,
    pub mm_h: u32,
}

/// Parses lines like `HDMI-1 connected primary 1920x1080+0+0 (normal ...) 480mm x 270mm`.
pub fn monitors() -> Result<Vec<Monitor>, String> {
    let out = Command::new("xrandr")
        .arg("--query")
        .output()
        .map_err(|e| format!("could not run xrandr: {e}"))?;
    if !out.status.success() {
        return Err(format!("xrandr failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut list = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() < 3 || words[1] != "connected" {
            continue;
        }
        let primary = words[2] == "primary";
        let Some(geom) = words.iter().find(|w| w.contains('x') && w.contains('+')) else {
            continue; // connected but switched off
        };
        let Some((size, pos)) = geom.split_once('+') else { continue };
        let Some((w, h)) = size.split_once('x') else { continue };
        let Some((x, y)) = pos.split_once('+') else { continue };
        let mm = |s: &str| s.trim_end_matches("mm").parse::<u32>().unwrap_or(0);
        let (mut mm_w, mut mm_h) = (0, 0);
        if let Some(i) = words.iter().position(|w| *w == "x") {
            if i > 0 && i + 1 < words.len() && words[i - 1].ends_with("mm") {
                mm_w = mm(words[i - 1]);
                mm_h = mm(words[i + 1]);
            }
        }
        list.push(Monitor {
            name: words[0].to_string(),
            primary,
            w: w.parse().map_err(|_| format!("bad xrandr size in: {line}"))?,
            h: h.parse().map_err(|_| format!("bad xrandr size in: {line}"))?,
            x: x.parse().map_err(|_| format!("bad xrandr position in: {line}"))?,
            y: y.parse().map_err(|_| format!("bad xrandr position in: {line}"))?,
            mm_w,
            mm_h,
        });
    }
    Ok(list)
}

pub fn find_monitor(wanted: &str) -> Result<Monitor, String> {
    let list = monitors()?;
    let found = if wanted == "primary" {
        list.iter().find(|m| m.primary).or(list.first())
    } else {
        list.iter().find(|m| m.name == wanted)
    };
    found.cloned().ok_or_else(|| {
        let names: Vec<_> = list.iter().map(|m| m.name.as_str()).collect();
        format!("monitor {wanted} not found (have: {})", names.join(", "))
    })
}

/// Tells X to send the touch device's whole surface to one monitor.
/// The device takes a moment to show up in X after it is created, so retry.
pub fn map_touch_to_output(device_name: &str, output: &str) -> Result<(), String> {
    let start = Instant::now();
    loop {
        let r = Command::new("xinput").args(["map-to-output", device_name, output]).output();
        match r {
            Ok(o) if o.status.success() => return Ok(()),
            Ok(o) if start.elapsed() > Duration::from_secs(5) => {
                return Err(format!("xinput map-to-output failed: {}", String::from_utf8_lossy(&o.stderr).trim()))
            }
            Err(e) => return Err(format!("could not run xinput: {e}")),
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}
