//! tablet-display: use an Android tablet, plugged in by USB, as a touch
//! screen for this Linux desktop (X11; Wayland is written but untested).
//!
//! Mirror mode copies one monitor to the tablet; extend mode adds the tablet
//! as an extra monitor (via evdi). Touches act on the monitor shown.
//! Web mode shows a web page instead, for machines with no desktop.

mod adb;
mod config;
mod display;
mod evdi;
mod key;
mod session;
mod pointer;
mod split;
mod touch;
mod video;
mod wayland;
mod web;

use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn log(msg: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    // Local time via libc, so the log matches the clock on the wall.
    let t = now as libc::time_t;
    // SAFETY: localtime_r writes into the tm we own.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    eprintln!("{:02}:{:02}:{:02} {msg}", tm.tm_hour, tm.tm_min, tm.tm_sec);
}

fn main() {
    let cfg = match config::Config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("tablet-display: {e}");
            std::process::exit(2);
        }
    };
    if cfg.mode != "web" && std::env::var_os("DISPLAY").is_none() && !wayland::active() {
        eprintln!("tablet-display: DISPLAY is not set — start it from inside your desktop session");
        std::process::exit(2);
    }
    let listener = match TcpListener::bind(("127.0.0.1", cfg.port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("tablet-display: port {} is busy ({e}) — is it already running?", cfg.port);
            std::process::exit(1);
        }
    };
    if cfg.mode == "web" {
        log(&format!("started: web page {}, port {}", cfg.web_url, cfg.port));
    } else {
        log(&format!(
            "started: mode {}, output {}, {} fps, {} kbps, encoder {}, port {}",
            cfg.mode, cfg.output, cfg.fps, cfg.bitrate_kbps, cfg.encoder, cfg.port
        ));
    }

    // Only after the port is ours, so a second copy cannot undo a running split.
    split::recover(cfg.port);

    let keys = Arc::new(key::Keys::default());
    let (watch_cfg, watch_keys) = (cfg.clone(), keys.clone());
    std::thread::spawn(move || adb::watch(watch_cfg, watch_keys));

    // Only one tablet session at a time: a new connection replaces the old one.
    let current: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
    // A new connection waits for the old one to clean up, so two never change
    // the screens at once.
    let turn: Arc<Mutex<()>> = Arc::new(Mutex::new(()));
    // Turned away connections are logged now and then, not every time.
    let complained: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    for conn in listener.incoming() {
        let Ok(mut stream) = conn else { continue };
        let (cfg, turn, current) = (cfg.clone(), turn.clone(), current.clone());
        let (keys, complained) = (keys.clone(), complained.clone());
        std::thread::spawn(move || {
            // Only a connection with the key may replace the one in use.
            let hello = match session::greet(&mut stream, &keys) {
                Ok(h) => h,
                Err(e) => {
                    let mut last = complained.lock().unwrap_or_else(|e| e.into_inner());
                    if last.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
                        *last = Some(Instant::now());
                        log(&format!("connection turned away: {e}"));
                    }
                    return;
                }
            };
            if let Ok(mut cur) = current.lock() {
                if let Some(old) = cur.take() {
                    let _ = old.shutdown(Shutdown::Both);
                }
                *cur = stream.try_clone().ok();
            }
            let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = session::run(&cfg, stream, hello) {
                log(&format!("session ended: {e}"));
            }
        });
    }
}
