//! One connection from the tablet app: send it video, take touches back.
//!
//! Wire format (all numbers big-endian):
//!   tablet → PC, once:  "TDSP" , version u8 (1 or 2), screen width u16, height u16, dpi u16
//!                       version 2 adds: length u16, then the tablet's settings as
//!                       UTF-8 "key=value" lines (empty value = use the PC's setting)
//!                       One line is "key=…", the secret the PC gave the app over
//!                       adb (see key.rs); without it the PC hangs up.
//!   tablet → PC, then:  type u8, length u16, payload
//!       type 1 TOUCH: count u8, then count × (pointer id u8, x u16, y u16)
//!                     x/y are 0..65535 across the video picture; the list is
//!                     every finger on the glass right now (empty = all lifted)
//!       type 2 SWITCH: u8, mirror mode: show the next monitor to the right (1)
//!                     or to the left (0)
//!       type 3 TEXT:   UTF-8 from the tablet's keyboard. Backspace \b, Enter \n,
//!                     Tab \t, Delete 0x7f, arrows left/right/up/down 0x1c-0x1f
//!   PC → tablet:        type u8, length u32, payload
//!       type 1 CONFIG: video width u16, height u16
//!       type 2 FRAME:  one H.264 access unit, Annex-B byte stream
//!       type 3 INFO:   UTF-8 "key=value" lines: the PC's monitors, the settings
//!                      in use, and the PC's own settings (keys starting "pc.").
//!                      Sent again after a SWITCH, with "switched=<monitor>".
//!                      In web mode it is all the PC sends: mode=web, web_load=
//!                      (the address to open) and web_address= (as typed).
//!       type 4 KEYBOARD: u8, a text field was tapped (1) or something else (0)

use crate::config::{Config, KEYBOARD_DEVICE_NAME, MOUSE_DEVICE_NAME, TOUCH_DEVICE_NAME};
use crate::key::Keys;
use crate::touch::{Finger, InputDevice, Keyboard, Tap, TouchMouse, TouchScreen};
use crate::{display, evdi, log, pointer, split, video, wayland};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAGIC: &[u8; 4] = b"TDSP";
const MAX_VERSION: u8 = 2;
const IN_TOUCH: u8 = 1;
const IN_SWITCH: u8 = 2;
const IN_TEXT: u8 = 3;
const OUT_CONFIG: u8 = 1;
const OUT_FRAME: u8 = 2;
pub const OUT_INFO: u8 = 3;
const OUT_KEYBOARD: u8 = 4;
/// How long after a tap to look at the pointer (and once more, if it is no I-beam).
const LOOK_AFTER: [Duration; 2] = [Duration::from_millis(200), Duration::from_millis(400)];

fn size_msg((w, h): (u32, u32)) -> Vec<u8> {
    let mut v = Vec::with_capacity(4);
    v.extend_from_slice(&(w as u16).to_be_bytes());
    v.extend_from_slice(&(h as u16).to_be_bytes());
    v
}

pub fn send(w: &mut TcpStream, buf: &mut Vec<u8>, kind: u8, payload: &[u8]) -> std::io::Result<()> {
    buf.clear();
    buf.push(kind);
    buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    buf.extend_from_slice(payload);
    w.write_all(buf)
}

/// The INFO message: the PC's monitors, the settings in use for `shown`, and
/// the PC's own settings.
fn info_text(pc_cfg: &Config, cfg: &Config, monitors: &[display::Monitor], shown: &str, note: &str) -> String {
    let mut info = String::new();
    let list: Vec<String> = monitors.iter().map(|m| format!("{} {}x{}", m.name, m.w, m.h)).collect();
    info.push_str(&format!("monitors={}\n", list.join(",")));
    info.push_str(&format!("extend_available={}\n", (cfg.extend_method == "split" || evdi::available()) as u8));
    info.push_str(&format!("note={}\n", note.replace('\n', " ")));
    for k in crate::config::TABLET_KEYS {
        let v = if *k == "output" && cfg.mode == "mirror" { shown.to_string() } else { cfg.get(k) };
        info.push_str(&format!("{k}={v}\npc.{k}={}\n", pc_cfg.get(k)));
    }
    info
}

