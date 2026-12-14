//! Virtual input devices made with the kernel's uinput module.
//!
//! The tablet sends the full list of fingers on the glass each time anything
//! changes. Two ways to turn that into input on the PC:
//!
//! * `TouchScreen` ("touch" setting): a real multi-touch screen. Apps that
//!   understand touch get native touch; others get the touch-to-mouse
//!   emulation built into X. Chrome/Electron title bars can't be dragged.
//! * `TouchMouse` ("mouse" setting, default): an absolute mouse, like the
//!   pointer in a virtual machine. Works the same in every program:
//!     tap = left click, touch-and-drag = left drag,
//!     hold still ~½ s = right click, two-finger drag = scroll wheel.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

// Event types and codes from <linux/input-event-codes.h>
const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_TOOL_FINGER: u16 = 0x145;
const BTN_TOUCH: u16 = 0x14a;
const BTN_TOOL_DOUBLETAP: u16 = 0x14d;
const BTN_TOOL_TRIPLETAP: u16 = 0x14e;
const REL_HWHEEL: u16 = 0x06;
const REL_WHEEL: u16 = 0x08;
const REL_WHEEL_HI_RES: u16 = 0x0b;
const REL_HWHEEL_HI_RES: u16 = 0x0c;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;
const INPUT_PROP_DIRECT: u32 = 0x01;
const BUS_VIRTUAL: u16 = 0x06;

// ioctl numbers from <linux/uinput.h> (_IO / _IOW with type 'U')
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503; // struct uinput_setup = 92 bytes
const UI_ABS_SETUP: libc::c_ulong = 0x401c_5504; // struct uinput_abs_setup = 28 bytes
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;
const UI_SET_ABSBIT: libc::c_ulong = 0x4004_5567;
const UI_SET_PROPBIT: libc::c_ulong = 0x4004_556e;

