//! Settings: built-in defaults, then ~/.config/tablet-display/config, then command-line flags.
//!
//! The config file is plain `key = value` lines; `#` starts a comment.

use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    /// "mirror" (Phase 1). "extend" comes in Phase 2.
    pub mode: String,
    /// Monitor to mirror: an xrandr name like HDMI-1, or "primary".
    pub output: String,
    pub fps: u32,
    pub bitrate_kbps: u32,
    /// TCP port used on both ends of the `adb reverse` tunnel.
    pub port: u16,
    /// "vaapi" (gstreamer-vaapi) or "va" (newer GStreamer VA plugin) or "x264" (software).
    pub encoder: String,
    pub adb: String,
    /// Only use this adb serial (empty = any USB device that has the app installed).
    pub serial: String,
    pub show_pointer: bool,
    /// "mouse" (default): tap = click, drag = drag, hold = right click,
    /// two fingers = scroll; works in every program.
    /// "touch": a real multi-touch screen, for touch-aware apps.
    pub touch_input: String,
}

pub const APP_PACKAGE: &str = "io.github.dkane00.tabletdisplay";
pub const APP_ACTIVITY: &str = "io.github.dkane00.tabletdisplay/.MainActivity";
pub const TOUCH_DEVICE_NAME: &str = "Tablet Display Touch";
pub const MOUSE_DEVICE_NAME: &str = "Tablet Display Pointer";

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: "mirror".into(),
            output: "primary".into(),
            fps: 30,
            bitrate_kbps: 8000,
            port: 27270,
            encoder: "vaapi".into(),
            adb: "adb".into(),
            serial: String::new(),
            show_pointer: true,
            touch_input: "mouse".into(),
        }
    }
}

pub fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    base.join("tablet-display").join("config")
}

impl Config {
    pub fn load() -> Result<Config, String> {
        let mut c = Config::default();
        if let Ok(text) = std::fs::read_to_string(config_path()) {
            for (n, line) in text.lines().enumerate() {
                let line = line.split('#').next().unwrap_or("").trim();
                if line.is_empty() {
                    continue;
                }
                let Some((k, v)) = line.split_once('=') else {
                    return Err(format!("config line {}: expected key = value", n + 1));
                };
                c.set(k.trim(), v.trim()).map_err(|e| format!("config line {}: {}", n + 1, e))?;
            }
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if a == "-h" || a == "--help" {
                print_help();
                std::process::exit(0);
            }
            let Some(key) = a.strip_prefix("--") else {
                return Err(format!("unexpected argument {a}"));
            };
            let (k, v) = match key.split_once('=') {
                Some((k, v)) => (k.to_string(), v.to_string()),
                None => {
                    i += 1;
                    let v = args.get(i).ok_or(format!("--{key} needs a value"))?;
                    (key.to_string(), v.clone())
                }
            };
            c.set(&k.replace('-', "_"), &v)?;
            i += 1;
        }
        Ok(c)
    }

    fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        let num = |v: &str| v.parse::<u32>().map_err(|_| format!("{k}: not a number: {v}"));
        match k {
            "mode" => {
                if v != "mirror" {
                    return Err("mode: only \"mirror\" is available so far".into());
                }
                self.mode = v.into()
            }
            "output" => self.output = v.into(),
            "fps" => self.fps = num(v)?.clamp(5, 60),
            "bitrate_kbps" | "bitrate" => self.bitrate_kbps = num(v)?.clamp(500, 50000),
            "port" => self.port = num(v)? as u16,
            "encoder" => {
                if !["vaapi", "va", "x264"].contains(&v) {
                    return Err(format!("encoder: use vaapi, va or x264 (got {v})"));
                }
                self.encoder = v.into()
            }
            "adb" => self.adb = v.into(),
            "serial" => self.serial = v.into(),
            "show_pointer" => self.show_pointer = matches!(v, "true" | "yes" | "1" | "on"),
            "touch_input" => {
                if !["mouse", "touch"].contains(&v) {
                    return Err(format!("touch_input: use mouse or touch (got {v})"));
                }
                self.touch_input = v.into()
            }
            _ => return Err(format!("unknown setting {k}")),
        }
        Ok(())
    }
}

fn print_help() {
    println!(
        "tablet-display — use an Android tablet on USB as a touch screen\n\n\
         Settings come from {} (key = value) and can be overridden here:\n  \
         --output NAME      monitor to mirror (xrandr name, or primary)\n  \
         --fps N            frames per second (5-60, default 30)\n  \
         --bitrate-kbps N   video bitrate (default 8000)\n  \
         --encoder E        vaapi (default), va or x264\n  \
         --serial S         only use this adb device\n  \
         --port N           tunnel port (default 27270)\n  \
         --show-pointer B   draw the mouse pointer (default true)\n  \
         --touch-input T    mouse (default: tap/drag/hold/two-finger scroll)\n                     \
         or touch (a real multi-touch screen)",
        config_path().display()
    );
}
