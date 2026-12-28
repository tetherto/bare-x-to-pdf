use super::emit::{self, Chunk};
use super::fonts::FontSet;
use super::{export, layout, merge, missing_page, raster, Output};
use crate::error::Error;
use crate::model::Document;
use std::num::NonZeroUsize;
use std::ops::Range;
use typst::foundations::{Label, NativeElement, Selector, Value};
use typst::introspection::{Introspector, MetadataElem};
use typst::layout::PageRanges;
use typst::model::FootnoteElem;
use typst::utils::PicoStr;
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;

pub const CHUNK_SOURCE_BYTES: usize = 2 * 1024 * 1024;
const TOP_TOLERANCE: f64 = 0.5;

type Cursor = (usize, usize);

pub struct ChunkedRender {
    paginate: Paginate,
    pdfs: Vec<Vec<u8>>,
    pages: usize,
}

impl ChunkedRender {
    pub fn new(sizes: Vec<Vec<usize>>, uses_total_pages: bool) -> Self {
        Self::with_budget(sizes, uses_total_pages, CHUNK_SOURCE_BYTES)
    }

    fn with_budget(sizes: Vec<Vec<usize>>, uses_total_pages: bool, budget: usize) -> Self {
        ChunkedRender {
            paginate: Paginate::new(sizes, uses_total_pages, budget),
            pdfs: Vec::new(),
            pages: 0,
        }
    }

    pub fn step(&mut self, doc: &Document, fonts: &FontSet, output: Output) -> Result<Option<Vec<u8>>, Error> {
        if self.paginate.finished() {
            return match output {
                Output::Pdf => merge::merge(&self.pdfs).map(Some),
                Output::Image(preview) => Err(missing_page(preview.page, self.pages)),
            };
        }
        let mut image = None;
        if let Some((paged, keep)) = self.paginate.step(doc, fonts)? {
            match output {
                Output::Pdf => {
                    let options = PdfOptions {
                        tagged: false,
                        page_ranges: Some(PageRanges::new(vec![NonZeroUsize::new(1)..=NonZeroUsize::new(keep)])),
                        ..PdfOptions::default()
                    };
                    self.pdfs.push(export(&paged, &options)?);
                }
                Output::Image(preview) => {
                    if let Some(found) = preview.page.checked_sub(self.pages).filter(|index| *index < keep) {
                        image = Some(raster::draw(&paged.pages()[found], &preview)?);
                    }
                }
            }
            self.pages += keep;
        }
        typst::comemo::evict(0);
        Ok(image)
    }
}

struct Paginate {
    sizes: Vec<Vec<usize>>,
    budget: usize,
    counting: bool,
    pass: Pass,
}

impl Paginate {
    fn new(sizes: Vec<Vec<usize>>, uses_total_pages: bool, budget: usize) -> Self {
        Paginate {
            sizes,
            budget,
            counting: uses_total_pages,
            pass: Pass::new(None, budget),
        }
    }

    fn finished(&self) -> bool {
        !self.counting && self.pass.finished(&self.sizes)
    }

    fn step(&mut self, doc: &Document, fonts: &FontSet) -> Result<Option<(PagedDocument, usize)>, Error> {
        if self.counting && self.pass.finished(&self.sizes) {
            self.pass = Pass::new(Some(self.pass.last_number), self.budget);
            self.counting = false;
        }
        if self.finished() {
            return Ok(None);
        }
        let kept = self.pass.step(doc, fonts, &self.sizes)?;
        if self.counting {
            return Ok(None);
        }
        Ok(kept.filter(|(_, keep)| *keep > 0))
    }
}

struct Pass {
    budget: usize,
    span: usize,
    cursor: Cursor,
    chunk: Chunk,
    last_number: u64,
}

impl Pass {
    fn new(total_pages: Option<u64>, budget: usize) -> Self {
        Pass {
            budget,
            span: budget,
            cursor: (0, 0),
            chunk: Chunk {
                total_pages,
                ..Chunk::default()
            },
            last_number: 0,
        }
    }

    fn finished(&self, sizes: &[Vec<usize>]) -> bool {
        self.cursor.0 >= sizes.len()
    }

