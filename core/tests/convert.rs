use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(root().join("test/fixtures").join(name)).unwrap()
}

fn out_dir() -> PathBuf {
    let dir = std::env::var("SIMPLE_CONVERTER_TEST_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("simple-converter-tests"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn options() -> simple_converter_core::Options<'static> {
    use std::sync::OnceLock;
    static FONTS: OnceLock<PathBuf> = OnceLock::new();
    simple_converter_core::Options {
        fonts_dir: FONTS.get_or_init(|| root().join("fonts")),
    }
}

fn convert_docx(name: &str) -> Vec<u8> {
    let stem = name.trim_end_matches(".docx");
    std::env::set_var(
        "SIMPLE_CONVERTER_DUMP_TYPST",
        out_dir().join(format!("{stem}.typ")),
    );
    let pdf = simple_converter_core::convert(&fixture(name), "docx", "pdf", &options())
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    std::fs::write(out_dir().join(format!("{stem}.pdf")), &pdf).unwrap();
    pdf
}

#[test]
fn minimal_docx_to_pdf() {
    let pdf = convert_docx("minimal-table-unicode.docx");
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn arabic_docx_to_pdf() {
    let pdf = convert_docx("rtl-arabic.docx");
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn hebrew_docx_to_pdf() {
    let pdf = convert_docx("rtl-hebrew.docx");
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn styled_docx_to_pdf() {
    let pdf = convert_docx("sdk-sample.docx");
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn rejects_unknown_pair() {
    let err = simple_converter_core::convert(b"", "pdf", "pdf", &options()).unwrap_err();
    assert!(err.message().contains("not supported"));
}

#[test]
fn rejects_garbage_docx() {
    let err = simple_converter_core::convert(b"PK\x03\x04garbage", "docx", "pdf", &options()).unwrap_err();
    assert!(!err.message().is_empty());
}

#[test]
fn doc_debug_dump() {
    let bytes = std::fs::read(root().join("bench/corpus/mixednumberings.doc")).unwrap();
    let info = simple_converter_core::doc::debug(&bytes).unwrap();
    std::fs::write(out_dir().join("mixednumberings-doc.txt"), &info).unwrap();
    assert!(info.contains("pieces="));
}

fn big_markdown() -> Vec<u8> {
    (0..20000)
        .map(|i| format!("Paragraph {i} with enough words to fill a line of body text in the document.\n\n"))
        .collect::<String>()
        .into_bytes()
}

#[test]
fn a_job_can_move_between_threads() {
    fn assert_send<T: Send>() {}
    assert_send::<simple_converter_core::Job<'static>>();
}

#[test]
fn a_long_job_returns_after_every_chunk_and_matches_convert() {
    let input = big_markdown();
    let mut job = simple_converter_core::Job::new(&input[..], "md", "pdf", &options()).unwrap();
    let mut steps = 0;
    let pdf = loop {
        steps += 1;
        if let Some(pdf) = job.step().unwrap() {
            break pdf;
        }
    };
    assert!(steps > 5, "only {steps} steps");
    assert_eq!(pdf, simple_converter_core::convert(&input, "md", "pdf", &options()).unwrap());
    assert!(job.step().is_err());
}

#[test]
fn a_short_job_takes_a_step_per_stage() {
    let input = fixture("minimal-table-unicode.docx");
    let mut job = simple_converter_core::Job::new(input, "docx", "pdf", &options()).unwrap();
    assert!(job.step().unwrap().is_none());
    assert!(job.step().unwrap().is_none());
    assert!(job.step().unwrap().is_none());
    assert!(job.step().unwrap().unwrap().starts_with(b"%PDF-"));
}

#[test]
fn a_job_that_failed_stays_failed() {
    let mut job = simple_converter_core::Job::new(&b"PK\x03\x04garbage"[..], "docx", "pdf", &options()).unwrap();
    assert!(job.step().is_err());
    assert!(job.step().unwrap_err().message().contains("already finished"));
}

#[test]
fn an_unsupported_job_is_rejected_when_created() {
    assert!(simple_converter_core::Job::new(&b"%PDF"[..], "pdf", "pdf", &options()).is_err());
}

#[test]
fn the_job_api_steps_until_done_and_frees_midway() {
    use simple_converter_core::{sc_free, sc_job_create, sc_job_free, sc_job_step, Buffer, Job};
    use std::ffi::CString;

    let empty = || Buffer { data: std::ptr::null_mut(), len: 0 };
    let input = fixture("minimal-table-unicode.docx");
    let from = CString::new("docx").unwrap();
    let to = CString::new("pdf").unwrap();
    let fonts = CString::new(root().join("fonts").to_str().unwrap()).unwrap();
    let create = |job: &mut *mut Job<'static>, error: &mut Buffer| unsafe {
        sc_job_create(input.as_ptr(), input.len(), from.as_ptr(), to.as_ptr(), fonts.as_ptr(), job, error)
    };

    let mut job = std::ptr::null_mut();
    let (mut out, mut error) = (empty(), empty());
    assert_eq!(create(&mut job, &mut error), 0);
    let mut pending = 0;
    let status = loop {
        let status = unsafe { sc_job_step(job, &mut out, &mut error) };
        if status != 5 {
            break status;
        }
        pending += 1;
    };
    assert_eq!(status, 0);
    assert_eq!(pending, 3);
    assert!(unsafe { std::slice::from_raw_parts(out.data, out.len) }.starts_with(b"%PDF-"));
    unsafe {
        sc_free(&mut out);
        sc_job_free(job);
    }

    let mut job = std::ptr::null_mut();
    assert_eq!(create(&mut job, &mut error), 0);
    assert_eq!(unsafe { sc_job_step(job, &mut out, &mut error) }, 5);
    unsafe { sc_job_free(job) };
}
