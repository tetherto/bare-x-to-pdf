pub mod doc;
pub mod docx;
pub mod error;
pub mod limits;
pub mod markdown;
pub mod model;
pub mod odf_chart;
pub mod odt;
#[cfg(all(target_family = "wasm", not(target_feature = "atomics")))]
mod pool;
pub mod pptx;
pub mod typst_backend;
pub mod xlsx;
pub mod xml;

use error::Error;
use model::Document;
use std::borrow::Cow;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use typst_backend::Render;

#[cfg(all(target_family = "wasm", not(target_feature = "atomics")))]
#[global_allocator]
static ALLOCATOR: pool::Pool = pool::Pool::new();

pub struct Options<'a> {
    pub fonts_dir: &'a Path,
}

pub fn convert(input: &[u8], from: &str, to: &str, options: &Options) -> Result<Vec<u8>, Error> {
    let mut job = Job::new(input, from, to, options)?;
    loop {
        if let Some(pdf) = job.step()? {
            return Ok(pdf);
        }
    }
}

pub struct Job<'a> {
    stage: Stage<'a>,
}

enum Stage<'a> {
    Read {
        input: Cow<'a, [u8]>,
        reader: Reader,
        compound: bool,
        fonts_dir: PathBuf,
    },
    Render(Render),
    Finished,
}

impl<'a> Job<'a> {
    pub fn new(input: impl Into<Cow<'a, [u8]>>, from: &str, to: &str, options: &Options) -> Result<Job<'a>, Error> {
        let input = input.into();
        let (reader, compound) = Reader::for_input(&input, from, to)?;
        Ok(Job {
            stage: Stage::Read {
                input,
                reader,
                compound,
                fonts_dir: options.fonts_dir.to_path_buf(),
            },
        })
    }

    pub fn step(&mut self) -> Result<Option<Vec<u8>>, Error> {
        match std::mem::replace(&mut self.stage, Stage::Finished) {
            Stage::Read {
                input,
                reader,
                compound,
                fonts_dir,
            } => {
                typst_backend::warm::first_conversion(&fonts_dir);
                let reader = if compound { reader.for_compound(&input) } else { reader };
                let document = reader.read(&input)?;
                drop(input);
                self.stage = Stage::Render(Render::new(document, &fonts_dir)?);
                Ok(None)
            }
            Stage::Render(mut render) => {
                let pdf = render.step()?;
                if pdf.is_none() {
                    self.stage = Stage::Render(render);
                }
                Ok(pdf)
            }
            Stage::Finished => Err(Error::new("the conversion has already finished")),
        }
    }
}

#[derive(Clone, Copy)]
enum Reader {
    Docx,
    Doc,
    Odt,
    Xlsx,
    Odp,
    Ods,
    Xls,
    Markdown,
    Pptx,
}

impl Reader {
    fn for_input(input: &[u8], from: &str, to: &str) -> Result<(Reader, bool), Error> {
        let compound = input.starts_with(&COMPOUND_MAGIC);
        if let Some(reader) = Reader::named(declared(input, from, None), to) {
            return Ok((reader, compound && matches!(reader, Reader::Doc | Reader::Xls | Reader::Xlsx)));
        }
        let from = declared(input, from, compound.then(|| compound_kind(input)).flatten());
        Err(Error::new(format!("conversion from {from} to {to} is not supported")))
    }

    fn named(from: &str, to: &str) -> Option<Reader> {
        match (from, to) {
            ("docx" | "docm" | "dotx" | "dotm", "pdf") => Some(Reader::Docx),
            ("doc" | "dot", "pdf") => Some(Reader::Doc),
            ("odt" | "ott" | "fodt", "pdf") => Some(Reader::Odt),
            ("xlsx" | "xlsm" | "xltx" | "xltm", "pdf") => Some(Reader::Xlsx),
            ("odp" | "otp" | "fodp", "pdf") => Some(Reader::Odp),
            ("ods" | "ots" | "fods", "pdf") => Some(Reader::Ods),
            ("xls" | "xlt", "pdf") => Some(Reader::Xls),
            ("md" | "markdown", "pdf") => Some(Reader::Markdown),
            ("pptx", "pdf") => Some(Reader::Pptx),
            _ => None,
        }
    }

    fn for_compound(self, input: &[u8]) -> Reader {
        match (self, compound_kind(input)) {
            (Reader::Doc, Some("xls")) => Reader::Xls,
            (Reader::Xls | Reader::Xlsx, Some("doc")) => Reader::Doc,
            (reader, _) => reader,
        }
    }