    fn step(&mut self, doc: &Document, fonts: &FontSet, sizes: &[Vec<usize>]) -> Result<Option<(PagedDocument, usize)>, Error> {
        let (parts, next) = take(sizes, self.cursor, self.span);
        self.chunk.parts = parts;
        let paged = layout(emit::emit_chunk(doc, fonts, &self.chunk), fonts.clone())?;
        let cut = if next.0 >= sizes.len() {
            Some((paged.pages().len(), next))
        } else {
            find_cut(&paged, doc, self.cursor)
        };
        let Some((keep, resume)) = cut else {
            self.span = self.span.saturating_mul(2);
            return Ok(None);
        };
        if keep > 0 {
            self.last_number = paged.pages()[keep - 1].number;
            self.chunk.page_number = Some(self.last_number + 1);
        }
        self.chunk.footnotes += footnotes_on(&paged, keep);
        self.chunk.page_offset += keep;
        self.chunk.resumed = true;
        self.cursor = resume;
        self.span = self.budget;
        Ok(Some((paged, keep)))
    }
}

fn take(sizes: &[Vec<usize>], cursor: Cursor, budget: usize) -> (Vec<(usize, Range<usize>)>, Cursor) {
    let (mut section, mut block) = cursor;
    let mut parts = Vec::new();
    let mut used = 0;
    while section < sizes.len() {
        let start = block;
        let blocks = &sizes[section];
        while block < blocks.len() && (used < budget || (parts.is_empty() && block == start)) {
            used += blocks[block];
            block += 1;
        }
        parts.push((section, start..block));
        if block < blocks.len() {
            return (parts, (section, block));
        }
        section += 1;
        block = 0;
        if used >= budget {
            break;
        }
    }
    (parts, (section, 0))
}

fn find_cut(paged: &PagedDocument, doc: &Document, start: Cursor) -> Option<(usize, Cursor)> {
    let label = Label::new(PicoStr::intern(emit::CUT_LABEL))?;
    let introspector = paged.introspector();
    let mut best: Option<(usize, Cursor)> = None;
    for content in introspector.query(&Selector::Label(label)) {
        let Some(meta) = content.to_packed::<MetadataElem>() else {
            continue;
        };
        let Value::Int(id) = meta.value else {
            continue;
        };
        let at = emit::cut_position(id);
        if at <= start {
            continue;
        }
        let Some(position) = content.location().and_then(|l| introspector.position(l)) else {
            continue;
        };
        let page = position.page.get();
        let Some(section) = doc.sections.get(at.0) else {
            continue;
        };
        let scaled = section.content_scale > 0.0 && (section.content_scale - 1.0).abs() > 0.001;
        if page < 2 || section.columns > 1 || scaled {
            continue;
        }
        if (position.point.y.to_pt() - section.page.margin.top).abs() > TOP_TOLERANCE {
            continue;
        }
        let better = match best {
            None => true,
            Some((best_page, best_at)) => page > best_page || (page == best_page && at < best_at),
        };
        if better {
            best = Some((page, at));
        }
    }
    best.map(|(page, at)| (page - 1, at))
}

