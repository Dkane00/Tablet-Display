//! Extend mode without a virtual monitor: make one real output twice as big and
//! let the tablet mirror the new half, so the graphics chip draws it like any
//! other screen (evdi made the whole PC lag).
//!
//! This needs an output that accepts the bigger picture — an HDMI dummy plug on
//! a headless PC. The desktop sees one wide monitor: maximize covers both
//! halves, tiling fills one.
//!
//! X is NOT told the halves are two monitors (`xrandr --setmonitor`). That makes
//! the monitor list X reports differ from Cinnamon's own, and Cinnamon 6.4
//! crashed on it (2026-12-14). Do not add it back.
//!
//! The commands that undo the split are saved to a file before anything is
//! changed, so a program that was killed cleans up on its next start.

use crate::config::Config;
use crate::display::{self, Monitor};
use crate::log;
use std::path::PathBuf;
use std::sync::Mutex;

/// What we call the tablet's half. X does not know this name.
pub const MONITOR: &str = "TabletDisplay";

/// The tablet's half while a split is on: the output it is part of, that
/// output's full size, and the half itself.
static CURRENT: Mutex<Option<(String, (u32, u32), Monitor)>> = Mutex::new(None);

fn state_file(port: u16) -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    home.join(".local/state").join(format!("tablet-display-{port}.split-undo"))
}

/// The split screen. Dropping it puts the output back.
pub struct Split {
    state: PathBuf,
}

impl Drop for Split {
    fn drop(&mut self) {
        if let Ok(mut current) = CURRENT.lock() {
            *current = None;
        }
        undo(&self.state);
    }
}

/// Undoes a split left behind by a program that did not exit cleanly.
pub fn recover(port: u16) {
    let state = state_file(port);
    if state.exists() {
        log("undoing a screen split left over from last time");
        undo(&state);
    }
}

/// Runs the saved xrandr commands (one per line, arguments split by tabs).
fn undo(state: &PathBuf) {
    let Ok(text) = std::fs::read_to_string(state) else { return };
    for line in text.lines() {
        let args: Vec<&str> = line.split('\t').collect();
        if let Err(e) = display::xrandr(&args) {
            // Removing a mode that was never made is fine; a screen that
            // stays wide is not, so fall back to its preferred size.
            if args[0] == "--output" {
                log(&format!("split: {e}; using the output's preferred size"));
                let _ = display::xrandr(&["--output", args[1], "--preferred"]);
            }
        }
    }
    let _ = std::fs::remove_file(state);
}

#[derive(Debug, PartialEq)]
struct Plan {
    /// Size of the whole output once split.
    canvas: (u32, u32),
    /// Top left corner of the tablet's half.
    tablet: (i32, i32),
    /// Other monitors that have to move to make room: name, x, y.
    moved: Vec<(String, i32, i32)>,
}

fn plan(host: &Monitor, others: &[Monitor], side: &str) -> Plan {
    let (w, h) = (host.w as i32, host.h as i32);
    let across = side == "left" || side == "right";
    let (dx, dy) = if across { (w, 0) } else { (0, h) };
    let first = (host.x, host.y);
    let second = (host.x + dx, host.y + dy);
    // "right"/"below": the tablet gets the new half; "left"/"above": the first.
    let tablet = if side == "left" || side == "above" { first } else { second };
    let moved = others
        .iter()
        .filter(|m| m.name != host.name)
        .filter(|m| if across { m.x >= host.x + w } else { m.y >= host.y + h })
        .map(|m| (m.name.clone(), m.x + dx, m.y + dy))
        .collect();
    Plan { canvas: (host.w + dx as u32, host.h + dy as u32), tablet, moved }
}

/// The output to split: `extend_beside`, or the one furthest towards `extend_side`.
fn pick<'a>(monitors: &'a [Monitor], cfg: &Config) -> Option<&'a Monitor> {
    if cfg.extend_beside != "auto" {
        return monitors.iter().find(|m| m.name == cfg.extend_beside);
    }
    match cfg.extend_side.as_str() {
        "left" => monitors.iter().min_by_key(|m| m.x),
        "above" => monitors.iter().min_by_key(|m| m.y),
        "below" => monitors.iter().max_by_key(|m| m.y + m.h as i32),
        _ => monitors.iter().max_by_key(|m| m.x + m.w as i32),
    }
}

/// xrandr modeline numbers for `w`x`h` at 60 Hz, CVT reduced blanking.
fn modeline(w: u32, h: u32) -> Vec<String> {
    // vsync width tells the picture shape in CVT; 10 = "none of the usual ones".
    let vsync = match (w * 9 == h * 16, w * 10 == h * 16, w * 3 == h * 4) {
        (true, _, _) => 5,
        (_, true, _) => 6,
        (_, _, true) => 4,
        _ => 10,
    };
    let line_us = (1_000_000.0 / 60.0 - 460.0) / h as f64;
    let vblank = ((460.0 / line_us) as u32 + 1).max(3 + vsync + 6);
    let (htotal, vtotal) = (w + 160, h + vblank);
    let mhz = ((htotal as f64 * vtotal as f64 * 60.0 / 1e6) * 4.0).floor() / 4.0;
    let mut v = vec![format!("{mhz:.2}")];
    v.extend([w, w + 48, w + 80, htotal, h, h + 3, h + 3 + vsync, vtotal].map(|n| n.to_string()));
    v.extend(["+hsync".to_string(), "-vsync".to_string()]);
    v
}

