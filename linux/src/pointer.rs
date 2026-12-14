//! Is the mouse pointer an I-beam? That is how the desktop says "text can be
//! typed here", and every toolkit does it, so it works without accessibility
//! services. Read-only: nothing on screen is changed.
//!
//! libX11, libXfixes and libXcursor are loaded when needed; without them the
//! tablet's keyboard can still be opened by hand.

use std::ffi::{c_char, c_int, c_short, c_ulong, c_ushort, c_void, CStr};

/// Names cursor themes use for the I-beam.
const NAMES: [&[u8]; 4] = [b"text\0", b"xterm\0", b"ibeam\0", b"vertical-text\0"];

#[repr(C)]
struct FixesImage {
    x: c_short,
    y: c_short,
    width: c_ushort,
    height: c_ushort,
    xhot: c_ushort,
    yhot: c_ushort,
    serial: c_ulong,
    pixels: *const c_ulong,
    atom: c_ulong,
    name: *const c_char,
}

#[repr(C)]
struct XcursorImage {
    version: u32,
    size: u32,
    width: u32,
    height: u32,
    xhot: u32,
    yhot: u32,
    delay: u32,
    pixels: *const u32,
}

type OpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type CloseDisplay = unsafe extern "C" fn(*mut c_void) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void) -> c_int;
type GetImage = unsafe extern "C" fn(*mut c_void) -> *mut FixesImage;
type DefaultSize = unsafe extern "C" fn(*mut c_void) -> c_int;
type GetTheme = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type LoadImage = unsafe extern "C" fn(*const c_char, *const c_char, c_int) -> *mut XcursorImage;
type DestroyImage = unsafe extern "C" fn(*mut XcursorImage);

/// Width, height, hot spot and pixels: enough to recognise a cursor.
#[derive(PartialEq)]
struct Shape(u32, u32, u32, u32, Vec<u32>);

pub struct Watch {
    display: *mut c_void,
    get_image: GetImage,
    free: Free,
    close: CloseDisplay,
    /// The theme's I-beams, for pointers that carry no name.
    beams: Vec<Shape>,
}

/// A function from a library. `T` must be that function's pointer type.
unsafe fn load<T: Copy>(library: &str, name: &str) -> Result<T, String> {
    let lib = std::ffi::CString::new(library).map_err(|e| e.to_string())?;
    let sym = std::ffi::CString::new(name).map_err(|e| e.to_string())?;
    let handle = libc::dlopen(lib.as_ptr(), libc::RTLD_NOW);
    if handle.is_null() {
        return Err(format!("{library} is not installed"));
    }
    let found = libc::dlsym(handle, sym.as_ptr());
    if found.is_null() {
        return Err(format!("{library} has no {name}"));
    }
    Ok(std::mem::transmute_copy::<*mut c_void, T>(&found))
}

impl Watch {
    pub fn open() -> Result<Watch, String> {
        // SAFETY: each type above matches the C declaration of that function.
        unsafe {
            let open: OpenDisplay = load("libX11.so.6", "XOpenDisplay")?;
            let close: CloseDisplay = load("libX11.so.6", "XCloseDisplay")?;
            let free: Free = load("libX11.so.6", "XFree")?;
            let get_image: GetImage = load("libXfixes.so.3", "XFixesGetCursorImage")?;
            let display = open(std::ptr::null());
            if display.is_null() {
                return Err("cannot connect to the X display".into());
            }
            let mut watch = Watch { display, get_image, free, close, beams: Vec::new() };
            watch.beams = theme_beams(display).unwrap_or_default();
            Ok(watch)
        }
    }

    /// Whether the pointer is an I-beam right now, and its name (for the log).
    pub fn text_pointer(&mut self) -> (bool, String) {
        // SAFETY: the display is open; the image is one allocation, freed here.
        unsafe {
            let image = (self.get_image)(self.display);
            if image.is_null() {
                return (false, String::new());
            }
            let i = &*image;
            let name = if i.name.is_null() { String::new() } else { CStr::from_ptr(i.name).to_string_lossy().into_owned() };
            let pixels = std::slice::from_raw_parts(i.pixels, i.width as usize * i.height as usize);
            let shape = Shape(
                i.width.into(),
                i.height.into(),
                i.xhot.into(),
                i.yhot.into(),
                pixels.iter().map(|p| *p as u32).collect(),
            );
            (self.free)(image.cast());
            let named = NAMES.iter().any(|n| &n[..n.len() - 1] == name.as_bytes());
            (named || self.beams.contains(&shape), name)
        }
    }
}

unsafe fn theme_beams(display: *mut c_void) -> Result<Vec<Shape>, String> {
    let size: DefaultSize = load("libXcursor.so.1", "XcursorGetDefaultSize")?;
    let theme: GetTheme = load("libXcursor.so.1", "XcursorGetTheme")?;
    let image: LoadImage = load("libXcursor.so.1", "XcursorLibraryLoadImage")?;
    let destroy: DestroyImage = load("libXcursor.so.1", "XcursorImageDestroy")?;
    let (theme, size) = (theme(display), size(display));
    let mut beams = Vec::new();
    for name in NAMES {
        let found = image(name.as_ptr().cast(), theme, size);
        if let Some(i) = found.as_ref() {
            let pixels = std::slice::from_raw_parts(i.pixels, i.width as usize * i.height as usize);
            beams.push(Shape(i.width, i.height, i.xhot, i.yhot, pixels.to_vec()));
            destroy(found);
        }
    }
    Ok(beams)
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: opened by us, closed once.
        unsafe { (self.close)(self.display) };
    }
}