/// What the tablet says when it connects.
pub struct Hello {
    head: [u8; 11],
    prefs: String,
}

/// Reads the hello and checks the key in it. Nothing else happens for a
/// connection that fails here.
pub fn greet(stream: &mut TcpStream, keys: &Keys) -> Result<Hello, String> {
    let io = |e: std::io::Error| e.to_string();
    stream.set_nodelay(true).map_err(io)?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(io)?;
    let mut hello = [0u8; 11];
    stream.read_exact(&mut hello).map_err(|e| format!("no hello from tablet: {e}"))?;
    if &hello[0..4] != MAGIC || hello[4] == 0 || hello[4] > MAX_VERSION {
        return Err("not the Tablet Display app, or a newer version — update the PC program".into());
    }
    let mut prefs = String::new();
    if hello[4] >= 2 {
        let mut len = [0u8; 2];
        stream.read_exact(&mut len).map_err(|e| format!("no settings from tablet: {e}"))?;
        let mut text = vec![0u8; u16::from_be_bytes(len) as usize];
        stream.read_exact(&mut text).map_err(|e| format!("no settings from tablet: {e}"))?;
        prefs = String::from_utf8_lossy(&text).to_string();
    }
    if !keys.accepts(&prefs) {
        return Err("no key or an old one (another app, or a copy of ours that needs updating)".into());
    }
    Ok(Hello { head: hello, prefs })
}

