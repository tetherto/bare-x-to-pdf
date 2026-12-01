pub mod cancel;
pub mod doc;
pub mod docx;
pub mod error;
pub mod limits;
pub mod markdown;
pub mod model;
pub mod odf_chart;
pub mod odt;
pub mod pptx;
pub mod typst_backend;
pub mod xlsx;
pub mod xml;

use cancel::Cancel;
use error::Error;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;

pub struct Options<'a> {
    pub fonts_dir: &'a Path,
    pub cancel: Option<&'a Cancel>,
}

pub fn convert(input: &[u8], from: &str, to: &str, options: &Options) -> Result<Vec<u8>, Error> {
    let compound = input.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]).then(|| compound_kind(input)).flatten();
    let from = match from {
        "doc" | "dot" if input.starts_with(b"PK") => "docx",
        "xls" | "xlt" if input.starts_with(b"PK") => "xlsx",
        "doc" | "dot" | "docx" | "docm" | "dotx" | "dotm" if compound == Some("xls") => "xls",
        "xls" | "xlt" | "xlsx" | "xlsm" | "xltx" | "xltm" if compound == Some("doc") => "doc",
        "docx" | "docm" | "dotx" | "dotm" if input.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) => "doc",
        "odt" | "ott" if input.starts_with(b"<") || input.starts_with(&[0xEF, 0xBB, 0xBF]) => "fodt",
        other => other,
    };
    let cancel = options.cancel.unwrap_or(&cancel::NEVER);
    cancel.check()?;
    let document = match (from, to) {
        ("docx" | "docm" | "dotx" | "dotm", "pdf") => docx::read(input)?,
        ("doc" | "dot", "pdf") => doc::read(input)?,
        ("odt" | "ott" | "fodt", "pdf") => odt::read(input)?,
        ("xlsx" | "xlsm" | "xltx" | "xltm", "pdf") => xlsx::read(input)?,
        ("odp" | "otp" | "fodp", "pdf") => odt::read_odp(input)?,
        ("ods" | "ots" | "fods", "pdf") => xlsx::read_ods(input)?,
        ("xls" | "xlt", "pdf") => xlsx::read_xls(input)?,
        ("md" | "markdown", "pdf") => markdown::read(input)?,
        ("pptx", "pdf") => pptx::read(input)?,
        _ => return Err(Error::new(format!("conversion from {from} to {to} is not supported"))),
    };
    typst_backend::render_pdf(document, options.fonts_dir, cancel)
}

fn compound_kind(input: &[u8]) -> Option<&'static str> {
    let file = cfb::CompoundFile::open(std::io::Cursor::new(input)).ok()?;
    if file.exists("/WordDocument") {
        Some("doc")
    } else if file.exists("/Workbook") || file.exists("/Book") {
        Some("xls")
    } else {
        None
    }
}

#[repr(C)]
pub struct Buffer {
    pub data: *mut u8,
    pub len: usize,
}

impl Buffer {
    fn from_vec(bytes: Vec<u8>) -> Buffer {
        let boxed = bytes.into_boxed_slice();
        let len = boxed.len();
        let data = Box::into_raw(boxed) as *mut u8;
        Buffer { data, len }
    }

    fn empty() -> Buffer {
        Buffer {
            data: std::ptr::null_mut(),
            len: 0,
        }
    }
}

unsafe fn c_string(ptr: *const c_char, name: &str) -> Result<String, Error> {
    if ptr.is_null() {
        return Err(Error::new(format!("{name} must not be null")));
    }
    CStr::from_ptr(ptr)
        .to_str()
        .map(str::to_owned)
        .map_err(|_| Error::new(format!("{name} must be valid UTF-8")))
}

#[no_mangle]
pub unsafe extern "C" fn sc_convert(
    input: *const u8,
    input_len: usize,
    from: *const c_char,
    to: *const c_char,
    fonts_dir: *const c_char,
    cancel: *const Cancel,
    out: *mut Buffer,
    error: *mut Buffer,
) -> i32 {
    if out.is_null() || error.is_null() {
        return 3;
    }
    *out = Buffer::empty();
    *error = Buffer::empty();

    static QUIET_PANICS: std::sync::Once = std::sync::Once::new();
    QUIET_PANICS.call_once(|| panic::set_hook(Box::new(|_| {})));

    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        let input: &[u8] = if input.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(input, input_len)
        };
        let from = c_string(from, "from")?;
        let to = c_string(to, "to")?;
        let fonts_dir = c_string(fonts_dir, "fontsDir")?;
        let options = Options {
            fonts_dir: Path::new(&fonts_dir),
            cancel: cancel.as_ref(),
        };
        convert(input, &from, &to, &options)
    }));

    match result {
        Ok(Ok(bytes)) => {
            *out = Buffer::from_vec(bytes);
            0
        }
        Ok(Err(e)) => {
            *error = Buffer::from_vec(e.message().as_bytes().to_vec());
            if e.is_cancelled() {
                5
            } else if e.is_limit() {
                4
            } else {
                1
            }
        }
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_string());
            *error = Buffer::from_vec(format!("internal error: {message}").into_bytes());
            2
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn sc_free(buffer: *mut Buffer) {
    if buffer.is_null() {
        return;
    }
    let b = &mut *buffer;
    if !b.data.is_null() {
        drop(Box::from_raw(std::slice::from_raw_parts_mut(b.data, b.len)));
    }
    b.data = std::ptr::null_mut();
    b.len = 0;
}

#[no_mangle]
pub extern "C" fn sc_cancel_create() -> *const Cancel {
    Arc::into_raw(Arc::new(Cancel::new()))
}

#[no_mangle]
pub unsafe extern "C" fn sc_cancel_retain(cancel: *const Cancel) {
    if !cancel.is_null() {
        Arc::increment_strong_count(cancel);
    }
}

#[no_mangle]
pub unsafe extern "C" fn sc_cancel_release(cancel: *const Cancel) {
    if !cancel.is_null() {
        Arc::decrement_strong_count(cancel);
    }
}

#[no_mangle]
pub unsafe extern "C" fn sc_cancel_request(cancel: *const Cancel) {
    if let Some(cancel) = cancel.as_ref() {
        cancel.request();
    }
}