fn footnotes_on(paged: &PagedDocument, pages: usize) -> usize {
    let introspector = paged.introspector();
    introspector
        .query(&Selector::Elem(FootnoteElem::ELEM, None))
        .iter()
        .filter(|content| {
            content
                .location()
                .and_then(|l| introspector.position(l))
                .is_some_and(|p| p.page.get() <= pages)
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;
    use std::path::Path;
    use typst::layout::{Frame, FrameItem};

    const BUDGET: usize = 16 * 1024;

    fn fixture(name: &str) -> (Document, FontSet) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let bytes = std::fs::read(root.join("test/fixtures").join(name)).unwrap();
        let mut doc = crate::docx::read(&bytes).unwrap();
        super::super::sanitize_pages(&mut doc);
        (doc, FontSet::load(&root.join("fonts")).unwrap())
    }

    fn page_text(page: &typst_layout::Page) -> String {
        fn walk(frame: &Frame, out: &mut String) {
            for (point, item) in frame.items() {
                match item {
                    FrameItem::Group(group) => walk(&group.frame, out),
                    FrameItem::Text(text) => {
                        let _ = write!(out, "{:.2},{:.2} {}|", point.x.to_pt(), point.y.to_pt(), text.text);
                    }
                    _ => {}
                }
            }
        }
        let mut out = format!("#{} ", page.number);
        walk(&page.frame, &mut out);
        out
    }

    fn chunked_pages(name: &str) -> (Vec<String>, Vec<Vec<String>>) {
        let (doc, fonts) = fixture(name);
        let full = emit::emit(&doc, &fonts);
        let sizes = full.block_sizes.clone();
        let uses_total_pages = full.uses_total_pages;
        let single = layout(full, fonts.clone()).unwrap().pages().iter().map(page_text).collect();
        let mut chunks = Vec::new();
        let mut paginate = Paginate::new(sizes, uses_total_pages, BUDGET);
        while !paginate.finished() {
            if let Some((paged, keep)) = paginate.step(&doc, &fonts).unwrap() {
                chunks.push(paged.pages()[..keep].iter().map(page_text).collect());
            }
            typst::comemo::evict(0);
        }
        (single, chunks)
    }

    fn assert_same_pages(single: &[String], chunks: &[Vec<String>]) {
        let chunked: Vec<&String> = chunks.iter().flatten().collect();
        assert_eq!(chunked.len(), single.len());
        for (index, (a, b)) in chunked.iter().zip(single).enumerate() {
            assert_eq!(*a, b, "page {}", index + 1);
        }
    }

    #[test]
    fn chunked_layout_matches_a_single_pass() {
        let (doc, fonts) = fixture("chunked-sections.docx");
        assert!(emit::emit(&doc, &fonts).uses_total_pages);
        let (single, chunks) = chunked_pages("chunked-sections.docx");
        assert!(chunks.len() >= 8, "only {} chunks", chunks.len());
        assert_same_pages(&single, &chunks);
    }

    #[test]
    fn chunks_never_end_inside_columns_or_a_table() {
        let (single, chunks) = chunked_pages("chunked-no-cut.docx");
        assert!(chunks.len() >= 3, "only {} chunks", chunks.len());
        assert_same_pages(&single, &chunks);
        let block_starts = ["Opening paragraph", "End of", "Columns paragraph 0:", "row 0 cell 0", "Closing paragraph"];
        for chunk in &chunks[1..] {
            let first = chunk[0].split_once('|').map_or("", |(text, _)| text);
            assert!(block_starts.iter().any(|start| first.contains(start)), "a chunk starts inside a block: {first}");
        }
        let longest = chunks.iter().map(Vec::len).max().unwrap();
        let table_pages = single.iter().filter(|page| page.contains("row ")).count();
        assert!(longest >= table_pages, "the table was split across chunks");
    }

    #[test]
    fn merged_pdf_is_well_formed() {
        for name in ["chunked-sections.docx", "chunked-no-cut.docx"] {
            let (doc, fonts) = fixture(name);
            let full = emit::emit(&doc, &fonts);
            let pages = layout(emit::emit(&doc, &fonts), fonts.clone()).unwrap().pages().len();
            let mut render = ChunkedRender::with_budget(full.block_sizes, full.uses_total_pages, BUDGET);
            let mut steps = 0;
            let pdf = loop {
                steps += 1;
                if let Some(pdf) = render.step(&doc, &fonts, Output::Pdf).unwrap() {
                    break pdf;
                }
            };
            assert!(steps > 3, "{name} took only {steps} steps");
            assert_eq!(merge::check(&pdf).unwrap(), pages, "{name}");
        }
    }

    #[test]
    fn typst_pdfs_have_the_structure_merge_expects() {
        let (doc, fonts) = fixture("chunked-sections.docx");
        let paged = layout(emit::emit(&doc, &fonts), fonts).unwrap();
        for tagged in [true, false] {
            let options = PdfOptions {
                tagged,
                ..PdfOptions::default()
            };
            let pdf = export(&paged, &options).unwrap();
            assert_eq!(merge::check(&pdf).unwrap(), paged.pages().len());
            let doubled = merge::merge(&[pdf.clone(), pdf]).unwrap();
            assert_eq!(merge::check(&doubled).unwrap(), 2 * paged.pages().len());
        }
    }
}
