//! A virtual monitor made with evdi (DisplayLink's open-source kernel module).
//!
//! We talk to the evdi kernel module directly (a few ioctls), without
//! libevdi: libevdi waits ~10 s before opening the device because it cannot
//! see that X (running as root) already has it open.
//!
//! IMPORTANT: evdi holds back every screen update ("page flip") on the
//! virtual monitor until its client copies the new picture out ("grab").
//! If nobody grabs, X waits ~10 s on each update and every screen freezes.
//! So while the monitor is plugged in, a thread here keeps grabbing: ask for
//! an update, and copy the picture whenever evdi says one is ready. (The
//! picture the tablet shows is this same copy, so X never has to be captured
//! a second time.)

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ioctl numbers: DRM_IOWR(DRM_COMMAND_BASE + n, struct) from evdi_drm.h (x86-64 sizes)
const IOCTL_CONNECT: libc::c_ulong = 0xC020_6440; // struct drm_evdi_connect, 32 bytes
const IOCTL_REQUEST_UPDATE: libc::c_ulong = 0xC004_6441; // struct drm_evdi_request_update, 4 bytes
const IOCTL_GRABPIX: libc::c_ulong = 0xC028_6442; // struct drm_evdi_grabpix, 40 bytes
const IOCTL_DROP_MASTER: libc::c_ulong = 0x641f; // DRM_IOCTL_DROP_MASTER

const EVENT_UPDATE_READY: u32 = 0x8000_0000;
const EVENT_MODE_CHANGED: u32 = 0x8000_0002;
const GRABPIX_MODE_DIRTY: i32 = 1;
const MAX_DIRTS: usize = 16;

#[repr(C)]
struct Connect {
    connected: i32,
    dev_index: i32,
    edid: *const u8,
    edid_length: u32,
    pixel_area_limit: u32,
    pixel_per_second_limit: u32,
}

