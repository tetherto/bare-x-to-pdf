mod chunks;
mod compile;
pub mod emit;
pub mod fonts;
mod images;
mod merge;
mod notes;
mod raster;
pub(crate) mod warm;
pub mod world;

use crate::error::Error;
use crate::model::Document;
use crate::Preview;
use fonts::FontSet;
use std::path::Path;
use typst::diag::SourceDiagnostic;
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;
use world::ConverterWorld;

#[derive(Clone, Copy)]
pub enum Output {
    Pdf,
    Image(Preview),
}

pub struct Render {
    document: Document,
    fonts: FontSet,
    output: Output,
    stage: Stage,
}

enum Stage {
    Emit,
    Layout(emit::Emitted),
    Export(PagedDocument),
    Chunked(chunks::ChunkedRender),
    Finished,
}

impl Render {
    pub fn new(mut document: Document, fonts_dir: &Path, output: Output) -> Result<Render, Error> {
        sanitize_pages(&mut document);
        let fonts = FontSet::load(fonts_dir)?;
        Ok(Render {
            document,
            fonts,
            output,
            stage: Stage::Emit,
        })
    }

    pub fn step(&mut self) -> Result<Option<Vec<u8>>, Error> {
        match std::mem::replace(&mut self.stage, Stage::Finished) {
            Stage::Emit => {
                self.stage = self.emit()?;
                Ok(None)
            }
            Stage::Layout(emitted) => {
                self.stage = Stage::Export(layout(emitted, self.fonts.clone())?);
                Ok(None)
            }
            Stage::Export(paged) => match self.output {
                Output::Pdf => self.export(&paged).map(Some),
                Output::Image(preview) => match paged.pages().get(preview.page) {
                    Some(found) => raster::draw(found, &preview).map(Some),
                    None => Err(missing_page(preview.page, paged.pages().len())),
                },
            },
            Stage::Chunked(mut chunked) => {
                let output = chunked.step(&self.document, &self.fonts, self.output)?;
                if output.is_none() {
                    self.stage = Stage::Chunked(chunked);
                }
                Ok(output)
            }
            Stage::Finished => Err(Error::new("the conversion has already finished")),
        }
    }

    fn emit(&self) -> Result<Stage, Error> {
        let mut emitted = emit::emit(&self.document, &self.fonts);

        if let Ok(path) = std::env::var("SIMPLE_CONVERTER_DUMP_TYPST") {
            let _ = std::fs::write(path, &emitted.source);
        }
        let loaded = std::env::var("SIMPLE_CONVERTER_LOAD_TYPST").ok();
        if let Some(path) = &loaded {
            emitted.source = std::fs::read_to_string(path).map_err(|e| Error::new(format!("cannot read typst source: {e}")))?;
            emitted.unshared_len = emitted.source.len();
        }
        crate::limits::check_layout_source(emitted.unshared_len.max(emitted.source.len()))?;

        if loaded.is_none() && !self.has_notes() && emitted.unshared_len > chunks::CHUNK_SOURCE_BYTES {
            let block_sizes = std::mem::take(&mut emitted.block_sizes);
            return Ok(Stage::Chunked(chunks::ChunkedRender::new(block_sizes, emitted.uses_total_pages)));
        }
        Ok(Stage::Layout(emitted))
    }

    fn export(&self, paged: &PagedDocument) -> Result<Vec<u8>, Error> {
        let doc = &self.document;
        let mut pdf = export(paged, &PdfOptions::default())?;
        if self.has_notes() && paged.pages().len() == doc.sections.len() {
            let pages: Vec<(f64, &[crate::model::PageNote])> =
                doc.sections.iter().map(|s| (s.page.height, s.notes.as_slice())).collect();
            pdf = notes::append_notes(pdf, &pages)?;
        }
        Ok(pdf)
    }

    fn has_notes(&self) -> bool {
        self.document.sections.iter().any(|s| !s.notes.is_empty())
    }
}

impl Drop for Render {
    fn drop(&mut self) {
        warm::settle();
        typst::comemo::evict(0);
    }
}

fn layout(emitted: emit::Emitted, fonts: FontSet) -> Result<PagedDocument, Error> {
    warm::settle();
    let mut world = ConverterWorld::new(emitted.source, fonts);
    for (path, data) in emitted.files {
        world.add_file(&path, data)?;
    }
    compile::compile(&world, world.main_source()).map_err(|errors| Error::new(format!("layout failed: {}", diagnostics(&errors))))
}

fn export(paged: &PagedDocument, options: &PdfOptions) -> Result<Vec<u8>, Error> {
    typst_pdf::pdf(paged, options).map_err(|errors| Error::new(format!("pdf export failed: {}", diagnostics(&errors))))
}

fn missing_page(page: usize, count: usize) -> Error {
    let pages = if count == 1 { "page" } else { "pages" };
    Error::new(format!("page {page} is out of range: the document has {count} {pages}, counted from 0"))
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
