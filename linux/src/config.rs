//! Settings: built-in defaults, then ~/.config/tablet-display/config, then command-line flags.
//!
//! The config file is plain `key = value` lines; `#` starts a comment.

use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    /// "mirror" (copy a monitor), "extend" (the tablet is an extra monitor) or
    /// "web" (show a web page; no desktop needed).
    pub mode: String,
    /// Web mode: the page to show. localhost and this machine's name go over USB.
    pub web_url: String,
    /// Web mode: more ports of this machine that the page links to.
    pub web_ports: Vec<u16>,
    /// Also use a tablet paired over wireless debugging.
    pub wifi: bool,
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
    /// Tablet keyboard: "auto" (opens when a text field is tapped) or "manual".
    pub keyboard: String,
    /// Extend mode: "split" (give the tablet half of a doubled-up output; needs
    /// an HDMI dummy plug or similar) or "evdi" (a virtual monitor).
    pub extend_method: String,
    /// Extend mode: monitor size, "auto" (80% of the tablet's pixels, easier
    /// to read) or "native" (every tablet pixel) or WxH like 1600x960.
    pub extend_size: String,
    /// Extend mode: right, left, above or below ...
    pub extend_side: String,
    /// ... of this monitor (xrandr name), or "auto" = the outermost one.
    pub extend_beside: String,
}

pub const APP_PACKAGE: &str = "io.github.dkane00.tabletdisplay";
pub const APP_ACTIVITY: &str = "io.github.dkane00.tabletdisplay/.MainActivity";
pub const APP_KEY_RECEIVER: &str = "io.github.dkane00.tabletdisplay/.KeyReceiver";
pub const TOUCH_DEVICE_NAME: &str = "Tablet Display Touch";
pub const MOUSE_DEVICE_NAME: &str = "Tablet Display Pointer";
pub const KEYBOARD_DEVICE_NAME: &str = "Tablet Display Keyboard";

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: "mirror".into(),
            web_url: "http://localhost/".into(),
            web_ports: Vec::new(),
            wifi: false,
            output: "primary".into(),
            fps: 30,
            bitrate_kbps: 8000,
            port: 27270,
            encoder: "vaapi".into(),
            adb: "adb".into(),
            serial: String::new(),
            show_pointer: true,
            touch_input: "mouse".into(),
            keyboard: "auto".into(),
            extend_method: "split".into(),
            extend_size: "auto".into(),
            extend_side: "right".into(),
            extend_beside: "auto".into(),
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

    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        let num = |v: &str| v.parse::<u32>().map_err(|_| format!("{k}: not a number: {v}"));
        match k {
            "mode" => {
                if v != "mirror" && v != "extend" && v != "web" {
                    return Err(format!("mode: use mirror, extend or web (got {v})"));
                }
                self.mode = v.into()
            }
            "output" => self.output = v.into(),
            "web_url" => {
                if v.is_empty() || v.len() > 2000 || v.contains(char::is_whitespace) {
                    return Err(format!("web_url: not a web address: {v}"));
                }
                self.web_url = v.into()
            }
            "wifi" => self.wifi = matches!(v, "true" | "yes" | "1" | "on"),
            "web_ports" => {
                let ports = v.split(',').map(str::trim).filter(|p| !p.is_empty());
                self.web_ports = ports
                    .map(|p| p.parse::<u16>().map_err(|_| format!("web_ports: not a port: {p}")))
                    .collect::<Result<_, _>>()?
            }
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
            "keyboard" => {
                if !["auto", "manual"].contains(&v) {
                    return Err(format!("keyboard: use auto or manual (got {v})"));
                }
                self.keyboard = v.into()
            }
            "extend_method" => {
                if !["split", "evdi"].contains(&v) {
                    return Err(format!("extend_method: use split or evdi (got {v})"));
                }
                self.extend_method = v.into()
            }
            "extend_size" => {
                if v != "auto" && v != "native" && parse_size(v).is_none() {
                    return Err(format!("extend_size: use auto, native or WxH like 1600x960 (got {v})"));
                }
                self.extend_size = v.into()
            }
            "extend_side" => {
                if !["right", "left", "above", "below"].contains(&v) {
                    return Err(format!("extend_side: use right, left, above or below (got {v})"));
                }
                self.extend_side = v.into()
            }
            "extend_beside" => self.extend_beside = v.into(),
            _ => return Err(format!("unknown setting {k}")),
        }
        Ok(())
    }
}

/// Settings the tablet app may choose for itself (anything else stays the PC's).
pub const TABLET_KEYS: &[&str] = &["mode", "output", "extend_size", "extend_side", "touch_input", "keyboard"];

impl Config {
    /// This config with the tablet's choices on top. Bad values are skipped.
    pub fn with_tablet_prefs(&self, prefs: &str) -> (Config, Vec<String>) {
        let mut c = self.clone();
        let mut problems = Vec::new();
        for line in prefs.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            // A web page host offers only the address. A desktop never takes
            // "web" from the tablet: that is for the PC's own config.
            let allowed = if self.mode == "web" {
                k == "web_url"
            } else {
                TABLET_KEYS.contains(&k) && !(k == "mode" && v == "web")
            };
            if v.is_empty() || !allowed {
                continue; // empty = "use the PC's setting"
            }
            if let Err(e) = c.set(k, v) {
                problems.push(e);
            }
        }
        (c, problems)
    }

    pub fn get(&self, k: &str) -> String {
        match k {
            "mode" => self.mode.clone(),
            "output" => self.output.clone(),
            "extend_size" => self.extend_size.clone(),
            "extend_side" => self.extend_side.clone(),
            "touch_input" => self.touch_input.clone(),
            "keyboard" => self.keyboard.clone(),
            _ => String::new(),
        }
    }
}

pub fn parse_size(v: &str) -> Option<(u32, u32)> {
    let (w, h) = v.split_once('x')?;
    let (w, h) = (w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?);
    (320..=4096).contains(&w).then_some(())?;
    (200..=4096).contains(&h).then_some((w, h))
}

fn print_help() {
    println!(
        "tablet-display — use an Android tablet on USB as a touch screen\n\n\
         Settings come from {} (key = value) and can be overridden here:\n  \
         --mode M           mirror (copy a monitor), extend (an extra monitor)\n                     \
         or web (show a web page, no desktop needed)\n  \
         --web-url A        web mode: the page to show (default http://localhost/)\n  \
         --web-ports P,P    web mode: more ports the page links to\n  \
         --wifi B           also use a tablet paired over wireless debugging\n  \
         --keyboard K       auto (tablet keyboard opens on text fields) or manual\n  \
         --output NAME      monitor to mirror (xrandr name, or primary)\n  \
         --extend-method M  split (half of an output) or evdi (virtual monitor)\n  \
         --extend-size S    auto (80% of tablet), native, or WxH\n  \
         --extend-side S    right, left, above or below ...\n  \
         --extend-beside N  ... this monitor, or auto (the outermost)\n  \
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
