//! Screen capture + H.264 encoding, done by a `gst-launch-1.0` child process.
//!
//! GStreamer does the heavy work (in C, with the Intel video hardware). Its
//! output is wrapped by `gdppay`, which puts a 62-byte header in front of each
//! encoded frame, so we always know exactly where one frame ends — the tablet
//! can show each frame the moment it arrives.

use crate::config::Config;
use crate::display::Monitor;
use std::io::{Read, Write};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Where the picture comes from.
#[derive(Clone)]
pub enum Source {
    /// Capture a monitor's area of the X screen (mirror mode).
    Screen(Monitor),
    /// Pictures evdi hands us for the virtual monitor (extend mode) — no
    /// second capture from X needed.
    Frames(Arc<FrameSlot>),
    /// A screen the Wayland desktop shares with us.
    Wayland(crate::wayland::Capture),
}

/// The newest picture of the virtual monitor (BGRx, 4 bytes per pixel).
pub struct FrameSlot {
    inner: Mutex<Slot>,
    changed: Condvar,
}

#[derive(Default)]
struct Slot {
    buf: Vec<u8>,
    w: u32,
    h: u32,
    seq: u64,
}

impl FrameSlot {
    pub fn new() -> Arc<FrameSlot> {
        Arc::new(FrameSlot { inner: Mutex::new(Slot::default()), changed: Condvar::new() })
    }
    /// Called by the evdi grab thread after each picture.
    pub fn publish(&self, pixels: &[u8], w: u32, h: u32) {
        if let Ok(mut s) = self.inner.lock() {
            s.buf.clear();
            s.buf.extend_from_slice(pixels);
            s.w = w;
            s.h = h;
            s.seq += 1;
        }
        self.changed.notify_all();
    }
    /// Current picture size, waiting up to `wait` for the first picture.
    pub fn size(&self, wait: Duration) -> Option<(u32, u32)> {
        let start = Instant::now();
        let mut s = self.inner.lock().ok()?;
        while s.seq == 0 {
            let left = wait.checked_sub(start.elapsed())?;
            s = self.changed.wait_timeout(s, left).ok()?.0;
        }
        Some((s.w, s.h))
    }
}

/// Encoders we started, so the watchdog can kill them before quitting.
static ENCODERS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Force-kill every encoder we started (works even on a stopped process).
pub fn kill_all() {
    if let Ok(list) = ENCODERS.lock() {
        for &pid in list.iter() {
            // SAFETY: plain kill(2) on a pid we started.
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        }
    }
}

/// Stop and forget one encoder.
pub fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
    if let Ok(mut list) = ENCODERS.lock() {
        list.retain(|&p| p != child.id());
    }
}

const GDP_HEADER_LEN: usize = 62;
const GDP_PAYLOAD_BUFFER: u16 = 1;
const GDP_PAYLOAD_CAPS: u16 = 2;

pub fn pipeline_args(cfg: &Config, src: &Source, size: (u32, u32)) -> Vec<String> {
    let key_int = cfg.fps * 2; // a full picture every 2 seconds
    let source = match src {
        Source::Screen(mon) => screen_source(cfg, mon),
        // Raw pictures arrive on stdin, one whole frame at a time.
        Source::Frames(_) => format!(
            "fdsrc fd=0 blocksize={} do-timestamp=true \
             ! rawvideoparse format=bgrx width={} height={} framerate={}/1 \
             ! queue max-size-buffers=1 leaky=downstream",
            size.0 * size.1 * 4,
            size.0,
            size.1,
            cfg.fps
        ),
        Source::Wayland(_) => unreachable!("wayland::start builds its own source"),
    };
    pipeline_rest(cfg, source, key_int)
}

/// The full gst-launch arguments for a source that needs no help from us.
pub fn pipeline_to_stdout(cfg: &Config, source: String) -> Vec<String> {
    pipeline_rest(cfg, source, cfg.fps * 2)
}

/// Remembers an encoder, so `kill_all` can reach it.
pub fn track(child: &Child) {
    if let Ok(mut list) = ENCODERS.lock() {
        list.push(child.id());
    }
}

fn screen_source(cfg: &Config, mon: &Monitor) -> String {
    format!(
        "ximagesrc startx={} starty={} endx={} endy={} use-damage=false show-pointer={} \
         ! video/x-raw,framerate={}/1 ! queue max-size-buffers=1 leaky=downstream",
        mon.x,
        mon.y,
        mon.x + mon.w as i32 - 1,
        mon.y + mon.h as i32 - 1,
        cfg.show_pointer,
        cfg.fps
    )
}

fn pipeline_rest(cfg: &Config, source: String, key_int: u32) -> Vec<String> {
    let encode = match cfg.encoder.as_str() {
        "va" => format!(
            "vapostproc ! video/x-raw(memory:VAMemory),format=NV12 \
             ! vah264lpenc rate-control=cbr bitrate={} key-int-max={} b-frames=0",
            cfg.bitrate_kbps, key_int
        ),
        "x264" => format!(
            "videoconvert ! video/x-raw,format=I420 \
             ! x264enc tune=zerolatency speed-preset=ultrafast bitrate={} key-int-max={}",
            cfg.bitrate_kbps, key_int
        ),
        _ => format!(
            "vaapipostproc ! video/x-raw(memory:VASurface),format=NV12 \
             ! vaapih264enc rate-control=cbr bitrate={} keyframe-period={} max-bframes=0",
            cfg.bitrate_kbps, key_int
        ),
    };
    let sink = "h264parse config-interval=-1 \
                ! video/x-h264,stream-format=byte-stream,alignment=au \
                ! gdppay ! fdsink fd=1 sync=false";
    let mut args = vec!["-q".to_string()];
    args.extend(format!("{source} ! {encode} ! {sink}").split_whitespace().map(String::from));
    args
}

