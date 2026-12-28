use simple_converter_core::{preview, Job, Options, Preview, PreviewFormat};
use std::path::{Path, PathBuf};

const FIRST: Preview = Preview { page: 0, scale: 1.0, format: PreviewFormat::Png };

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(root().join("test/fixtures").join(name)).unwrap()
}

fn options() -> Options<'static> {
    use std::sync::OnceLock;
    static FONTS: OnceLock<PathBuf> = OnceLock::new();
    Options {
        fonts_dir: FONTS.get_or_init(|| root().join("fonts")),
    }
}

fn long_markdown() -> Vec<u8> {
    let mut text = String::new();
    for i in 0..20000 {
        text.push_str(&format!("Paragraph {i} with enough words to fill a line of body text in the document.\n\n"));
    }
    text.into_bytes()
}

struct Image {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl Image {
    fn decode(png: &[u8]) -> Image {
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut rgb).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        rgb.truncate(info.buffer_size());
        Image {
            width: info.width,
            height: info.height,
            rgb,
        }
    }

    fn ink(&self) -> usize {
        self.rgb.chunks_exact(3).filter(|pixel| pixel.iter().all(|channel| *channel < 128)).count()
    }
}

fn steps(mut job: Job) -> (usize, Vec<u8>) {
    let mut count = 0;
    loop {
        count += 1;
        if let Some(output) = job.step().unwrap() {
            return (count, output);
        }
    }
}

#[test]
fn the_first_page_is_drawn_at_72_pixels_per_inch() {
    let image = Image::decode(&preview(&fixture("sdk-sample.docx"), "docx", &FIRST, &options()).unwrap());
    assert_eq!((image.width, image.height), (612, 792));
    assert!(image.ink() > 1000, "only {} dark pixels", image.ink());
    assert_eq!(&image.rgb[..3], [255, 255, 255]);
}

#[test]
fn scale_multiplies_the_pixel_size() {
    let double = Preview { page: 0, scale: 2.0, format: PreviewFormat::Png };
    let image = Image::decode(&preview(&fixture("sdk-sample.docx"), "docx", &double, &options()).unwrap());
    assert_eq!((image.width, image.height), (1224, 1584));

    let third = Preview { page: 0, scale: 1.0 / 3.0, format: PreviewFormat::Png };
    let image = Image::decode(&preview(&fixture("sdk-sample.docx"), "docx", &third, &options()).unwrap());
    assert_eq!((image.width, image.height), (204, 264));
}

#[test]
fn raw_pixels_match_the_png() {
    let input = fixture("sdk-sample.docx");
    let image = Image::decode(&preview(&input, "docx", &FIRST, &options()).unwrap());
    let raw = preview(&input, "docx", &Preview { page: 0, scale: 1.0, format: PreviewFormat::Rgba }, &options()).unwrap();
    let (pixels, size) = raw.split_at(raw.len() - 8);
    assert_eq!(size, [612u32.to_le_bytes(), 792u32.to_le_bytes()].concat());
    assert_eq!(pixels.len(), 612 * 792 * 4);
    assert!(pixels.chunks_exact(4).all(|pixel| pixel[3] == 255));
    let rgb: Vec<u8> = pixels.chunks_exact(4).flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
    assert_eq!(rgb, image.rgb);

    let small = preview(&corpus("lo-framebackgrounds.odt"), "odt", &Preview { page: 0, scale: 0.1, format: PreviewFormat::Rgba }, &options()).unwrap();
    assert_eq!(small.len(), 60 * 84 * 4 + 8);
    assert_eq!(small[small.len() - 8..], [60u32.to_le_bytes(), 84u32.to_le_bytes()].concat());
}

#[test]
fn any_page_can_be_asked_for() {
    let input = fixture("chunked-no-cut.docx");
    let first = preview(&input, "docx", &FIRST, &options()).unwrap();
    let last = preview(&input, "docx", &Preview { page: 35, scale: 1.0, format: PreviewFormat::Png }, &options()).unwrap();
    assert_ne!(first, last);
    assert!(Image::decode(&last).ink() > 0);

    let error = preview(&input, "docx", &Preview { page: 36, scale: 1.0, format: PreviewFormat::Png }, &options()).unwrap_err();
    assert_eq!(error.message(), "page 36 is out of range: the document has 36 pages, counted from 0");
    assert!(!error.is_limit());
}

