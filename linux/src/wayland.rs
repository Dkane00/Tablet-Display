//! Wayland desktops. UNTESTED: written without a Wayland system to try it on.
//!
//! What differs from X11:
//! - The picture comes from the desktop's screen-sharing portal through
//!   PipeWire (wayland_portal.py, run with python3). The desktop asks which
//!   screen to share; `output` in the config is not used.
//! - Extend mode uses the portal's virtual screen, where the desktop has one.
//! - Touches go through the same virtual devices, but the program has to aim
//!   them itself (no xinput): mouse style only.
//! - The tablet's keyboard opens by hand only (three fingers swiped up).

use crate::config::Config;
use crate::touch::{Finger, AXIS_MAX};
use crate::{log, video};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

const PORTAL: &str = include_str!("wayland_portal.py");
/// Portal source types.
const MONITOR: u32 = 1;
const VIRTUAL: u32 = 4;

/// True when the desktop session is Wayland.
pub fn active() -> bool {
    match std::env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("wayland") => true,
        Ok("x11") => false,
        _ => std::env::var_os("WAYLAND_DISPLAY").is_some(),
    }
}

/// Where the captured screen lies in the whole desktop (logical pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    layout_w: i32,
    layout_h: i32,
}

impl Geometry {
    fn parse(line: &str) -> Option<Geometry> {
        let n: Vec<i32> = line.strip_prefix("geometry ")?.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        let &[x, y, w, h, layout_w, layout_h] = n.as_slice() else { return None };
        (w > 0 && h > 0 && layout_w > 0 && layout_h > 0).then_some(Geometry { x, y, w, h, layout_w, layout_h })
    }

    /// Fingers are measured across the captured screen; the pointer device
    /// covers the whole desktop.
    pub fn aim(&self, fingers: &mut [Finger]) {
        let scale = |v: u16, start: i32, size: i32, whole: i32| {
            let at = start as f64 + v as f64 / AXIS_MAX as f64 * size as f64;
            (at / whole as f64 * AXIS_MAX as f64).round().clamp(0.0, AXIS_MAX as f64) as u16
        };
        for f in fingers {
            f.x = scale(f.x, self.x, self.w, self.layout_w);
            f.y = scale(f.y, self.y, self.h, self.layout_h);
        }
    }
}

/// What to capture.
#[derive(Clone)]
pub struct Capture {
    /// Some(size) = a new virtual screen of this size (extend mode).
    pub virtual_size: Option<(u32, u32)>,
    /// Filled in once the helper knows where the screen is.
    pub geometry: Arc<Mutex<Option<Geometry>>>,
}

fn portal() -> Command {
    let mut c = Command::new("python3");
    c.args(["-c", PORTAL]);
    c
}

/// Whether this desktop can make a virtual screen (extend mode).
pub fn can_extend() -> bool {
    let out = portal().arg("query").stderr(Stdio::inherit()).output();
    out.ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u32>().ok())
        .is_some_and(|types| types & VIRTUAL != 0)
}

fn token_file(port: u16, types: u32) -> PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join(".local/state").join(format!("tablet-display-{port}.portal-token-{types}"))
}

/// The GStreamer source for a portal stream; the helper fills in @FD@ and @NODE@.
fn source(cfg: &Config, virtual_size: Option<(u32, u32)>) -> String {
    // A virtual screen takes its size from what we ask PipeWire for.
    let size = virtual_size.map(|(w, h)| format!("! video/x-raw,width={w},height={h} ")).unwrap_or_default();
    format!(
        "pipewiresrc fd=@FD@ path=@NODE@ do-timestamp=true keepalive-time=1000 {size}\
         ! videorate drop-only=true max-rate={} ! videoconvert ! queue max-size-buffers=1 leaky=downstream",
        cfg.fps
    )
}

/// Asks for the screen and starts the encoder on it.
pub fn start(cfg: &Config, capture: &Capture) -> Result<(Child, ChildStdout, (u32, u32)), String> {
    let types = if capture.virtual_size.is_some() { VIRTUAL } else { MONITOR };
    let cursor = if cfg.show_pointer { "2" } else { "1" };
    let mut child = portal()
        .args(["stream", &types.to_string(), cursor])
        .arg(token_file(cfg.port, types))
        .args(video::pipeline_to_stdout(cfg, source(cfg, capture.virtual_size)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start python3: {e}"))?;
    let errors = BufReader::new(child.stderr.take().ok_or("no error output from the helper")?);
    let geometry = capture.geometry.clone();
    std::thread::spawn(move || {
        for line in errors.lines().map_while(Result::ok) {
            match Geometry::parse(&line) {
                Some(g) => {
                    if let Ok(mut now) = geometry.lock() {
                        *now = Some(g);
                    }
                }
                None => log(&line),
            }
        }
    });
    let mut out = child.stdout.take().ok_or("no output from the helper")?;
    match video::read_size(&mut out) {
        Ok(size) => {
            video::track(&child);
            Ok((child, out, size))
        }
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(format!("Wayland screen capture did not start ({e}); see the log"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aims_at_the_second_of_two_screens() {
        let g = Geometry::parse("geometry 1920 0 1920 1080 3840 1080").unwrap();
        let mut f = [Finger { id: 0, x: 0, y: 0 }, Finger { id: 1, x: 65535, y: 65535 }];
        g.aim(&mut f);
        assert_eq!((f[0].x, f[0].y), (32768, 0));
        assert_eq!((f[1].x, f[1].y), (65535, 65535));
        assert_eq!(Geometry::parse("geometry 0 0 0 0 0 0"), None);
        assert_eq!(Geometry::parse("something else"), None);
    }

    #[test]
    fn source_names_the_stream() {
        let s = source(&Config::default(), Some((1600, 960)));
        assert!(s.contains("fd=@FD@ path=@NODE@") && s.contains("width=1600,height=960"));
    }
}
