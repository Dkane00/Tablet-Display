//! Monitor layout from `xrandr`, and pointing the touch device at one monitor.

use crate::split;
use std::process::Command;

/// Runs an X tool with a time limit, so a stuck X server can never hang us.
pub fn x_tool(prog: &str) -> Command {
    let mut c = Command::new("timeout");
    c.args(["-k", "1", "6", prog]);
    c
}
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

/// Uses `xrandr --current` (see `xrandr()` below for why).
/// Parses lines like `HDMI-1 connected primary 1920x1080+0+0 (normal ...) 480mm x 270mm`.
pub fn monitors() -> Result<Vec<Monitor>, String> {
    let out = x_tool("xrandr")
        .arg("--current")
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
        // "480mm x 270mm" (the line also says "x axis", so look for the mm).
        if let Some(s) = words.windows(3).find(|s| s[1] == "x" && s[0].ends_with("mm")) {
            mm_w = mm(s[0]);
            mm_h = mm(s[2]);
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
    if wanted == split::MONITOR {
        // Half of an output: only we know about it.
        return split::region(&monitors()?).ok_or("the screen split is gone".into());
    }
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

/// The monitor after (or before) `current`, going left to right and wrapping
/// around. None if there is no other monitor to go to.
pub fn neighbour<'a>(list: &'a [Monitor], current: &str, next: bool) -> Option<&'a Monitor> {
    let mut order: Vec<&Monitor> = list.iter().collect();
    order.sort_by_key(|m| (m.x, m.y));
    let at = order.iter().position(|m| m.name == current)?;
    let step = if next { 1 } else { order.len() - 1 };
    let found = order[(at + step) % order.len()];
    // Monitors showing the same area (cloned) look identical: nothing to switch.
    (found.name != current).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(name: &str, x: i32) -> Monitor {
        Monitor { name: name.into(), primary: false, w: 1920, h: 1080, x, y: 0, mm_w: 0, mm_h: 0 }
    }

    #[test]
    fn neighbour_goes_left_to_right_and_wraps() {
        let list = [mon("C", 3840), mon("A", 0), mon("B", 1920)];
        let name = |cur, next| neighbour(&list, cur, next).map(|m| m.name.as_str());
        assert_eq!(name("A", true), Some("B"));
        assert_eq!(name("C", true), Some("A"));
        assert_eq!(name("A", false), Some("C"));
        assert_eq!(name("B", false), Some("A"));
        assert_eq!(name("gone", true), None);
    }

    #[test]
    fn neighbour_with_one_monitor_is_none() {
        assert!(neighbour(&[mon("A", 0)], "A", true).is_none());
    }
}

/// Width and height of the whole X screen, all monitors together.
pub fn screen_size() -> Option<(u32, u32)> {
    let text = xrandr(&[]).ok()?;
    let rest = text.lines().next()?.split("current ").nth(1)?;
    let (w, rest) = rest.split_once(" x ")?;
    Some((w.parse().ok()?, rest.split(',').next()?.parse().ok()?))
}

/// The "Coordinate Transformation Matrix" that squeezes a device's whole
/// surface into one rectangle of the X screen.
fn matrix(m: &Monitor, (sw, sh): (u32, u32)) -> [String; 9] {
    let (sw, sh) = (sw as f64, sh as f64);
    [m.w as f64 / sw, 0.0, m.x as f64 / sw, 0.0, m.h as f64 / sh, m.y as f64 / sh, 0.0, 0.0, 1.0]
        .map(|v| format!("{v:.6}"))
}