pub fn run(pc_cfg: &Config, mut stream: TcpStream, hello: Hello) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let Hello { head: hello, prefs } = hello;
    let (mut eff, problems) = pc_cfg.with_tablet_prefs(&prefs);
    for p in problems {
        log(&format!("tablet setting ignored: {p}"));
    }
    // (The key is never logged.)
    let chosen: Vec<String> = prefs
        .lines()
        .filter(|l| l.split_once('=').is_some_and(|(k, v)| k != "key" && !v.trim().is_empty()))
        .map(String::from)
        .collect();
    if !chosen.is_empty() {
        log(&format!("tablet asks for: {}", chosen.join(", ")));
    }
    if eff.mode == "web" {
        stream.set_read_timeout(None).map_err(io)?;
        return crate::web::run(pc_cfg, &eff, stream);
    }
    // Wayland (untested): the desktop chooses and shares the screen; see wayland.rs.
    let on_wayland = wayland::active();
    // The PC's real monitors (before any virtual one), for the tablet's menu.
    let real_monitors = if on_wayland { Vec::new() } else { display::monitors().unwrap_or_default() };
    let tw = u16::from_be_bytes([hello[5], hello[6]]) as u32;
    let th = u16::from_be_bytes([hello[7], hello[8]]) as u32;
    let dpi = (u16::from_be_bytes([hello[9], hello[10]]) as u32).max(80);
    stream.set_read_timeout(None).map_err(io)?;

    // Extend by splitting: dropped last (declared first), which puts the
    // output back however this session ends.
    let mut halved: Option<(split::Split, display::Monitor)> = None;
    // In extend mode this holds the virtual monitor; dropping it unplugs it.
    let mut extra: Option<(evdi::VirtualMonitor, String, Watchdog)> = None;
    let mut pictures: Option<Arc<video::FrameSlot>> = None;
    // Anything that can't be done falls back to mirroring, with a note for the tablet.
    let mut note = String::new();
    let mut started = None;
    let mut capture = None;
    if on_wayland {
        let mut virtual_size = None;
        if eff.mode == "extend" {
            if wayland::can_extend() {
                virtual_size = Some(extend_size(&eff, tw, th));
            } else {
                log("extend mode: this desktop offers no virtual screen; mirroring instead");
                note = "Extend mode is not available on this desktop. Showing a mirror instead.".into();
                eff.mode = "mirror".into();
            }
        }
        if eff.touch_input == "touch" {
            log("touch style: only mouse style works on Wayland");
            eff.touch_input = "mouse".into();
        }
        capture = Some(wayland::Capture { virtual_size, geometry: Arc::new(Mutex::new(None)) });
    } else if eff.mode == "extend" && eff.extend_method == "split" {
        match split::start(&eff) {
            Ok(made) => halved = Some(made),
            Err(e) => {
                log(&format!("extend mode could not start ({e}); mirroring instead"));
                note = format!("Extend mode could not start: {e}. Showing a mirror instead.");
                eff.mode = "mirror".into();
            }
        }
    } else if eff.mode == "extend" {
        let slot = video::FrameSlot::new();
        match extend(&eff, tw, th, dpi, slot.clone()) {
            Ok((vm, name, mon, dog)) => started = Some((vm, name, mon, dog, slot)),
            Err(e) => {
                log(&format!("extend mode could not start ({e}); mirroring instead"));
                note = format!("Extend mode could not start: {e}. Showing a mirror instead.");
                eff.mode = "mirror".into();
            }
        }
    }
    let cfg = &eff;
    let mon = if let Some(c) = &capture {
        let (w, h) = c.virtual_size.unwrap_or((tw, th));
        log(&format!("tablet connected ({tw}x{th}); Wayland screen sharing (untested)"));
        // A stand-in: only its size (for scroll speed) is used on Wayland.
        display::Monitor { name: "wayland".into(), primary: false, w, h, x: 0, y: 0, mm_w: 1, mm_h: 1 }
    } else if let Some((vm, name, mon, dog, slot)) = started {
        extra = Some((vm, name, dog));
        pictures = Some(slot);
        log(&format!(
            "tablet connected ({tw}x{th}); extended desktop: {} {}x{}+{}+{}",
            mon.name, mon.w, mon.h, mon.x, mon.y
        ));
        mon
    } else if let Some((_, mon)) = &halved {
        log(&format!("tablet connected ({tw}x{th}); extended desktop: {}x{}+{}+{}", mon.w, mon.h, mon.x, mon.y));
        mon.clone()
    } else {
        let mon = match display::find_monitor(&cfg.output) {
            Ok(m) => m,
            Err(e) if cfg.output != "primary" => {
                log(&format!("{e}; mirroring the primary monitor instead"));
                note = format!("Monitor {} was not found. Showing the main monitor instead.", cfg.output);
                display::find_monitor("primary")?
            }
            Err(e) => return Err(e),
        };
        log(&format!(
            "tablet connected ({tw}x{th}); mirroring {} {}x{}+{}+{}",
            mon.name, mon.w, mon.h, mon.x, mon.y
        ));
        mon
    };

    let info = info_text(pc_cfg, cfg, &real_monitors, &mon.name, &note);
    // The monitor on the tablet. A SWITCH from the tablet changes it (mirror).
    let shown = Arc::new(Mutex::new(mon.clone()));

    let (made, dev_name) = if cfg.touch_input == "touch" {
        (TouchScreen::create(TOUCH_DEVICE_NAME, mon.mm_w, mon.mm_h).map(InputDevice::Touch), TOUCH_DEVICE_NAME)
    } else {
        (TouchMouse::create(MOUSE_DEVICE_NAME, mon.w, mon.h).map(InputDevice::Mouse), MOUSE_DEVICE_NAME)
    };
    let mut mapped_device: Option<&'static str> = None;
    let mut touch = match made {
        Ok(t) if on_wayland => Some(t), // no xinput: fingers are aimed below
        Ok(t) => {
            mapped_device = Some(dev_name);
            let out = mon.name.clone();
            std::thread::spawn(move || {
                if let Err(e) = display::map_touch_to_output(dev_name, &out) {
                    log(&format!("touch: {e}"));
                }
            });
            log(&format!("touch style: {}", cfg.touch_input));
            Some(t)
        }
        Err(e) => {
            log(&format!(
                "touch is off: cannot create the virtual input device ({e}). \
                 Run setup/install-touch-permission.sh once."
            ));
            None
        }
    };

    let mut keyboard = Keyboard::create(KEYBOARD_DEVICE_NAME)
        .map_err(|e| log(&format!("the tablet's keyboard is off: cannot create the virtual keyboard ({e})")))
        .ok();
    // Opening the tablet's keyboard by itself: watch for the pointer turning into
    // an I-beam after a tap.
    let watch = (!on_wayland && cfg.keyboard == "auto" && keyboard.is_some() && touch.is_some()).then(pointer::Watch::open);
    let mut watch = watch.and_then(|w| w.map_err(|e| log(&format!("keyboard will not open by itself: {e}"))).ok());
    // A show (2) or hide (1) message waiting to go out with the video.
    let ask = Arc::new(AtomicU8::new(0));
    let ask2 = ask.clone();

    // Extend: the tablet's picture is the copy evdi hands us. Mirror: capture
    // that monitor's part of the X screen.
    let aim = capture.as_ref().map(|c| c.geometry.clone());
    let source = match (capture, &pictures) {
        (Some(c), _) => video::Source::Wayland(c),
        (None, Some(slot)) => video::Source::Frames(slot.clone()),
        (None, None) => video::Source::Screen(mon.clone()),
    };
    let (first_child, first_frames, first_size) = video::start(cfg, &source)?;
    let child = Arc::new(Mutex::new(first_child));
    let closing = Arc::new(AtomicBool::new(false));

    let mut buf = Vec::with_capacity(256 * 1024);
    let greeted = stream.try_clone().and_then(|mut writer| {
        send(&mut writer, &mut buf, OUT_INFO, info.as_bytes())?;
        send(&mut writer, &mut buf, OUT_CONFIG, &size_msg(first_size))?;
        Ok(writer)
    });
    let mut writer = match greeted {
        Ok(w) => w,
        Err(e) => {
            // The tablet left already: don't leave the encoder behind.
            if let Ok(mut c) = child.lock() {
                video::stop(&mut c);
            }
            return Err(io(e));
        }
    };

    // Keep touch aimed at the right place if monitors are moved around.
    // (xrandr --current only: cheap, X does not re-read the monitors.)
    if let Some(dev) = mapped_device {
        let (closing3, shown3) = (closing.clone(), shown.clone());
        // Aiming at half an output also depends on the size of the whole screen.
        let whole = |name: &str| (name == split::MONITOR).then(display::screen_size).flatten();
        let mut last = (mon.name.clone(), mon.x, mon.y, mon.w, mon.h, whole(&mon.name));
        std::thread::spawn(move || {
            while !closing3.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(3));
                let Ok(name) = shown3.lock().map(|m| m.name.clone()) else { break };
                if let Ok(m) = display::find_monitor(&name) {
                    let size = whole(&m.name);
                    let now = (m.name, m.x, m.y, m.w, m.h, size);
                    if now != last {
                        // (After a SWITCH the touch is already aimed; this is harmless.)
                        if now.0 == last.0 {
                            log(&format!("{name} moved to {}x{}+{}+{}; re-aiming touch", now.3, now.4, now.1, now.2));
                        }
                        last = now;
                        let _ = display::map_touch_to_output(dev, &name);
                    }
                }
            }
        });
    }

    // Video: GStreamer → tablet, on its own thread. If the encoder stops
    // (mirror: the screen layout changed; extend: the picture size changed),
    // start it again instead of hanging up.
    let (child2, closing2, cfg2) = (child.clone(), closing.clone(), cfg.clone());
    let (shown2, pc_cfg2) = (shown.clone(), pc_cfg.clone());
    let video_thread = std::thread::spawn(move || {
        let mut frames = first_frames;
        let mut size = first_size;
        let mut src = source;
        let mut frame = Vec::with_capacity(256 * 1024);
        let mut count: u64 = 0;
        let mut restarts: Vec<Instant> = Vec::new();
        let why = loop {
            let keys = ask2.swap(0, Ordering::Relaxed);
            if keys != 0 && send(&mut writer, &mut buf, OUT_KEYBOARD, &[keys - 1]).is_err() {
                break "tablet went away".to_string();
            }
            // Did the tablet ask for another monitor?
            let switch = match (&src, shown2.lock()) {
                (video::Source::Screen(cur), Ok(m)) if m.name != cur.name => Some(m.clone()),
                _ => None,
            };
            if let Some(m) = switch {
                let note = format!("Showing {}", m.name);
                let monitors = display::monitors().unwrap_or_default();
                let mut info = info_text(&pc_cfg2, &cfg2, &monitors, &m.name, &note);
                info.push_str(&format!("switched={}\n", m.name));
                src = video::Source::Screen(m);
                match video::start(&cfg2, &src) {
                    Ok((c, f, new_size)) => {
                        if let Ok(mut old) = child2.lock() {
                            video::stop(&mut old);
                            *old = c;
                        }
                        frames = f;
                        if send(&mut writer, &mut buf, OUT_INFO, info.as_bytes()).is_err()
                            || (new_size != size && send(&mut writer, &mut buf, OUT_CONFIG, &size_msg(new_size)).is_err())
                        {
                            break "tablet went away".to_string();
                        }
                        size = new_size;
                    }
                    Err(e) => break e,
                }
            }
            match video::next_frame(&mut frames, &mut frame) {
                Ok(true) => {
                    if let Err(e) = send(&mut writer, &mut buf, OUT_FRAME, &frame) {
                        break format!("tablet stopped taking video ({e})");
                    }
                    count += 1;
                    continue;
                }
                Ok(false) | Err(_) if closing2.load(Ordering::Relaxed) => break "closing".to_string(),
                Ok(false) | Err(_) => {}
            }
            // The encoder stopped by itself.
            restarts.retain(|t| t.elapsed() < Duration::from_secs(20));
            restarts.push(Instant::now());
            if restarts.len() > 5 {
                break "video encoder keeps stopping".to_string();
            }
            std::thread::sleep(Duration::from_millis(500));
            if let video::Source::Screen(cur) = &src {
                let Ok(m) = display::find_monitor(&cur.name) else {
                    break format!("monitor {} is gone", cur.name);
                };
                log(&format!("screen layout changed; restarting video for {} {}x{}+{}+{}", m.name, m.w, m.h, m.x, m.y));
                src = video::Source::Screen(m);
            } else {
                log("the picture stopped or changed size; restarting video");
            }
            match video::start(&cfg2, &src) {
                Ok((c, f, new_size)) => {
                    if let Ok(mut old) = child2.lock() {
                        video::stop(&mut old);
                        *old = c;
                    }
                    frames = f;
                    if new_size != size && send(&mut writer, &mut buf, OUT_CONFIG, &size_msg(new_size)).is_err() {
                        break "tablet went away".to_string();
                    }
                    size = new_size;
                }
                Err(e) => break e,
            }
        };
        let _ = writer.shutdown(Shutdown::Both);
        (why, count)
    });

    // Touches: tablet → virtual input device, on this thread. Reads time out
    // every 30 ms so time-based gestures (hold = right click) can fire.
    stream.set_read_timeout(Some(Duration::from_millis(30))).map_err(io)?;
    let mut pending: Vec<u8> = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut fingers: Vec<Finger> = Vec::with_capacity(10);
    let mut tap = Tap::default();
    // When to look at the pointer, and which look this is.
    let mut look: Option<(Instant, usize)> = None;
    'read: loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => pending.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
        // Handle every complete message: type u8, length u16, payload.
        let mut off = 0;
        while pending.len() - off >= 3 {
            let kind = pending[off];
            let len = u16::from_be_bytes([pending[off + 1], pending[off + 2]]) as usize;
            if pending.len() - off < 3 + len {
                break;
            }
            let payload = &pending[off + 3..off + 3 + len];
            if kind == IN_TOUCH && len >= 1 {
                fingers.clear();
                let n = payload[0] as usize;
                for i in 0..n {
                    let o = 1 + i * 5;
                    if o + 5 > len {
                        break;
                    }
                    fingers.push(Finger {
                        id: payload[o],
                        x: u16::from_be_bytes([payload[o + 1], payload[o + 2]]),
                        y: u16::from_be_bytes([payload[o + 3], payload[o + 4]]),
                    });
                }
                if let Some(g) = aim.as_ref().and_then(|a| a.lock().ok().and_then(|g| *g)) {
                    g.aim(&mut fingers);
                }
                if let Some(t) = touch.as_mut() {
                    if let Err(e) = t.apply(&fingers) {
                        log(&format!("touch write failed: {e}"));
                    }
                }
                if tap.update(&fingers) {
                    look = Some((Instant::now() + LOOK_AFTER[0], 0));
                }
            } else if kind == IN_TEXT {
                if let Some(k) = keyboard.as_mut() {
                    // (What is typed is never logged.)
                    match k.type_text(&String::from_utf8_lossy(payload)) {
                        Ok(0) => {}
                        Ok(n) => log(&format!("keyboard: {n} character(s) with no US key were left out")),
                        Err(e) => log(&format!("keyboard write failed: {e}")),
                    }
                }
            } else if kind == IN_SWITCH && len >= 1 && !on_wayland && pictures.is_none() && halved.is_none() {
                let list = display::monitors().unwrap_or_default();
                let cur = shown.lock().map(|m| m.name.clone()).unwrap_or_default();
                if let Some(m) = display::neighbour(&list, &cur, payload[0] != 0) {
                    log(&format!("tablet switched to {} {}x{}+{}+{}", m.name, m.w, m.h, m.x, m.y));
                    if let Ok(mut s) = shown.lock() {
                        *s = m.clone();
                    }
                    if let Some(InputDevice::Mouse(mouse)) = touch.as_mut() {
                        mouse.set_screen(m.w, m.h);
                    }
                    if let Some(dev) = mapped_device {
                        if let Err(e) = display::map_touch_to_output(dev, &m.name) {
                            log(&format!("touch: {e}"));
                        }
                    }
                }
            } // unknown message types are skipped, so newer apps still work
            off += 3 + len;
            if off > 1 << 20 {
                break 'read; // nonsense from the other end
            }
        }
        pending.drain(..off);
        if let Some(t) = touch.as_mut() {
            let _ = t.tick();
        }
        if let (Some(w), Some((at, n))) = (watch.as_mut(), look) {
            if Instant::now() >= at {
                let (text, shape) = w.text_pointer();
                look = (!text && n == 0).then(|| (Instant::now() + LOOK_AFTER[1], 1));
                if look.is_none() {
                    log(&format!("tap: pointer shape \"{shape}\"{}", if text { ", a text field" } else { "" }));
                    ask.store(1 + text as u8, Ordering::Relaxed);
                }
            }
        }
    }

    // Clean up: stop the encoder, close the socket, remove the touch device.
    closing.store(true, Ordering::Relaxed);
    if let Ok(mut c) = child.lock() {
        video::stop(&mut c);
    }
    let _ = stream.shutdown(Shutdown::Both);
    let (why, count) = video_thread.join().unwrap_or(("video thread crashed".into(), 0));
    drop(touch.take());
    if let Some((vm, name, dog)) = extra.take() {
        display::turn_off(&name);
        drop(vm); // unplug the virtual monitor
        drop(dog);
    }
    log(&format!("tablet disconnected after {count} frames: {why}"));
    Ok(())
}