/// Starts the encoder. Returns it, its output, and the picture size.
pub fn start(cfg: &Config, src: &Source) -> Result<(Child, ChildStdout, (u32, u32)), String> {
    if let Source::Wayland(capture) = src {
        return crate::wayland::start(cfg, capture);
    }
    let size = match src {
        Source::Screen(m) => (m.w, m.h),
        Source::Frames(slot) => slot.size(Duration::from_secs(5)).ok_or("no picture from the virtual monitor yet")?,
        Source::Wayland(_) => unreachable!("handled above"),
    };
    let frames = matches!(src, Source::Frames(_));
    let mut child = Command::new("gst-launch-1.0")
        .args(pipeline_args(cfg, src, size))
        .stdin(if frames { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("could not start gst-launch-1.0: {e}"))?;
    track(&child);
    let out = child.stdout.take().ok_or("no stdout from gst-launch-1.0")?;
    if let Source::Frames(slot) = src {
        let stdin = child.stdin.take().ok_or("no stdin for gst-launch-1.0")?;
        let (slot, fps) = (slot.clone(), cfg.fps.max(1));
        std::thread::spawn(move || feed(slot, stdin, size, fps));
    }
    Ok((child, out, size))
}

/// Writes the newest picture to the encoder whenever it changes, at most
/// `fps` times a second (in-between pictures are skipped, the last one is
/// always sent). Ends when the encoder goes away or the picture size changes
/// (closing stdin makes the encoder finish, and the session starts a new one).
fn feed(slot: Arc<FrameSlot>, mut stdin: std::process::ChildStdin, size: (u32, u32), fps: u32) {
    let gap = Duration::from_micros(1_000_000 / fps as u64);
    let mut frame: Vec<u8> = Vec::new();
    let mut last_seq = 0u64;
    let mut last_sent = Instant::now() - gap;
    loop {
        // Pace: no faster than fps.
        let since = last_sent.elapsed();
        if since < gap {
            std::thread::sleep(gap - since);
        }
        {
            let Ok(mut s) = slot.inner.lock() else { return };
            while s.seq == last_seq {
                match slot.changed.wait_timeout(s, Duration::from_secs(1)) {
                    Ok((g, _)) => s = g,
                    Err(_) => return,
                }
                // Still nothing new: send the same picture now and then, so
                // a tablet that just connected is never left without one.
                if s.seq == last_seq && last_sent.elapsed() > Duration::from_secs(2) {
                    break;
                }
            }
            if (s.w, s.h) != size {
                return;
            }
            frame.clear();
            frame.extend_from_slice(&s.buf);
            last_seq = s.seq;
        }
        if stdin.write_all(&frame).is_err() {
            return;
        }
        last_sent = Instant::now();
    }
}

/// Reads up to the stream's description and returns the picture size. For a
/// source whose size is not known in advance; comes before the first frame.
pub fn read_size(src: &mut impl Read) -> std::io::Result<(u32, u32)> {
    let mut payload = Vec::new();
    loop {
        match next_packet(src, &mut payload)? {
            Some(GDP_PAYLOAD_CAPS) => {
                let caps = String::from_utf8_lossy(&payload);
                return caps_size(&caps).ok_or_else(|| std::io::Error::other("stream has no picture size"));
            }
            Some(GDP_PAYLOAD_BUFFER) | None => return Err(std::io::Error::other("the stream ended early")),
            Some(_) => {}
        }
    }
}

fn caps_size(caps: &str) -> Option<(u32, u32)> {
    let field = |name: &str| {
        let rest = caps.split_once(&format!("{name}=(int)"))?.1;
        rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok()
    };
    Some((field("width")?, field("height")?))
}

/// Reads the next encoded frame into `frame`. Returns false at end of stream.
pub fn next_frame(src: &mut ChildStdout, frame: &mut Vec<u8>) -> std::io::Result<bool> {
    loop {
        match next_packet(src, frame)? {
            Some(GDP_PAYLOAD_BUFFER) => return Ok(true),
            Some(_) => {} // caps / events: not needed, skip
            None => return Ok(false),
        }
    }
}

/// Reads one GDP packet into `payload` and returns its type; None at the end.
fn next_packet(src: &mut impl Read, payload: &mut Vec<u8>) -> std::io::Result<Option<u16>> {
    let mut header = [0u8; GDP_HEADER_LEN];
    match src.read_exact(&mut header) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let kind = u16::from_be_bytes([header[4], header[5]]);
    let len = u32::from_be_bytes([header[6], header[7], header[8], header[9]]) as usize;
    if len > 64 * 1024 * 1024 {
        return Err(std::io::Error::other("bad GDP packet length"));
    }
    payload.resize(len, 0);
    src.read_exact(payload)?;
    Ok(Some(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_comes_from_the_caps_packet() {
        let caps = b"video/x-h264, width=(int)1600, height=(int)960, framerate=(fraction)30/1\0";
        let mut stream = vec![0u8; GDP_HEADER_LEN];
        stream[5] = GDP_PAYLOAD_CAPS as u8;
        stream[9] = caps.len() as u8;
        stream.extend_from_slice(caps);
        assert_eq!(read_size(&mut stream.as_slice()).unwrap(), (1600, 960));
    }
}
