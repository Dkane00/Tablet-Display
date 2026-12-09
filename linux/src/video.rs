//! Screen capture + H.264 encoding, done by a `gst-launch-1.0` child process.
//!
//! GStreamer does the heavy work (in C, with the Intel video hardware). Its
//! output is wrapped by `gdppay`, which puts a 62-byte header in front of each
//! encoded frame, so we always know exactly where one frame ends — the tablet
//! can show each frame the moment it arrives.

use crate::config::Config;
use crate::display::Monitor;
use std::io::Read;
use std::process::{Child, ChildStdout, Command, Stdio};

const GDP_HEADER_LEN: usize = 62;
const GDP_PAYLOAD_BUFFER: u16 = 1;

pub fn pipeline_args(cfg: &Config, mon: &Monitor) -> Vec<String> {
    let key_int = cfg.fps * 2; // a full picture every 2 seconds
    let source = format!(
        "ximagesrc startx={} starty={} endx={} endy={} use-damage=false show-pointer={} \
         ! video/x-raw,framerate={}/1 ! queue max-size-buffers=1 leaky=downstream",
        mon.x,
        mon.y,
        mon.x + mon.w as i32 - 1,
        mon.y + mon.h as i32 - 1,
        cfg.show_pointer,
        cfg.fps
    );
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

pub fn start(cfg: &Config, mon: &Monitor) -> Result<(Child, ChildStdout), String> {
    let mut child = Command::new("gst-launch-1.0")
        .args(pipeline_args(cfg, mon))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("could not start gst-launch-1.0: {e}"))?;
    let out = child.stdout.take().ok_or("no stdout from gst-launch-1.0")?;
    Ok((child, out))
}

/// Reads the next encoded frame into `frame`. Returns false at end of stream.
pub fn next_frame(src: &mut ChildStdout, frame: &mut Vec<u8>) -> std::io::Result<bool> {
    let mut header = [0u8; GDP_HEADER_LEN];
    loop {
        match src.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(e) => return Err(e),
        }
        let kind = u16::from_be_bytes([header[4], header[5]]);
        let len = u32::from_be_bytes([header[6], header[7], header[8], header[9]]) as usize;
        if len > 64 * 1024 * 1024 {
            return Err(std::io::Error::other("bad GDP packet length"));
        }
        frame.resize(len, 0);
        src.read_exact(frame)?;
        if kind == GDP_PAYLOAD_BUFFER {
            return Ok(true);
        }
        // caps / events: not needed, skip
    }
}