pub const MAX_SLOTS: usize = 10;
pub const AXIS_MAX: i32 = 65535;

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct AbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
struct UinputAbsSetup {
    code: u16,
    _pad: u16,
    absinfo: AbsInfo,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Finger {
    pub id: u8,
    pub x: u16,
    pub y: u16,
}

fn ioctl_int(fd: i32, req: libc::c_ulong, val: u32) -> std::io::Result<()> {
    // SAFETY: plain integer-argument ioctl on an open uinput fd.
    let r = unsafe { libc::ioctl(fd, req as _, val as libc::c_ulong) };
    if r < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn ioctl_ptr<T>(fd: i32, req: libc::c_ulong, val: &T) -> std::io::Result<()> {
    // SAFETY: the struct layout matches the kernel's, and it outlives the call.
    let r = unsafe { libc::ioctl(fd, req as _, val as *const T) };
    if r < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// A uinput device being set up, then sending events.
struct Uinput {
    file: File,
    buf: Vec<u8>,
}

impl Uinput {
    fn open() -> std::io::Result<Uinput> {
        let file = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open("/dev/uinput")?;
        Ok(Uinput { file, buf: Vec::with_capacity(512) })
    }
    fn fd(&self) -> i32 {
        self.file.as_raw_fd()
    }
    fn abs(&self, code: u16, max: i32, res: i32) -> std::io::Result<()> {
        ioctl_int(self.fd(), UI_SET_ABSBIT, code as u32)?;
        let setup = UinputAbsSetup {
            code,
            _pad: 0,
            absinfo: AbsInfo { value: 0, minimum: 0, maximum: max, fuzz: 0, flat: 0, resolution: res },
        };
        ioctl_ptr(self.fd(), UI_ABS_SETUP, &setup)
    }
    fn create(&self, name: &str, product: u16) -> std::io::Result<()> {
        let mut setup = UinputSetup {
            id: InputId { bustype: BUS_VIRTUAL, vendor: 0x1d6b, product, version: 1 },
            name: [0; 80],
            ff_effects_max: 0,
        };
        let n = name.len().min(79);
        setup.name[..n].copy_from_slice(&name.as_bytes()[..n]);
        ioctl_ptr(self.fd(), UI_DEV_SETUP, &setup)?;
        ioctl_int(self.fd(), UI_DEV_CREATE, 0)
    }
    fn push(&mut self, kind: u16, code: u16, value: i32) {
        // struct input_event on 64-bit: 16-byte timeval (zero = kernel fills it in), type, code, value
        self.buf.extend_from_slice(&[0u8; 16]);
        self.buf.extend_from_slice(&kind.to_ne_bytes());
        self.buf.extend_from_slice(&code.to_ne_bytes());
        self.buf.extend_from_slice(&value.to_ne_bytes());
    }
    /// Ends the event group with SYN_REPORT and sends it, if anything is queued.
    fn flush(&mut self) -> std::io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        self.push(EV_SYN, SYN_REPORT, 0);
        let r = (&self.file).write_all(&self.buf);
        self.buf.clear();
        r
    }
}

impl Drop for Uinput {
    fn drop(&mut self) {
        let _ = ioctl_int(self.fd(), UI_DEV_DESTROY, 0);
    }
}

// ---------------------------------------------------------------- keyboard

const KEY_LEFTSHIFT: u16 = 42;

/// The key that types `c` on a US keyboard, and whether Shift is needed.
/// Curly quotes and dashes, which tablet keyboards like to use, become plain.
fn us_key(c: char) -> Option<(u16, bool)> {
    let c = match c {
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        '\u{2013}' | '\u{2014}' => '-',
        '\u{a0}' => ' ',
        c => c,
    };
    // Each pair of strings is one row of keys, from its first key code.
    let rows: [(u16, &str, &str); 4] = [
        (2, "1234567890-=", "!@#$%^&*()_+"),
        (16, "qwertyuiop[]", "QWERTYUIOP{}"),
        (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
        (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
    ];
    for (first, plain, shifted) in rows {
        if let Some(i) = plain.chars().position(|k| k == c) {
            return Some((first + i as u16, false));
        }
        if let Some(i) = shifted.chars().position(|k| k == c) {
            return Some((first + i as u16, true));
        }
    }
    let code = match c {
        ' ' => 57,
        '\u{8}' => 14,
        '\t' => 15,
        '\n' => 28,
        '\u{1c}' => 105, // left
        '\u{1d}' => 106, // right
        '\u{1e}' => 103, // up
        '\u{1f}' => 108, // down
        '\u{7f}' => 111, // delete
        _ => return None,
    };
    Some((code, false))
}

/// A virtual keyboard for what is typed on the tablet. Assumes a US layout.
pub struct Keyboard {
    dev: Uinput,
}

impl Keyboard {
    pub fn create(name: &str) -> std::io::Result<Keyboard> {
        let dev = Uinput::open()?;
        ioctl_int(dev.fd(), UI_SET_EVBIT, EV_KEY as u32)?;
        // Every key from Esc to Delete, so it is recognised as a full keyboard.
        for k in 1..=111 {
            ioctl_int(dev.fd(), UI_SET_KEYBIT, k)?;
        }
        dev.create(name, 0x7ab3)?;
        Ok(Keyboard { dev })
    }

    /// Types the text; returns how many characters have no key here.
    pub fn type_text(&mut self, text: &str) -> std::io::Result<usize> {
        let mut skipped = 0;
        for c in text.chars() {
            let Some((code, shift)) = us_key(c) else {
                skipped += 1;
                continue;
            };
            for down in [true, false] {
                if shift && down {
                    self.dev.push(EV_KEY, KEY_LEFTSHIFT, 1);
                }
                self.dev.push(EV_KEY, code, down as i32);
                if shift && !down {
                    self.dev.push(EV_KEY, KEY_LEFTSHIFT, 0);
                }
                self.dev.flush()?;
            }
            std::thread::sleep(Duration::from_millis(1)); // don't flood the desktop
        }
        Ok(skipped)
    }
}

// ---------------------------------------------------------------- taps

/// Spots a plain tap (one finger, short, not moved) in the stream of touches.
#[derive(Default)]
pub struct Tap {
    down: Option<(u8, i64, i64, Instant)>,
    spoiled: bool,
}

impl Tap {
    /// True when these fingers complete a tap.
    pub fn update(&mut self, fingers: &[Finger]) -> bool {
        if fingers.is_empty() {
            let tap = !self.spoiled && self.down.is_some_and(|d| d.3.elapsed() < HOLD_FOR_RIGHT_CLICK);
            *self = Tap::default();
            return tap;
        }
        let f = fingers[0];
        let (id, x, y, _) = *self.down.get_or_insert((f.id, f.x as i64, f.y as i64, Instant::now()));
        let (dx, dy) = (f.x as i64 - x, f.y as i64 - y);
        if fingers.len() > 1 || f.id != id || dx * dx + dy * dy > DRAG_START * DRAG_START {
            self.spoiled = true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn us_keys() {
        assert_eq!(us_key('a'), Some((30, false)));
        assert_eq!(us_key('M'), Some((50, true)));
        assert_eq!(us_key('0'), Some((11, false)));
        assert_eq!(us_key('?'), Some((53, true)));
        assert_eq!(us_key('\\'), Some((43, false)));
        assert_eq!(us_key('\u{2019}'), Some((40, false)));
        assert_eq!(us_key('\u{8}'), Some((14, false)));
        assert_eq!(us_key('é'), None);
        assert!((' '..='~').all(|c| us_key(c).is_some()));
    }

    #[test]
    fn taps_but_not_drags_or_two_fingers() {
        let f = |id, x| Finger { id, x, y: 100 };
        let mut t = Tap::default();
        assert!(!t.update(&[f(0, 100)]));
        assert!(t.update(&[]));
        t.update(&[f(0, 100)]);
        t.update(&[f(0, 9000)]);
        assert!(!t.update(&[]));
        t.update(&[f(0, 100)]);
        t.update(&[f(0, 100), f(1, 200)]);
        assert!(!t.update(&[]));
    }
}

/// The two styles, behind one interface for the session code.
pub enum InputDevice {
    Touch(TouchScreen),
    Mouse(TouchMouse),
}

impl InputDevice {
    pub fn apply(&mut self, fingers: &[Finger]) -> std::io::Result<()> {
        match self {
            InputDevice::Touch(t) => t.apply(fingers),
            InputDevice::Mouse(m) => m.apply(fingers),
        }
    }
    /// Called often (every ~30 ms) so time-based gestures (hold = right click) work.
    pub fn tick(&mut self) -> std::io::Result<()> {
        match self {
            InputDevice::Touch(_) => Ok(()),
            InputDevice::Mouse(m) => m.tick(),
        }
    }
}

// ---------------------------------------------------------------- touchscreen

pub struct TouchScreen {
    dev: Uinput,
    /// What is in each slot right now: (android pointer id, x, y).
    slots: [Option<(u8, i32, i32)>; MAX_SLOTS],
    next_tracking_id: i32,
}

impl TouchScreen {
    pub fn create(name: &str, width_mm: u32, height_mm: u32) -> std::io::Result<TouchScreen> {
        let dev = Uinput::open()?;
        let fd = dev.fd();
        ioctl_int(fd, UI_SET_EVBIT, EV_KEY as u32)?;
        ioctl_int(fd, UI_SET_EVBIT, EV_ABS as u32)?;
        for k in [BTN_TOUCH, BTN_TOOL_FINGER, BTN_TOOL_DOUBLETAP, BTN_TOOL_TRIPLETAP] {
            ioctl_int(fd, UI_SET_KEYBIT, k as u32)?;
        }
        ioctl_int(fd, UI_SET_PROPBIT, INPUT_PROP_DIRECT)?;
        // Resolution is in units per mm; it lets libinput know the real size.
        let res_x = (AXIS_MAX / width_mm.max(1) as i32).max(1);
        let res_y = (AXIS_MAX / height_mm.max(1) as i32).max(1);
        dev.abs(ABS_X, AXIS_MAX, res_x)?;
        dev.abs(ABS_Y, AXIS_MAX, res_y)?;
        dev.abs(ABS_MT_SLOT, MAX_SLOTS as i32 - 1, 0)?;
        dev.abs(ABS_MT_TRACKING_ID, 65535, 0)?;
        dev.abs(ABS_MT_POSITION_X, AXIS_MAX, res_x)?;
        dev.abs(ABS_MT_POSITION_Y, AXIS_MAX, res_y)?;
        dev.create(name, 0x7ab1)?;
        Ok(TouchScreen { dev, slots: [None; MAX_SLOTS], next_tracking_id: 1 })
    }

    /// Bring the virtual screen in line with the tablet's current fingers.
    pub fn apply(&mut self, fingers: &[Finger]) -> std::io::Result<()> {
        let before = self.slots.iter().filter(|s| s.is_some()).count();

        // Fingers that lifted.
        for slot in 0..MAX_SLOTS {
            if let Some((id, _, _)) = self.slots[slot] {
                if !fingers.iter().any(|f| f.id == id) {
                    self.dev.push(EV_ABS, ABS_MT_SLOT, slot as i32);
                    self.dev.push(EV_ABS, ABS_MT_TRACKING_ID, -1);
                    self.slots[slot] = None;
                }
            }
        }
        // Fingers that moved or went down.
        for f in fingers {
            let (x, y) = (f.x as i32, f.y as i32);
            if let Some(slot) = self.slots.iter().position(|s| matches!(s, Some((id, _, _)) if *id == f.id)) {
                let (_, ox, oy) = self.slots[slot].unwrap();
                if ox != x || oy != y {
                    self.dev.push(EV_ABS, ABS_MT_SLOT, slot as i32);
                    if ox != x {
                        self.dev.push(EV_ABS, ABS_MT_POSITION_X, x);
                    }
                    if oy != y {
                        self.dev.push(EV_ABS, ABS_MT_POSITION_Y, y);
                    }
                    self.slots[slot] = Some((f.id, x, y));
                }
            } else if let Some(slot) = self.slots.iter().position(|s| s.is_none()) {
                let tid = self.next_tracking_id;
                self.next_tracking_id = if tid >= 65535 { 1 } else { tid + 1 };
                self.dev.push(EV_ABS, ABS_MT_SLOT, slot as i32);
                self.dev.push(EV_ABS, ABS_MT_TRACKING_ID, tid);
                self.dev.push(EV_ABS, ABS_MT_POSITION_X, x);
                self.dev.push(EV_ABS, ABS_MT_POSITION_Y, y);
                self.slots[slot] = Some((f.id, x, y));
            } // more than MAX_SLOTS fingers: ignore the extras
        }

        let after = self.slots.iter().filter(|s| s.is_some()).count();
        if after > 0 {
            // Single-touch axes follow the first finger, for older programs.
            let (_, x, y) = self.slots.iter().flatten().next().copied().unwrap();
            self.dev.push(EV_ABS, ABS_X, x);
            self.dev.push(EV_ABS, ABS_Y, y);
        }
        if (before > 0) != (after > 0) {
            self.dev.push(EV_KEY, BTN_TOUCH, (after > 0) as i32);
        }
        let tool = |n: usize| match n {
            0 => None,
            1 => Some(BTN_TOOL_FINGER),
            2 => Some(BTN_TOOL_DOUBLETAP),
            _ => Some(BTN_TOOL_TRIPLETAP),
        };
        if tool(before) != tool(after) {
            if let Some(t) = tool(before) {
                self.dev.push(EV_KEY, t, 0);
            }
            if let Some(t) = tool(after) {
                self.dev.push(EV_KEY, t, 1);
            }
        }
        self.dev.flush()
    }
}

impl Drop for TouchScreen {
    fn drop(&mut self) {
        let _ = self.apply(&[]); // lift every finger first
    }
}

// ---------------------------------------------------------------- mouse style

/// How far (in 0..65535 units, about 1% of the picture) a finger must move
/// before a touch counts as a drag instead of a tap.
const DRAG_START: i64 = 700;
/// Holding still this long without moving = right click.
const HOLD_FOR_RIGHT_CLICK: Duration = Duration::from_millis(550);
/// Screen pixels of two-finger movement per wheel "notch".
const PIXELS_PER_NOTCH: f64 = 60.0;

enum Gesture {
    Idle,
    /// One finger down, not yet a tap, drag or hold.
    Pending { id: u8, x: i32, y: i32, since: Instant },
    /// Left button held, pointer follows the finger.
    Dragging { id: u8 },
    /// Two-finger scroll; stays until every finger is lifted.
    Scrolling { cx: f64, cy: f64 },
    /// Right click already sent; wait for the finger to lift.
    Done,
}

pub struct TouchMouse {
    dev: Uinput,
    state: Gesture,
    /// Monitor size in pixels, to turn finger movement into wheel steps.
    screen_w: f64,
    screen_h: f64,
    wheel_acc_y: i32,
    wheel_acc_x: i32,
}

impl TouchMouse {
    pub fn create(name: &str, screen_w: u32, screen_h: u32) -> std::io::Result<TouchMouse> {
        let dev = Uinput::open()?;
        let fd = dev.fd();
        ioctl_int(fd, UI_SET_EVBIT, EV_KEY as u32)?;
        ioctl_int(fd, UI_SET_EVBIT, EV_REL as u32)?;
        ioctl_int(fd, UI_SET_EVBIT, EV_ABS as u32)?;
        for k in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
            ioctl_int(fd, UI_SET_KEYBIT, k as u32)?;
        }
        for r in [REL_WHEEL, REL_HWHEEL, REL_WHEEL_HI_RES, REL_HWHEEL_HI_RES] {
            ioctl_int(fd, UI_SET_RELBIT, r as u32)?;
        }
        // Same shape as a virtual machine's "USB tablet" pointer.
        dev.abs(ABS_X, AXIS_MAX, 0)?;
        dev.abs(ABS_Y, AXIS_MAX, 0)?;
        dev.create(name, 0x7ab2)?;
        Ok(TouchMouse {
            dev,
            state: Gesture::Idle,
            screen_w: screen_w.max(1) as f64,
            screen_h: screen_h.max(1) as f64,
            wheel_acc_y: 0,
            wheel_acc_x: 0,
        })
    }

    fn move_to(&mut self, x: i32, y: i32) {
        self.dev.push(EV_ABS, ABS_X, x);
        self.dev.push(EV_ABS, ABS_Y, y);
    }

    fn button(&mut self, code: u16, down: bool) {
        self.dev.push(EV_KEY, code, down as i32);
    }

    fn click(&mut self, code: u16) -> std::io::Result<()> {
        self.button(code, true);
        self.dev.flush()?;
        self.button(code, false);
        self.dev.flush()
    }

    fn centroid(fingers: &[Finger]) -> (f64, f64) {
        let n = fingers.len().max(1) as f64;
        let sx: f64 = fingers.iter().map(|f| f.x as f64).sum();
        let sy: f64 = fingers.iter().map(|f| f.y as f64).sum();
        (sx / n, sy / n)
    }

    /// Finger movement (0..65535 units) → hi-res wheel units (120 per notch).
    /// "Natural" direction: the page follows the finger, like on the tablet.
    fn scroll(&mut self, dx_units: f64, dy_units: f64) {
        let dy_px = dy_units / AXIS_MAX as f64 * self.screen_h;
        let dx_px = dx_units / AXIS_MAX as f64 * self.screen_w;
        let hy = (dy_px * 120.0 / PIXELS_PER_NOTCH).round() as i32; // finger down = scroll up
        let hx = (-dx_px * 120.0 / PIXELS_PER_NOTCH).round() as i32; // finger right = scroll left
        if hy != 0 {
            self.dev.push(EV_REL, REL_WHEEL_HI_RES, hy);
            self.wheel_acc_y += hy;
            let notches = self.wheel_acc_y / 120;
            if notches != 0 {
                self.dev.push(EV_REL, REL_WHEEL, notches);
                self.wheel_acc_y -= notches * 120;
            }
        }
        if hx != 0 {
            self.dev.push(EV_REL, REL_HWHEEL_HI_RES, hx);
            self.wheel_acc_x += hx;
            let notches = self.wheel_acc_x / 120;
            if notches != 0 {
                self.dev.push(EV_REL, REL_HWHEEL, notches);
                self.wheel_acc_x -= notches * 120;
            }
        }
    }

    pub fn apply(&mut self, fingers: &[Finger]) -> std::io::Result<()> {
        let state = std::mem::replace(&mut self.state, Gesture::Idle);
        self.state = match state {
            Gesture::Idle => match fingers.len() {
                0 => Gesture::Idle,
                1 => {
                    let f = fingers[0];
                    self.move_to(f.x as i32, f.y as i32);
                    Gesture::Pending { id: f.id, x: f.x as i32, y: f.y as i32, since: Instant::now() }
                }
                _ => {
                    let (cx, cy) = Self::centroid(fingers);
                    self.reset_wheel();
                    Gesture::Scrolling { cx, cy }
                }
            },
            Gesture::Pending { id, x, y, since } => {
                if fingers.len() >= 2 {
                    let (cx, cy) = Self::centroid(fingers);
                    self.reset_wheel();
                    Gesture::Scrolling { cx, cy }
                } else if let Some(f) = fingers.iter().find(|f| f.id == id) {
                    let (dx, dy) = (f.x as i64 - x as i64, f.y as i64 - y as i64);
                    if dx * dx + dy * dy > DRAG_START * DRAG_START {
                        // Press where the finger first landed, then follow it.
                        self.move_to(x, y);
                        self.button(BTN_LEFT, true);
                        self.dev.flush()?;
                        self.move_to(f.x as i32, f.y as i32);
                        Gesture::Dragging { id }
                    } else {
                        Gesture::Pending { id, x, y, since }
                    }
                } else {
                    // Lifted quickly without moving: a tap = left click.
                    self.move_to(x, y);
                    self.dev.flush()?;
                    self.click(BTN_LEFT)?;
                    Gesture::Idle
                }
            }
            Gesture::Dragging { id } => {
                if let Some(f) = fingers.iter().find(|f| f.id == id) {
                    self.move_to(f.x as i32, f.y as i32);
                    Gesture::Dragging { id }
                } else {
                    self.button(BTN_LEFT, false);
                    if fingers.is_empty() {
                        Gesture::Idle
                    } else {
                        Gesture::Done
                    }
                }
            }
            Gesture::Scrolling { cx, cy } => {
                if fingers.is_empty() {
                    Gesture::Idle
                } else if fingers.len() == 1 {
                    // One finger of two lifted: stop scrolling, wait for the other.
                    Gesture::Done
                } else {
                    let (nx, ny) = Self::centroid(fingers);
                    self.scroll(nx - cx, ny - cy);
                    Gesture::Scrolling { cx: nx, cy: ny }
                }
            }
            Gesture::Done => {
                if fingers.is_empty() {
                    Gesture::Idle
                } else {
                    Gesture::Done
                }
            }
        };
        self.dev.flush()
    }

    /// The monitor being shown changed size (scroll speed depends on it).
    pub fn set_screen(&mut self, w: u32, h: u32) {
        self.screen_w = w.max(1) as f64;
        self.screen_h = h.max(1) as f64;
    }

    fn reset_wheel(&mut self) {
        self.wheel_acc_x = 0;
        self.wheel_acc_y = 0;
    }

    pub fn tick(&mut self) -> std::io::Result<()> {
        if let Gesture::Pending { x, y, since, .. } = self.state {
            if since.elapsed() >= HOLD_FOR_RIGHT_CLICK {
                self.move_to(x, y);
                self.dev.flush()?;
                self.click(BTN_RIGHT)?;
                self.state = Gesture::Done;
            }
        }
        Ok(())
    }
}

impl Drop for TouchMouse {
    fn drop(&mut self) {
        if let Gesture::Dragging { .. } = self.state {
            self.button(BTN_LEFT, false);
            let _ = self.dev.flush();
        }
    }
}
