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
        cancel: None,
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

#[test]
fn a_cancelled_conversion_returns_a_cancelled_error() {
    let cancel = simple_converter_core::cancel::Cancel::new();
    cancel.request();
    let options = simple_converter_core::Options {
        cancel: Some(&cancel),
        ..options()
    };
    let error = simple_converter_core::convert(&fixture("minimal-table-unicode.docx"), "docx", "pdf", &options).unwrap_err();
    assert!(error.is_cancelled());
    assert!(!error.is_limit());
}