#[repr(C)]
struct GrabPix {
    mode: i32,
    buf_width: i32,
    buf_height: i32,
    buf_byte_stride: i32,
    buffer: *mut u8,
    num_rects: i32,
    rects: *mut ClipRect,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ClipRect {
    x1: u16,
    y1: u16,
    x2: u16,
    y2: u16,
}

fn ioctl<T>(fd: i32, req: libc::c_ulong, arg: *mut T) -> std::io::Result<i32> {
    loop {
        // SAFETY: arg points at a struct laid out like the kernel's, alive for the call.
        let r = unsafe { libc::ioctl(fd, req as _, arg) };
        if r >= 0 {
            return Ok(r);
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

/// Finds /dev/dri/cardN that belongs to the evdi driver.
fn find_card() -> Result<(i32, String), String> {
    let dir = std::fs::read_dir("/sys/class/drm").map_err(|e| e.to_string())?;
    for entry in dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(num) = name.strip_prefix("card").and_then(|n| n.parse::<i32>().ok()) else { continue };
        let driver = std::fs::read_link(entry.path().join("device/driver")).unwrap_or_default();
        if driver.file_name().map(|f| f == "evdi").unwrap_or(false) {
            return Ok((num, format!("/dev/dri/{name}")));
        }
    }
    Err("no evdi device — is the evdi module loaded? (setup/install-evdi.sh, then reboot)".into())
}

/// True if the evdi module is loaded (extend mode is possible).
pub fn available() -> bool {
    find_card().is_ok()
}

/// A connected virtual monitor. Dropping it unplugs the monitor.
pub struct VirtualMonitor {
    card: Arc<File>,
    stop_fd: [i32; 2],
    grabber: Option<std::thread::JoinHandle<()>>,
    /// Pictures copied out of evdi so far (for the log).
    pub grabs: Arc<AtomicU64>,
}

impl VirtualMonitor {
    /// `pictures` receives a copy of every picture (the tablet's video source).
    pub fn plug_in(
        edid: &[u8],
        width: u32,
        height: u32,
        pictures: Arc<crate::video::FrameSlot>,
    ) -> Result<VirtualMonitor, String> {
        let (index, path) = find_card()?;
        let card = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| format!("could not open {path}: {e}"))?;
        // If nobody else had it open we became its "master"; X must stay master.
        let _ = ioctl::<u8>(card.as_raw_fd(), IOCTL_DROP_MASTER, std::ptr::null_mut());
        let card = Arc::new(card);

        let mut stop_fd = [0i32; 2];
        // SAFETY: pipe() fills two fds.
        if unsafe { libc::pipe(stop_fd.as_mut_ptr()) } != 0 {
            return Err("pipe() failed".into());
        }
        let grabs = Arc::new(AtomicU64::new(0));
        // Start grabbing BEFORE connecting, so no update is ever left waiting.
        let (c2, g2, stop_read) = (card.clone(), grabs.clone(), stop_fd[0]);
        let grabber = std::thread::Builder::new()
            .name("evdi-grab".into())
            .spawn(move || grab_loop(&c2, stop_read, &g2, &pictures))
            .map_err(|e| e.to_string())?;

        let area = width * height;
        let mut c = Connect {
            connected: 1,
            dev_index: index,
            edid: edid.as_ptr(),
            edid_length: edid.len() as u32,
            pixel_area_limit: area,
            pixel_per_second_limit: area * 61,
        };
        let vm = VirtualMonitor { card, stop_fd, grabber: Some(grabber), grabs };
        ioctl(vm.card.as_raw_fd(), IOCTL_CONNECT, &mut c).map_err(|e| format!("evdi connect failed: {e}"))?;
        Ok(vm)
    }
}

fn grab_loop(card: &File, stop_read: i32, grabs: &AtomicU64, pictures: &crate::video::FrameSlot) {
    let fd = card.as_raw_fd();
    let mut pixels: Vec<u8> = Vec::new();
    let (mut w, mut h) = (0i32, 0i32);
    let mut rects = [ClipRect::default(); MAX_DIRTS];
    let mut waiting = false; // asked for an update; evdi will say when it is ready
    let mut events = [0u8; 4096];
    let mut last_log = Instant::now();
    // How long each copy holds X up (evdi lets X go on only after it).
    let (mut t_sum, mut t_max, mut t_n) = (Duration::ZERO, Duration::ZERO, 0u32);
    let mut t_stats = Instant::now();

    let mut grab = |pixels: &mut Vec<u8>, rects: &mut [ClipRect; MAX_DIRTS], w: i32, h: i32| {
        let t0 = Instant::now();
        let mut g = GrabPix {
            mode: GRABPIX_MODE_DIRTY,
            buf_width: w,
            buf_height: h,
            buf_byte_stride: w * 4,
            buffer: pixels.as_mut_ptr(),
            num_rects: MAX_DIRTS as i32,
            rects: rects.as_mut_ptr(),
        };
        let ok = ioctl(fd, IOCTL_GRABPIX, &mut g).is_ok();
        let took = t0.elapsed();
        t_sum += took;
        t_max = t_max.max(took);
        t_n += 1;
        if t_stats.elapsed() > Duration::from_secs(30) && t_n > 0 {
            crate::log(&format!(
                "evdi copy: {} copies in 30 s, average {:.1} ms, longest {:.1} ms",
                t_n,
                t_sum.as_secs_f64() * 1000.0 / t_n as f64,
                t_max.as_secs_f64() * 1000.0
            ));
            (t_sum, t_max, t_n) = (Duration::ZERO, Duration::ZERO, 0);
            t_stats = Instant::now();
        }
        if ok {
            // The buffer always holds the whole picture (only changed parts are copied in).
            pictures.publish(pixels, w as u32, h as u32);
        }
        grabs.fetch_add(1, Ordering::Relaxed);
    };

    loop {
        let mut fds = [
            libc::pollfd { fd, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: stop_read, events: libc::POLLIN, revents: 0 },
        ];
        // SAFETY: valid pollfd array.
        let r = unsafe { libc::poll(fds.as_mut_ptr(), 2, 250) };
        if fds[1].revents != 0 {
            break;
        }
        let mut update_ready = false;
        if r > 0 && fds[0].revents & libc::POLLIN != 0 {
            // DRM events: { u32 type, u32 length, payload }, several per read.
            let n = (&*card).read(&mut events).unwrap_or(0);
            let mut off = 0;
            while off + 8 <= n {
                let kind = u32::from_ne_bytes(events[off..off + 4].try_into().unwrap());
                let len = u32::from_ne_bytes(events[off + 4..off + 8].try_into().unwrap()) as usize;
                if len < 8 || off + len > n {
                    break;
                }
                match kind {
                    EVENT_UPDATE_READY => update_ready = true,
                    EVENT_MODE_CHANGED if len >= 16 => {
                        let nw = i32::from_ne_bytes(events[off + 8..off + 12].try_into().unwrap());
                        let nh = i32::from_ne_bytes(events[off + 12..off + 16].try_into().unwrap());
                        if nw > 0 && nh > 0 && (nw, nh) != (w, h) {
                            w = nw;
                            h = nh;
                            pixels = vec![0u8; (w * h * 4) as usize];
                            crate::log(&format!("virtual monitor mode {w}x{h}"));
                        }
                        waiting = false;
                    }
                    _ => {}
                }
                off += len;
            }
        } else if r > 0 && fds[0].revents & (libc::POLLERR | libc::POLLHUP) != 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        if w == 0 {
            continue; // no picture size yet
        }
        if update_ready {
            grab(&mut pixels, &mut rects, w, h);
            waiting = false;
        }
        if !waiting {
            // 1 = a picture is ready right now; otherwise evdi sends UPDATE_READY later.
            match ioctl(fd, IOCTL_REQUEST_UPDATE, &mut 0i32) {
                Ok(1) => grab(&mut pixels, &mut rects, w, h),
                Ok(_) => waiting = true,
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        if last_log.elapsed() > Duration::from_secs(600) {
            last_log = Instant::now();
            crate::log(&format!("virtual monitor: {} pictures handed back to X", grabs.load(Ordering::Relaxed)));
        }
    }
}

impl Drop for VirtualMonitor {
    fn drop(&mut self) {
        // SAFETY: writing one byte to our own pipe wakes the grab thread.
        unsafe { libc::write(self.stop_fd[1], b"x".as_ptr() as *const libc::c_void, 1) };
        if let Some(t) = self.grabber.take() {
            let _ = t.join();
        }
        // Disconnecting also releases any update evdi is still holding.
        let mut c = Connect {
            connected: 0,
            dev_index: 0,
            edid: std::ptr::null(),
            edid_length: 0,
            pixel_area_limit: 0,
            pixel_per_second_limit: 0,
        };
        let _ = ioctl(self.card.as_raw_fd(), IOCTL_CONNECT, &mut c);
        // SAFETY: closing our own pipe fds. The card file closes when dropped.
        unsafe {
            libc::close(self.stop_fd[0]);
            libc::close(self.stop_fd[1]);
        }
    }
}

// ------------------------------------------------------------------ EDID

/// A minimal EDID 1.4 block describing a monitor with exactly one mode,
/// `width`x`height` at 60 Hz (CVT reduced-blanking style timings).
pub fn make_edid(width: u32, height: u32, mm_w: u32, mm_h: u32) -> [u8; 128] {
    let mut e = [0u8; 128];
    e[0..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
    // Manufacturer "TDP" (Tablet DisPlay): 5-bit letters, A=1.
    let m = |c: u8| (c - b'A' + 1) as u16;
    let id = (m(b'T') << 10) | (m(b'D') << 5) | m(b'P');
    e[8..10].copy_from_slice(&id.to_be_bytes());
    e[10..12].copy_from_slice(&0x0001u16.to_le_bytes()); // product code
    e[12..16].copy_from_slice(&1u32.to_le_bytes()); // serial
    e[16] = 1; // week
    e[17] = 36; // year of manufacture: 1990 + 36 = 2026
    e[18] = 1;
    e[19] = 4; // EDID 1.4
    e[20] = 0xA5; // digital, 8 bits per colour, DisplayPort
    e[21] = (mm_w / 10).clamp(1, 255) as u8; // size in cm
    e[22] = (mm_h / 10).clamp(1, 255) as u8;
    e[23] = 120; // gamma 2.2
    e[24] = 0x06; // RGB, preferred timing is native, continuous frequency off
    // Chromaticity (sRGB)
    e[25..35].copy_from_slice(&[0xEE, 0x91, 0xA3, 0x54, 0x4C, 0x99, 0x26, 0x0F, 0x50, 0x54]);
    // No established timings; standard timings unused (0x01 0x01).
    for i in 0..8 {
        e[38 + i * 2] = 0x01;
        e[39 + i * 2] = 0x01;
    }

    // Detailed timing descriptor #1: the one mode.
    let (hblank, hfront, hsync) = (160u32, 48u32, 32u32);
    let (vfront, vsync) = (3u32, 6u32);
    let vblank = ((height as f64 * 0.03).ceil() as u32).max(vfront + vsync + 8); // ~460 µs
    let htotal = width + hblank;
    let vtotal = height + vblank;
    let clock_10khz = ((htotal as u64 * vtotal as u64 * 60) / 10_000) as u32;
    let d = &mut e[54..72];
    d[0..2].copy_from_slice(&(clock_10khz as u16).to_le_bytes());
    d[2] = (width & 0xFF) as u8;
    d[3] = (hblank & 0xFF) as u8;
    d[4] = (((width >> 8) & 0xF) << 4 | ((hblank >> 8) & 0xF)) as u8;
    d[5] = (height & 0xFF) as u8;
    d[6] = (vblank & 0xFF) as u8;
    d[7] = (((height >> 8) & 0xF) << 4 | ((vblank >> 8) & 0xF)) as u8;
    d[8] = (hfront & 0xFF) as u8;
    d[9] = (hsync & 0xFF) as u8;
    d[10] = (((vfront & 0xF) << 4) | (vsync & 0xF)) as u8;
    d[11] = ((((hfront >> 8) & 3) << 6) | (((hsync >> 8) & 3) << 4)) as u8;
    d[12] = (mm_w & 0xFF) as u8;
    d[13] = (mm_h & 0xFF) as u8;
    d[14] = ((((mm_w >> 8) & 0xF) << 4) | ((mm_h >> 8) & 0xF)) as u8;
    d[15] = 0;
    d[16] = 0;
    d[17] = 0x1E; // digital separate sync, +vsync, +hsync

    // Descriptor #2: monitor name.
    let name = b"TabletDisplay"; // 13 characters is the most an EDID name holds
    let n = &mut e[72..90];
    n[3] = 0xFC;
    let mut text = [0x20u8; 13];
    text[..name.len()].copy_from_slice(name);
    if name.len() < 13 {
        text[name.len()] = 0x0A;
    }
    n[5..18].copy_from_slice(&text);
    // Descriptor #3: range limits (loose).
    let r = &mut e[90..108];
    r[3] = 0xFD;
    r[5] = 30; // min V Hz
    r[6] = 75; // max V Hz
    r[7] = 30; // min H kHz
    r[8] = 255; // max H kHz
    r[9] = ((clock_10khz / 1000) + 1).min(255) as u8; // max clock / 10 MHz
    r[10] = 0x01; // range limits only
    r[11] = 0x0A;
    for b in r[12..18].iter_mut() {
        *b = 0x20;
    }
    // Descriptor #4: dummy.
    e[108 + 3] = 0x10;

    e[126] = 0; // no extension blocks
    let sum: u32 = e[..127].iter().map(|&b| b as u32).sum();
    e[127] = ((256 - (sum % 256)) % 256) as u8;
    e
}

#[cfg(test)]
mod tests {
    #[test]
    fn edid_checksum_and_dump() {
        let e = super::make_edid(1600, 960, 211, 127);
        let sum: u32 = e.iter().map(|&b| b as u32).sum();
        assert_eq!(sum % 256, 0);
        if let Ok(p) = std::env::var("EDID_OUT") {
            std::fs::write(p, e).unwrap();
        }
    }
}