    fn read(self, input: &[u8]) -> Result<Document, Error> {
        match self {
            Reader::Docx => docx::read(input),
            Reader::Doc => doc::read(input),
            Reader::Odt => odt::read(input),
            Reader::Xlsx => xlsx::read(input),
            Reader::Odp => odt::read_odp(input),
            Reader::Ods => xlsx::read_ods(input),
            Reader::Xls => xlsx::read_xls(input),
            Reader::Markdown => markdown::read(input),
            Reader::Pptx => pptx::read(input),
        }
    }
}

const COMPOUND_MAGIC: [u8; 4] = [0xD0, 0xCF, 0x11, 0xE0];

fn declared<'f>(input: &[u8], from: &'f str, compound: Option<&str>) -> &'f str {
    match from {
        "doc" | "dot" if input.starts_with(b"PK") => "docx",
        "xls" | "xlt" if input.starts_with(b"PK") => "xlsx",
        "doc" | "dot" | "docx" | "docm" | "dotx" | "dotm" if compound == Some("xls") => "xls",
        "xls" | "xlt" | "xlsx" | "xlsm" | "xltx" | "xltm" if compound == Some("doc") => "doc",
        "docx" | "docm" | "dotx" | "dotm" if input.starts_with(&COMPOUND_MAGIC) => "doc",
        "odt" | "ott" if input.starts_with(b"<") || input.starts_with(&[0xEF, 0xBB, 0xBF]) => "fodt",
        other => other,
    }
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

const STATUS_OK: i32 = 0;
const STATUS_ERROR: i32 = 1;
const STATUS_PANIC: i32 = 2;
const STATUS_INVALID: i32 = 3;
const STATUS_LIMIT: i32 = 4;
const STATUS_PENDING: i32 = 5;

unsafe fn guarded<T>(error: *mut Buffer, run: impl FnOnce() -> Result<T, Error>) -> Result<T, i32> {
    static QUIET_PANICS: std::sync::Once = std::sync::Once::new();
    QUIET_PANICS.call_once(|| panic::set_hook(Box::new(|_| {})));

    match panic::catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(e)) => {
            *error = Buffer::from_vec(e.message().as_bytes().to_vec());
            Err(if e.is_limit() { STATUS_LIMIT } else { STATUS_ERROR })
        }
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_string());
            *error = Buffer::from_vec(format!("internal error: {message}").into_bytes());
            Err(STATUS_PANIC)
        }
    }
}

struct Arguments<'a> {
    input: &'a [u8],
    from: String,
    to: String,
    fonts_dir: PathBuf,
}

impl Arguments<'_> {
    unsafe fn read(input: *const u8, input_len: usize, from: *const c_char, to: *const c_char, fonts_dir: *const c_char) -> Result<Self, Error> {
        Ok(Arguments {
            input: if input.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(input, input_len)
            },
            from: c_string(from, "from")?,
            to: c_string(to, "to")?,
            fonts_dir: PathBuf::from(c_string(fonts_dir, "fontsDir")?),
        })
    }

    fn options(&self) -> Options<'_> {
        Options {
            fonts_dir: &self.fonts_dir,
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn sc_convert(
    input: *const u8,
    input_len: usize,
    from: *const c_char,
    to: *const c_char,
    fonts_dir: *const c_char,
    out: *mut Buffer,
    error: *mut Buffer,
) -> i32 {
    if out.is_null() || error.is_null() {
        return STATUS_INVALID;
    }
    *out = Buffer::empty();
    *error = Buffer::empty();

    let result = guarded(error, || {
        let args = Arguments::read(input, input_len, from, to, fonts_dir)?;
        convert(args.input, &args.from, &args.to, &args.options())
    });

    match result {
        Ok(bytes) => {
            *out = Buffer::from_vec(bytes);
            STATUS_OK
        }
        Err(status) => status,
    }
}

#[no_mangle]
pub unsafe extern "C" fn sc_job_create(
    input: *const u8,
    input_len: usize,
    from: *const c_char,
    to: *const c_char,
    fonts_dir: *const c_char,
    job: *mut *mut Job<'static>,
    error: *mut Buffer,
) -> i32 {
    if job.is_null() || error.is_null() {
        return STATUS_INVALID;
    }
    *job = std::ptr::null_mut();
    *error = Buffer::empty();

    let result = guarded(error, || {
        let args = Arguments::read(input, input_len, from, to, fonts_dir)?;
        Job::new(args.input.to_vec(), &args.from, &args.to, &args.options())
    });
    match result {
        Ok(created) => {
            *job = Box::into_raw(Box::new(created));
            STATUS_OK
        }
        Err(status) => status,
    }
}

#[no_mangle]
pub unsafe extern "C" fn sc_job_step(job: *mut Job<'static>, out: *mut Buffer, error: *mut Buffer) -> i32 {
    if job.is_null() || out.is_null() || error.is_null() {
        return STATUS_INVALID;
    }
    *out = Buffer::empty();
    *error = Buffer::empty();

    match guarded(error, || (*job).step()) {
        Ok(Some(bytes)) => {
            *out = Buffer::from_vec(bytes);
            STATUS_OK
        }
        Ok(None) => STATUS_PENDING,
        Err(status) => status,
    }
}

#[no_mangle]
pub unsafe extern "C" fn sc_job_free(job: *mut Job<'static>) {
    if !job.is_null() {
        drop(Box::from_raw(job));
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