/// Tells X to send the touch device's whole surface to one monitor.
/// The device takes a moment to show up in X after it is created, so retry.
pub fn map_touch_to_output(device_name: &str, output: &str) -> Result<(), String> {
    let start = Instant::now();
    loop {
        // xinput only knows real outputs, so half of one needs the matrix.
        let r = if output == split::MONITOR {
            let m = find_monitor(output)?;
            let size = screen_size().ok_or("could not read the screen size")?;
            x_tool("xinput")
                .args(["set-prop", device_name, "Coordinate Transformation Matrix"])
                .args(matrix(&m, size))
                .output()
        } else {
            x_tool("xinput").args(["map-to-output", device_name, output]).output()
        };
        match r {
            Ok(o) if o.status.success() => return Ok(()),
            Ok(o) if start.elapsed() > Duration::from_secs(5) => {
                return Err(format!("xinput could not aim the touch device: {}", String::from_utf8_lossy(&o.stderr).trim()))
            }
            Err(e) => return Err(format!("could not run xinput: {e}")),
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

// ------------------------------------------------------------ extend mode

/// Always with --current: a plain xrandr call makes X re-read every
/// monitor's EDID over its cable (~0.2 s per call, X frozen meanwhile).
/// --current uses what X already knows; X notices plug/unplug by itself.
pub fn xrandr(args: &[&str]) -> Result<String, String> {
    let out = x_tool("xrandr").arg("--current").args(args).output().map_err(|e| format!("could not run xrandr: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(format!("xrandr {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Names of outputs X says have a monitor plugged in (on or off).
pub fn connected_outputs() -> Vec<String> {
    let text = xrandr(&[]).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            (w.len() >= 2 && w[1] == "connected").then(|| w[0].to_string())
        })
        .collect()
}

/// evdi shows up in X as a second "provider" that can only show pictures the
/// main graphics chip draws. Link any such provider to the main one.
pub fn link_providers() -> Result<(), String> {
    let text = xrandr(&["--listproviders"])?;
    let mut source: Option<String> = None;
    let mut sinks: Vec<String> = Vec::new();
    for line in text.lines() {
        let Some(id) = line.split("id: ").nth(1).and_then(|r| r.split_whitespace().next()) else { continue };
        if source.is_none() && line.contains("Source Output") {
            source = Some(id.to_string());
        } else if line.contains("Sink Output") && line.contains("associated providers: 0") {
            sinks.push(id.to_string());
        }
    }
    let Some(src) = source else { return Ok(()) };
    for s in sinks {
        if s != src {
            xrandr(&["--setprovideroutputsource", &s, &src])?;
        }
    }
    Ok(())
}

/// Turns the new monitor on and puts it beside another one, putting every
/// other monitor back where it was in `before` (the desktop may have moved
/// them to make room). One xrandr command, so it happens in one step.
/// `side` is right, left, above or below; `beside` is an output name or "auto"
/// (auto = the monitor furthest in that direction).
pub fn place_output(name: &str, w: u32, h: u32, side: &str, beside: &str, before: &[Monitor]) -> Result<(), String> {
    let others: Vec<&Monitor> = before.iter().filter(|m| m.name != name).collect();
    let target = if beside == "auto" {
        match side {
            "left" => others.iter().min_by_key(|m| m.x),
            "above" => others.iter().min_by_key(|m| m.y),
            "below" => others.iter().max_by_key(|m| m.y + m.h as i32),
            _ => others.iter().max_by_key(|m| m.x + m.w as i32),
        }
    } else {
        others.iter().find(|m| m.name == beside)
    };
    let (w, h) = (w as i32, h as i32);
    let (mut x, mut y) = match target {
        Some(t) => match side {
            "left" => (t.x - w, t.y),
            "above" => (t.x, t.y - h),
            "below" => (t.x, t.y + t.h as i32),
            _ => (t.x + t.w as i32, t.y),
        },
        None => (0, 0),
    };
    // X positions can't be negative: if the new monitor goes left/above,
    // shift everything over.
    let (dx, dy) = ((-x).max(0), (-y).max(0));
    x += dx;
    y += dy;
    let mut args: Vec<String> = Vec::new();
    for m in &others {
        args.extend(["--output".into(), m.name.clone(), "--pos".into(), format!("{}x{}", m.x + dx, m.y + dy)]);
    }
    args.extend(["--output".into(), name.into(), "--mode".into(), format!("{w}x{h}"), "--pos".into(), format!("{x}x{y}")]);
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    xrandr(&refs).map(|_| ())
}

pub fn turn_off(name: &str) {
    let _ = xrandr(&["--output", name, "--off"]);
}

/// True if X answers a simple question within 3 seconds.
/// (Reading one root-window property: no xrandr here — with evdi plugged in,
/// even `xrandr --current --listproviders` makes X re-read every monitor.)
pub fn x_alive() -> bool {
    Command::new("timeout")
        .args(["-k", "1", "3", "xprop", "-root", "_NET_SUPPORTING_WM_CHECK"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}
