mod chunks;
pub mod emit;
pub mod fonts;
mod images;
mod merge;
mod notes;
pub mod world;

use crate::cancel::Cancel;
use crate::error::Error;
use crate::model::Document;
use fonts::FontSet;
use std::path::Path;
use typst::diag::SourceDiagnostic;
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;
use world::ConverterWorld;

pub fn render_pdf(document: Document, fonts_dir: &Path, cancel: &Cancel) -> Result<Vec<u8>, Error> {
    let result = render(document, fonts_dir, cancel);
    typst::comemo::evict(0);
    result
}

fn render(mut document: Document, fonts_dir: &Path, cancel: &Cancel) -> Result<Vec<u8>, Error> {
    cancel.check()?;
    sanitize_pages(&mut document);
    let doc = &document;
    let fonts = FontSet::load(fonts_dir)?;
    let mut emitted = emit::emit(doc, &fonts);

    if let Ok(path) = std::env::var("SIMPLE_CONVERTER_DUMP_TYPST") {
        let _ = std::fs::write(path, &emitted.source);
    }
    let loaded = std::env::var("SIMPLE_CONVERTER_LOAD_TYPST").ok();
    if let Some(path) = &loaded {
        emitted.source = std::fs::read_to_string(path).map_err(|e| Error::new(format!("cannot read typst source: {e}")))?;
    }
    crate::limits::check_layout_source(emitted.source.len())?;
    cancel.check()?;

    let has_notes = doc.sections.iter().any(|s| !s.notes.is_empty());
    if loaded.is_none() && !has_notes && emitted.source.len() > chunks::CHUNK_SOURCE_BYTES {
        let block_sizes = std::mem::take(&mut emitted.block_sizes);
        let uses_total_pages = emitted.uses_total_pages;
        drop(emitted);
        return chunks::render(doc, &fonts, &block_sizes, uses_total_pages, cancel);
    }

    let paged = layout(emitted, fonts)?;
    cancel.check()?;
    let mut pdf = export(&paged, &PdfOptions::default())?;

    if has_notes && paged.pages().len() == doc.sections.len() {
        let pages: Vec<(f64, &[crate::model::PageNote])> =
            doc.sections.iter().map(|s| (s.page.height, s.notes.as_slice())).collect();
        pdf = notes::append_notes(pdf, &pages)?;
    }

    Ok(pdf)
}

fn layout(emitted: emit::Emitted, fonts: FontSet) -> Result<PagedDocument, Error> {
    let mut world = ConverterWorld::new(emitted.source, fonts);
    for (path, data) in emitted.files {
        world.add_file(&path, data)?;
    }
    typst::compile::<PagedDocument>(&world)
        .output
        .map_err(|errors| Error::new(format!("layout failed: {}", diagnostics(&errors))))
}

fn export(paged: &PagedDocument, options: &PdfOptions) -> Result<Vec<u8>, Error> {
    typst_pdf::pdf(paged, options).map_err(|errors| Error::new(format!("pdf export failed: {}", diagnostics(&errors))))
}

fn diagnostics(errors: &[SourceDiagnostic]) -> String {
    let mut messages: Vec<String> = Vec::new();
    for error in errors {
        let message = error.message.to_string();
        if !messages.contains(&message) {
            messages.push(message);
        }
        if messages.len() == 5 {
            break;
        }
    }
    messages.join("; ")
}

fn sanitize_pages(document: &mut Document) {
    for section in &mut document.sections {
        let page = &mut section.page;
        page.width = side(page.width);
        page.height = side(page.height);
        let margin = &mut page.margin;
        for value in [&mut margin.top, &mut margin.right, &mut margin.bottom, &mut margin.left, &mut margin.header, &mut margin.footer] {
            *value = crate::limits::finite(*value);
        }
        fit_margins(&mut margin.left, &mut margin.right, page.width);
        fit_margins(&mut margin.top, &mut margin.bottom, page.height);
    }
}

fn side(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(crate::limits::MIN_PAGE_SIDE, crate::limits::MAX_PAGE_SIDE)
    } else {
        crate::limits::MIN_PAGE_SIDE
    }
}

fn fit_margins(start: &mut f64, end: &mut f64, size: f64) {
    let available = size - crate::limits::MIN_PAGE_SIDE / 2.0;
    let used = start.abs() + end.abs();
    if used > available && used > 0.0 {
        let scale = available / used;
        *start *= scale;
        *end *= scale;
    }
}
