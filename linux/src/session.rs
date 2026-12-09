//! One connection from the tablet app: send it video, take touches back.
//!
//! Wire format (all numbers big-endian):
//!   tablet → PC, once:  "TDSP" , version u8 (=1), screen width u16, height u16, dpi u16
//!   tablet → PC, then:  type u8, length u16, payload
//!       type 1 TOUCH: count u8, then count × (pointer id u8, x u16, y u16)
//!                     x/y are 0..65535 across the video picture; the list is
//!                     every finger on the glass right now (empty = all lifted)
//!   PC → tablet:        type u8, length u32, payload
//!       type 1 CONFIG: video width u16, height u16
//!       type 2 FRAME:  one H.264 access unit, Annex-B byte stream

use crate::config::{Config, MOUSE_DEVICE_NAME, TOUCH_DEVICE_NAME};
use crate::touch::{Finger, InputDevice, TouchMouse, TouchScreen};
use crate::{display, log, video};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAGIC: &[u8; 4] = b"TDSP";
const VERSION: u8 = 1;
const IN_TOUCH: u8 = 1;
const OUT_CONFIG: u8 = 1;
const OUT_FRAME: u8 = 2;

fn send(w: &mut TcpStream, buf: &mut Vec<u8>, kind: u8, payload: &[u8]) -> std::io::Result<()> {
    buf.clear();
    buf.push(kind);
    buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    buf.extend_from_slice(payload);
    w.write_all(buf)
}

pub fn run(cfg: &Config, mut stream: TcpStream) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    stream.set_nodelay(true).map_err(io)?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(io)?;
    let mut hello = [0u8; 11];
    stream.read_exact(&mut hello).map_err(|e| format!("no hello from tablet: {e}"))?;
    if &hello[0..4] != MAGIC || hello[4] != VERSION {
        return Err("not the Tablet Display app, or a different version".into());
    }
    let tw = u16::from_be_bytes([hello[5], hello[6]]);
    let th = u16::from_be_bytes([hello[7], hello[8]]);
    stream.set_read_timeout(None).map_err(io)?;

    let mon = display::find_monitor(&cfg.output)?;
    log(&format!(
        "tablet connected ({tw}x{th}); mirroring {} {}x{}+{}+{}",
        mon.name, mon.w, mon.h, mon.x, mon.y
    ));

    let (made, dev_name) = if cfg.touch_input == "touch" {
        (TouchScreen::create(TOUCH_DEVICE_NAME, mon.mm_w, mon.mm_h).map(InputDevice::Touch), TOUCH_DEVICE_NAME)
    } else {
        (TouchMouse::create(MOUSE_DEVICE_NAME, mon.w, mon.h).map(InputDevice::Mouse), MOUSE_DEVICE_NAME)
    };
    let mut touch = match made {
        Ok(t) => {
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

    let (child, mut frames) = video::start(cfg, &mon)?;
    let child = Arc::new(Mutex::new(child));

    let mut writer = stream.try_clone().map_err(io)?;
    let mut buf = Vec::with_capacity(256 * 1024);
    let mut cfg_msg = Vec::new();
    cfg_msg.extend_from_slice(&(mon.w as u16).to_be_bytes());
    cfg_msg.extend_from_slice(&(mon.h as u16).to_be_bytes());
    send(&mut writer, &mut buf, OUT_CONFIG, &cfg_msg).map_err(io)?;

    // Video: GStreamer → tablet, on its own thread.
    let video_thread = std::thread::spawn(move || {
        let mut frame = Vec::with_capacity(256 * 1024);
        let mut count: u64 = 0;
        let why = loop {
            match video::next_frame(&mut frames, &mut frame) {
                Ok(true) => {
                    if let Err(e) = send(&mut writer, &mut buf, OUT_FRAME, &frame) {
                        break format!("tablet stopped taking video ({e})");
                    }
                    count += 1;
                }
                Ok(false) => break "video encoder stopped".to_string(),
                Err(e) => break format!("video read error: {e}"),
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
                if let Some(t) = touch.as_mut() {
                    if let Err(e) = t.apply(&fingers) {
                        log(&format!("touch write failed: {e}"));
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
    }

    // Clean up: stop the encoder, close the socket, remove the touch device.
    if let Ok(mut c) = child.lock() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = stream.shutdown(Shutdown::Both);
    let (why, count) = video_thread.join().unwrap_or(("video thread crashed".into(), 0));
    drop(touch.take());
    log(&format!("tablet disconnected after {count} frames: {why}"));
    Ok(())
}