#[test]
fn a_long_document_stops_at_the_chunk_that_holds_the_page() {
    let input = long_markdown();
    let (all, _) = steps(Job::new(&input[..], "md", "pdf", &options()).unwrap());
    let (early, first) = steps(Job::preview(&input[..], "md", &FIRST, &options()).unwrap());
    assert!(all > 5, "only {all} steps");
    assert_eq!(early, 3);
    assert!(Image::decode(&first).ink() > 1000);

    let (late, page) = steps(Job::preview(&input[..], "md", &Preview { page: 400, scale: 1.0, format: PreviewFormat::Png }, &options()).unwrap());
    assert!(late > early && late < all, "{late} steps of {all}");
    assert_ne!(page, first);
    assert!(Image::decode(&page).ink() > 1000);

    let mut job = Job::preview(&input[..], "md", &Preview { page: 100_000, scale: 1.0, format: PreviewFormat::Png }, &options()).unwrap();
    let error = loop {
        match job.step() {
            Ok(None) => continue,
            Ok(Some(_)) => panic!("page 100000 was drawn"),
            Err(error) => break error,
        }
    };
    assert!(error.message().starts_with("page 100000 is out of range: the document has "), "{}", error.message());
}

#[test]
fn an_image_past_the_pixel_limit_is_refused() {
    let huge = Preview { page: 0, scale: 20.0, format: PreviewFormat::Png };
    let error = preview(&fixture("sdk-sample.docx"), "docx", &huge, &options()).unwrap_err();
    assert!(error.is_limit());
    assert!(error.message().contains("12240 by 15840 pixels"), "{}", error.message());
}

#[test]
fn a_scale_that_is_not_positive_is_refused() {
    for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let error = Job::preview(&b"# Title"[..], "md", &Preview { page: 0, scale, format: PreviewFormat::Png }, &options()).err().unwrap();
        assert_eq!(error.message(), "scale must be a positive number");
    }
}

#[test]
fn a_format_that_cannot_be_read_is_refused() {
    let error = Job::preview(&b"%PDF"[..], "pdf", &FIRST, &options()).err().unwrap();
    assert_eq!(error.message(), "conversion from pdf to png is not supported");
}

fn hostile(name: &str) -> Vec<u8> {
    fixture(&format!("hostile/{name}"))
}

fn corpus(name: &str) -> Vec<u8> {
    std::fs::read(root().join("bench/corpus").join(name)).unwrap()
}

#[test]
fn a_tiled_fill_survives_a_scale_that_rounds_its_tile_to_nothing() {
    let input = corpus("lo-framebackgrounds.odt");
    let full = Image::decode(&preview(&input, "odt", &FIRST, &options()).unwrap());
    assert_eq!((full.width, full.height), (595, 842));
    for (scale, size) in [(0.15, (89, 126)), (0.1, (60, 84)), (0.05, (30, 42))] {
        let image = Image::decode(&preview(&input, "odt", &Preview { page: 0, scale, format: PreviewFormat::Png }, &options()).unwrap());
        assert_eq!((image.width, image.height), size, "scale {scale}");
        assert!(image.rgb.chunks_exact(3).any(|pixel| pixel != [255, 255, 255]), "scale {scale} is blank");
    }

    let tiny = hostile("hatch-distance-tiny.fodt");
    let image = Image::decode(&preview(&tiny, "fodt", &Preview { page: 0, scale: 0.1, format: PreviewFormat::Png }, &options()).unwrap());
    assert_eq!((image.width, image.height), (61, 79));
}

#[test]
fn fills_and_pictures_larger_than_the_pixel_limit_are_refused() {
    for name in ["picture-stretched-huge.fodt", "gradient-frame-huge.fodt", "hatch-distance-huge.fodt"] {
        let error = preview(&hostile(name), "fodt", &FIRST, &options()).unwrap_err();
        assert!(error.is_limit(), "{name}: {}", error.message());
        assert!(error.message().starts_with("the page with its pictures and fills takes "), "{name}: {}", error.message());
        assert!(error.message().ends_with("use a smaller scale"), "{name}: {}", error.message());
    }
    let many = preview(&hostile("pictures-stretched-many.fodp"), "fodp", &FIRST, &options()).unwrap_err();
    assert!(many.is_limit(), "{}", many.message());
    assert!(many.message().contains("251 megapixels"), "{}", many.message());
    assert!(preview(&hostile("pictures-stretched-many.fodp"), "fodp", &Preview { page: 0, scale: 0.1, format: PreviewFormat::Png }, &options()).is_ok());

    for (name, scale) in [("picture-stretched-huge.fodt", 0.1), ("gradient-frame-huge.fodt", 0.1), ("hatch-distance-huge.fodt", 0.01)] {
        let image = Image::decode(&preview(&hostile(name), "fodt", &Preview { page: 0, scale, format: PreviewFormat::Png }, &options()).unwrap());
        assert_eq!(image.width, (612.0 * scale).round() as u32, "{name}");
    }
}