/// The mode and refresh rate `output` is using, from `xrandr` text.
fn current_mode(text: &str, output: &str) -> Option<(String, String)> {
    text.lines()
        .skip_while(|l| l.split_whitespace().next() != Some(output))
        .skip(1)
        .take_while(|l| l.starts_with(char::is_whitespace))
        .find_map(|l| {
            let mut words = l.split_whitespace();
            let mode = words.next()?;
            let rate = words.find(|w| w.contains('*'))?;
            Some((mode.to_string(), rate.trim_end_matches(['*', '+']).to_string()))
        })
}

fn run(args: &[String]) -> Result<(), String> {
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    display::xrandr(&refs).map(|_| ())
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// Splits an output and returns the monitor the tablet should show.
pub fn start(cfg: &Config) -> Result<(Split, Monitor), String> {
    recover(cfg.port);
    let monitors = display::monitors()?;
    let host = pick(&monitors, cfg).ok_or("no monitor to split")?.clone();
    let p = plan(&host, &monitors, &cfg.extend_side);
    let (cw, ch) = p.canvas;
    let (mode, rate) = current_mode(&display::xrandr(&[])?, &host.name)
        .ok_or_else(|| format!("could not read the mode of {}", host.name))?;
    let wide = format!("tabletdisplay-{cw}x{ch}");

    // Save the way back first.
    let mut restore = words(&["--output", &host.name, "--mode", &mode, "--rate", &rate]);
    restore.extend(words(&["--pos", &format!("{}x{}", host.x, host.y)]));
    for (name, _, _) in &p.moved {
        if let Some(m) = monitors.iter().find(|m| &m.name == name) {
            restore.extend(words(&["--output", name, "--pos", &format!("{}x{}", m.x, m.y)]));
        }
    }
    let undo_lines = [
        restore,
        words(&["--delmode", &host.name, &wide]),
        words(&["--rmmode", &wide]),
    ];
    let state = state_file(cfg.port);
    if let Some(dir) = state.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text: String = undo_lines.iter().map(|l| l.join("\t") + "\n").collect();
    std::fs::write(&state, text).map_err(|e| format!("could not write {}: {e}", state.display()))?;
    let split = Split { state }; // from here on, any error puts things back

    let mut newmode = words(&["--newmode", &wide]);
    newmode.extend(modeline(cw, ch));
    run(&newmode)?;
    run(&words(&["--addmode", &host.name, &wide]))?;
    let mut apply = words(&["--output", &host.name, "--mode", &wide]);
    apply.extend(words(&["--pos", &format!("{}x{}", host.x, host.y)]));
    for (name, x, y) in &p.moved {
        apply.extend(words(&["--output", name, "--pos", &format!("{x}x{y}")]));
    }
    run(&apply)?;
    let now = display::find_monitor(&host.name)?;
    if (now.w, now.h) != (cw, ch) {
        return Err(format!("{} did not take a {cw}x{ch} picture", host.name));
    }

    log(&format!("{} split: {cw}x{ch}, the tablet's half is at +{}+{}", host.name, p.tablet.0, p.tablet.1));
    let tablet = Monitor { name: MONITOR.into(), primary: false, x: p.tablet.0, y: p.tablet.1, ..host.clone() };
    if let Ok(mut current) = CURRENT.lock() {
        *current = Some((host.name, p.canvas, tablet.clone()));
    }
    Ok((split, tablet))
}

/// The tablet's half, as long as the output it belongs to is still split
/// (someone may have changed the display settings meanwhile).
pub fn region(monitors: &[Monitor]) -> Option<Monitor> {
    let current = CURRENT.lock().ok()?;
    let (output, size, half) = current.as_ref()?;
    monitors.iter().any(|m| &m.name == output && (m.w, m.h) == *size).then(|| half.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(name: &str, x: i32) -> Monitor {
        Monitor { name: name.into(), primary: false, w: 1920, h: 1080, x, y: 0, mm_w: 480, mm_h: 270 }
    }

    #[test]
    fn modeline_matches_cvt() {
        // cvt -r 3840 1080 60
        let want = "266.50 3840 3888 3920 4000 1080 1083 1093 1111 +hsync -vsync";
        assert_eq!(modeline(3840, 1080).join(" "), want);
    }

    #[test]
    fn plan_right_and_left() {
        let all = [mon("A", 0), mon("B", 1920)];
        let p = plan(&all[1], &all, "right");
        assert_eq!((p.canvas, p.tablet), ((3840, 1080), (3840, 0)));
        assert!(p.moved.is_empty());
        let p = plan(&all[0], &all, "left");
        assert_eq!(p.tablet, (0, 0));
        assert_eq!(p.moved, vec![("B".to_string(), 3840, 0)]);
    }

    #[test]
    fn reads_current_mode() {
        let text = "HDMI-2 connected 1920x1080+1920+0\n   4096x2160     60.00\n   1920x1080     60.00*+ 120.00\nDVI-I-1-1 disconnected\n";
        assert_eq!(current_mode(text, "HDMI-2"), Some(("1920x1080".into(), "60.00".into())));
        assert_eq!(current_mode(text, "DVI-I-1-1"), None);
    }
}