/// Size of the extra monitor: tablet shape, a bit smaller than the tablet's
/// own pixels unless asked, rounded to a multiple of 8 for the encoder.
fn extend_size(cfg: &Config, tw: u32, th: u32) -> (u32, u32) {
    let (w, h) = match cfg.extend_size.as_str() {
        "native" => (tw, th),
        "auto" => (tw * 4 / 5, th * 4 / 5),
        other => crate::config::parse_size(other).unwrap_or((tw, th)),
    };
    ((w / 8 * 8).max(320), (h / 8 * 8).max(200))
}

/// Safety net for extend mode: if X stops answering (twice in a row, ~10 s),
/// quit the whole program. Quitting closes evdi, which unplugs the virtual
/// monitor and lets X carry on — a short freeze instead of a reboot.
pub struct Watchdog(Arc<AtomicBool>);

impl Watchdog {
    fn start() -> Watchdog {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        std::thread::spawn(move || {
            let mut misses = 0;
            while !s.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(2));
                if s.load(Ordering::Relaxed) {
                    break;
                }
                if display::x_alive() {
                    misses = 0;
                } else {
                    misses += 1;
                    log(&format!("watchdog: X did not answer ({misses})"));
                    if misses >= 2 {
                        log("watchdog: X seems stuck — stopping video and quitting to unplug the virtual monitor. \
                             Set mode = mirror until this is looked at.");
                        video::kill_all();
                        std::process::exit(3);
                    }
                }
            }
        });
        Watchdog(stop)
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Plugs in the virtual monitor, waits for X to see it, and places it.
fn extend(
    cfg: &Config,
    tw: u32,
    th: u32,
    dpi: u32,
    pictures: Arc<video::FrameSlot>,
) -> Result<(evdi::VirtualMonitor, String, display::Monitor, Watchdog), String> {
    let (w, h) = extend_size(cfg, tw, th);
    // Physical size of the tablet's screen, so X knows the real DPI.
    let mm_w = tw * 254 / (dpi * 10);
    let mm_h = th * 254 / (dpi * 10);
    let before = display::connected_outputs();
    let layout_before = display::monitors()?;
    let edid = evdi::make_edid(w, h, mm_w, mm_h);
    let dog = Watchdog::start();
    let vm = evdi::VirtualMonitor::plug_in(&edid, w, h, pictures)?;

    // Usually X links evdi to the Intel graphics by itself; make sure, once.
    // (Asking about providers makes X re-read every monitor, so not in the loop.)
    std::thread::sleep(Duration::from_millis(300));
    let _ = display::link_providers();
    let start = Instant::now();
    let mut relinked = false;
    let name = loop {
        if !relinked && start.elapsed() > Duration::from_secs(3) {
            let _ = display::link_providers(); // one more try if it is slow to appear
            relinked = true;
        }
        if let Some(n) = display::connected_outputs().into_iter().find(|n| !before.contains(n)) {
            break n;
        }
        if start.elapsed() > Duration::from_secs(10) {
            return Err("the virtual monitor did not show up in X (log out and in once after installing evdi?)".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    // Give the desktop a moment to react to the new monitor, then lay things
    // out ourselves: old monitors where they were, the tablet beside them.
    std::thread::sleep(Duration::from_millis(1500));
    display::place_output(&name, w, h, &cfg.extend_side, &cfg.extend_beside, &layout_before)?;
    let start = Instant::now();
    loop {
        if let Ok(m) = display::find_monitor(&name) {
            log(&format!(
                "virtual monitor {name} on; {} pictures handed back to X so far",
                vm.grabs.load(Ordering::Relaxed)
            ));
            return Ok((vm, name, m, dog));
        }
        if start.elapsed() > Duration::from_secs(5) {
            display::turn_off(&name);
            return Err(format!("could not turn on {name}"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}
