use crate::error::Error;
use crate::model::Generic;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;
use typst::foundations::Bytes;
use typst::text::{Font, FontBook, FontInfo, FontStretch, FontStyle, FontVariant, FontWeight};
use typst::utils::LazyHash;

const SANS: &str = "Liberation Sans";
const SERIF: &str = "Liberation Serif";
const MONO: &str = "Liberation Mono";
const HEAD_BYTES: usize = 512;

#[derive(Clone)]
pub struct FontSet {
    loaded: Arc<Loaded>,
}

pub struct Loaded {
    files: Vec<File>,
    faces: Vec<Face>,
    pub book: LazyHash<FontBook>,
    families: HashMap<String, String>,
    metrics: Mutex<HashMap<(String, bool, bool), FontMetricsEm>>,
}

struct File {
    path: PathBuf,
    head: Option<u64>,
    data: OnceLock<Option<Bytes>>,
}

struct Face {
    file: usize,
    index: u32,
    vertical: Option<Vertical>,
    font: OnceLock<Option<Font>>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
struct Vertical {
    ascender: i16,
    descender: i16,
    line_gap: i16,
    units_per_em: u16,
}

impl Vertical {
    fn of(face: &ttf_parser::Face) -> Vertical {
        Vertical {
            ascender: face.ascender(),
            descender: face.descender(),
            line_gap: face.line_gap(),
            units_per_em: face.units_per_em(),
        }
    }

    fn metrics(self) -> FontMetricsEm {
        let upm = self.units_per_em as f64;
        FontMetricsEm {
            ascender: self.ascender as f64 / upm,
            descender: self.descender.abs() as f64 / upm,
            line_gap: self.line_gap.max(0) as f64 / upm,
        }
    }
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Indexed {
    file: String,
    size: u64,
    head: u64,
    faces: Vec<(u32, FontInfo, Vertical)>,
}

impl std::ops::Deref for FontSet {
    type Target = Loaded;

    fn deref(&self) -> &Loaded {
        &self.loaded
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FontMetricsEm {
    pub ascender: f64,
    pub descender: f64,
    pub line_gap: f64,
}

impl FontMetricsEm {
    pub fn line_height(&self) -> f64 {
        self.ascender + self.descender + self.line_gap
    }
}

type Stamp = (PathBuf, u64, Option<SystemTime>);

struct Cached {
    dir: PathBuf,
    stamps: Vec<Stamp>,
    set: FontSet,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
static DISTRUSTED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn stamps(dir: &Path) -> Result<Vec<Stamp>, Error> {
    let mut stamps: Vec<Stamp> = std::fs::read_dir(dir)
        .map_err(|e| Error::new(format!("fonts directory {}: {e}", dir.display())))?
        .filter_map(Result::ok)
        .filter(|entry| {
            matches!(
                entry.path().extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref(),
                Some("ttf") | Some("otf") | Some("ttc") | Some("otc")
            )
        })
        .map(|entry| {
            let path = entry.path();
            let metadata = entry.metadata().or_else(|_| std::fs::metadata(&path)).ok();
            let size = metadata.as_ref().map_or(0, |m| m.len());
            let modified = metadata.and_then(|m| m.modified().ok());
            (path, size, modified)
        })
        .collect();
    stamps.sort();
    Ok(stamps)
}

fn bundled() -> &'static [Indexed] {
    static BUNDLED: OnceLock<Vec<Indexed>> = OnceLock::new();
    BUNDLED.get_or_init(|| serde_json::from_str(include_str!("bundled-fonts.index")).unwrap_or_default())
}

fn head_digest(data: &[u8]) -> u64 {
    data[..data.len().min(HEAD_BYTES)]
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

fn indexed(path: &Path, size: u64) -> Option<&'static Indexed> {
    let name = path.file_name()?.to_str()?;
    let entry = bundled().iter().find(|entry| entry.file == name && entry.size == size)?;
    let distrusted = DISTRUSTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().any(|known| known == path);
    (!distrusted).then_some(entry)
}

fn distrust(path: &Path) {
    let mut distrusted = DISTRUSTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !distrusted.iter().any(|known| known == path) {
        distrusted.push(path.to_path_buf());
    }
    *CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

impl Loaded {
    pub fn font(&self, index: usize) -> Option<Font> {
        let face = self.faces.get(index)?;
        face.font
            .get_or_init(|| {
                let file = &self.files[face.file];
                let data = file
                    .data
                    .get_or_init(|| {
                        let data = std::fs::read(&file.path).ok()?;
                        if file.head.is_some_and(|head| head_digest(&data) != head) {
                            distrust(&file.path);
                        }
                        Some(Bytes::new(data))
                    })
                    .clone()?;
                Font::new(data, face.index)
            })
            .clone()
    }
}

impl FontSet {
    pub fn load(dir: &Path) -> Result<FontSet, Error> {
        let stamps = stamps(dir)?;
        let mut cache = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(cached) = cache.as_ref() {
            if cached.dir == dir && cached.stamps == stamps {
                return Ok(cached.set.clone());
            }
        }
        *cache = None;
        let set = FontSet::read(dir, &stamps, true)?;
        *cache = Some(Cached {
            dir: dir.to_path_buf(),
            stamps,
            set: set.clone(),
        });
        Ok(set)
    }

    fn read(dir: &Path, stamps: &[Stamp], use_index: bool) -> Result<FontSet, Error> {
        let mut files = Vec::new();
        let mut faces = Vec::new();
        let mut infos = Vec::new();
        for (path, size, _) in stamps {
            let file = files.len();
            if let Some(entry) = indexed(path, *size).filter(|_| use_index) {
                for (index, info, vertical) in &entry.faces {
                    infos.push(info.clone());
                    faces.push(Face {
                        file,
                        index: *index,
                        vertical: Some(*vertical),
                        font: OnceLock::new(),
                    });
                }
                files.push(File {
                    path: path.clone(),
                    head: Some(entry.head),
                    data: OnceLock::new(),
                });
                continue;
            }
            let Ok(data) = std::fs::read(path) else { continue };
            let data = Bytes::new(data);
            for font in Font::iter(data.clone()) {
                let vertical = ttf_parser::Face::parse(data.as_slice(), font.index())
                    .ok()
                    .map(|face| Vertical::of(&face));
                infos.push(font.info().clone());
                faces.push(Face {
                    file,
                    index: font.index(),
                    vertical,
                    font: OnceLock::new(),
                });
            }
            files.push(File {
                path: path.clone(),
                head: Some(head_digest(&data)),
                data: OnceLock::new(),
            });
        }
        if faces.is_empty() {
            return Err(Error::new(format!("no fonts found in {}", dir.display())));
        }

        let mut families = HashMap::new();
        for info in &infos {
            families.entry(info.family.to_lowercase()).or_insert_with(|| info.family.clone());
        }

        Ok(FontSet {
            loaded: Arc::new(Loaded {
                files,
                faces,
                book: LazyHash::new(FontBook::from_infos(infos)),
                families,
                metrics: Mutex::new(HashMap::new()),
            }),
        })
    }

    pub fn has_family(&self, name: &str) -> bool {
        self.families.contains_key(&name.to_lowercase())
    }

    pub fn resolve(&self, requested: &str, generic: Option<Generic>) -> String {
        let lower = requested.trim().to_lowercase();
        if let Some(family) = self.families.get(&lower) {
            return family.clone();
        }

        let alias = match lower.as_str() {
            "symbol" | "wingdings" | "wingdings 2" | "wingdings 3" | "webdings" | "opensymbol" | "starsymbol"
            | "starbats" => "OpenSymbol",
            "calibri" | "calibri light" | "carlito" => "Carlito",
            "cambria" | "cambria math" | "caladea" => "Caladea",
            "arial" | "arial narrow" | "helvetica" | "helvetica neue" | "arimo" | "albany" => SANS,
            "times new roman" | "times" | "tinos" | "thorndale" | "nimbus roman" => SERIF,
            "courier new" | "courier" | "cousine" | "cumberland" | "consolas" | "lucida console"
            | "menlo" | "monaco" | "source code pro" | "fira code" | "cascadia code" => MONO,
            "georgia" | "garamond" | "book antiqua" | "palatino" | "palatino linotype"
            | "century schoolbook" | "bookman old style" | "constantia" | "minion pro"
            | "baskerville" | "perpetua" => SERIF,
            "verdana" | "tahoma" | "segoe ui" | "trebuchet ms" | "century gothic" | "franklin gothic"
            | "franklin gothic book" | "gill sans" | "gill sans mt" | "lucida sans" | "candara"
            | "corbel" | "open sans" | "roboto" | "avenir" | "futura" | "aptos" | "aptos display"
            | "lato" | "montserrat" | "inter" | "dejavu sans" | "noto sans" => SANS,
            _ => match generic {
                Some(Generic::Serif) => SERIF,
                Some(Generic::Mono) => MONO,
                Some(Generic::Sans) => SANS,
                None => {
                    if lower.contains("mono") || lower.contains("courier") || lower.contains("code") {
                        MONO
                    } else if lower.contains("serif") && !lower.contains("sans") {
                        SERIF
                    } else if lower.contains("roman") || lower.contains("times") || lower.contains("book") {
                        SERIF
                    } else {
                        SANS
                    }
                }
            },
        };

        if self.has_family(alias) {
            alias.to_string()
        } else {
            self.book.info(0).map(|info| info.family.clone()).unwrap_or_default()
        }
    }

    pub fn metrics(&self, family: &str, bold: bool, italic: bool) -> FontMetricsEm {
        let key = (family.to_lowercase(), bold, italic);
        let mut known = self.metrics.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(metrics) = known.get(&key) {
            return *metrics;
        }
        let metrics = self.measure(&key.0, bold, italic);
        known.insert(key, metrics);
        metrics
    }

    fn measure(&self, key: &str, bold: bool, italic: bool) -> FontMetricsEm {
        let fallback = FontMetricsEm {
            ascender: 0.9,
            descender: 0.22,
            line_gap: 0.03,
        };
        let variant = FontVariant {
            style: if italic { FontStyle::Italic } else { FontStyle::Normal },
            weight: if bold { FontWeight::BOLD } else { FontWeight::REGULAR },
            stretch: FontStretch::NORMAL,
        };
        let index = self
            .book
            .select(key, variant)
            .or_else(|| self.book.select_family(key).next());

        if let Some(i) = index {
            if let Some(face) = self.faces.get(i) {
                if let Some(vertical) = face.vertical {
                    if face.font.get().is_none() {
                        let loaded = self.loaded.clone();
                        super::warm::ahead(move || {
                            if let Some(font) = loaded.font(i) {
                                let _ = typst::utils::hash128(&font);
                            }
                        });
                    }
                    return vertical.metrics();
                }
            }
        }

        let Some(font) = index.and_then(|i| self.font(i)) else {
            return fallback;
        };
        let Ok(face) = ttf_parser::Face::parse(font.data().as_slice(), font.index()) else {
            return fallback;
        };
        Vertical::of(&face).metrics()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
    }

    fn index_of(dir: &Path) -> Vec<Indexed> {
        stamps(dir)
            .unwrap()
            .into_iter()
            .map(|(path, size, _)| {
                let data = Bytes::new(std::fs::read(&path).unwrap());
                Indexed {
                    file: path.file_name().unwrap().to_str().unwrap().to_string(),
                    size,
                    head: head_digest(&data),
                    faces: Font::iter(data.clone())
                        .map(|font| {
                            let face = ttf_parser::Face::parse(data.as_slice(), font.index()).unwrap();
                            (font.index(), font.info().clone(), Vertical::of(&face))
                        })
                        .collect(),
                }
            })
            .collect()
    }

    #[test]
    fn bundled_font_index_is_current() {
        let path = root().join("core/src/typst_backend/bundled-fonts.index");
        let expected = serde_json::to_string(&index_of(&root().join("fonts"))).unwrap() + "\n";
        if std::env::var_os("SIMPLE_CONVERTER_WRITE_FONT_INDEX").is_some() {
            std::fs::write(&path, &expected).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap();
        assert!(committed == expected, "run the tests with SIMPLE_CONVERTER_WRITE_FONT_INDEX=1 to refresh {}", path.display());
    }

    #[test]
    fn indexed_fonts_match_fonts_read_from_disk() {
        let dir = root().join("fonts");
        let stamps = stamps(&dir).unwrap();
        let indexed = FontSet::read(&dir, &stamps, true).unwrap();
        let listed = FontSet::read(&dir, &stamps, false).unwrap();
        assert!(indexed.faces.iter().all(|face| face.font.get().is_none()), "the bundled fonts are not in the index");
        assert_eq!(indexed.faces.len(), listed.faces.len());
        for index in 0..listed.faces.len() {
            let expected = listed.font(index).unwrap();
            let loaded = indexed.font(index).unwrap();
            assert!(loaded == expected, "font {index} differs");
            assert_eq!(indexed.book.info(index), Some(loaded.info()));
            assert_eq!(indexed.book.info(index), listed.book.info(index));
        }
        assert_eq!(indexed.families, listed.families);
        for family in listed.families.values() {
            for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
                let expected = listed.measure(&family.to_lowercase(), bold, italic);
                let measured = indexed.measure(&family.to_lowercase(), bold, italic);
                assert_eq!(
                    (measured.ascender, measured.descender, measured.line_gap),
                    (expected.ascender, expected.descender, expected.line_gap),
                    "{family} bold {bold} italic {italic}"
                );
            }
        }
    }

    #[test]
    fn fonts_outside_the_index_are_kept_only_once_used() {
        let dir = root().join("fonts");
        let stamps = stamps(&dir).unwrap();
        let set = FontSet::read(&dir, &stamps, false).unwrap();
        assert!(set.files.iter().all(|file| file.data.get().is_none()));
        assert!(set.faces.iter().all(|face| face.font.get().is_none() && face.vertical.is_some()));
        let used = set.faces.len() / 2;
        let font = set.font(used).unwrap();
        assert_eq!(set.book.info(used), Some(font.info()));
        let kept: Vec<usize> = (0..set.files.len()).filter(|&file| set.files[file].data.get().is_some()).collect();
        assert_eq!(kept, vec![set.faces[used].file]);
    }

    #[test]
    fn a_changed_font_with_a_bundled_name_and_size_is_distrusted_once_read() {
        let source = root().join("fonts/LiberationSans-Regular.ttf");
        let dir = std::env::temp_dir().join(format!("simple-converter-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut data = std::fs::read(&source).unwrap();
        data[20] ^= 0xff;
        let copy = dir.join("LiberationSans-Regular.ttf");
        std::fs::write(&copy, &data).unwrap();
        let size = data.len() as u64;
        let stamps = stamps(&dir).unwrap();
        let set = FontSet::read(&dir, &stamps, true).unwrap();
        let taken_from_index = set.faces[0].font.get().is_none();
        let _ = set.font(0);
        let trusted_afterwards = indexed(&copy, size).is_some();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(taken_from_index);
        assert!(!trusted_afterwards);
        assert!(indexed(&source, size).is_some());
    }

    fn arabic_runs(frame: &typst::layout::Frame, out: &mut Vec<(String, u16, bool)>) {
        use typst::layout::FrameItem;
        for (_, item) in frame.items() {
            match item {
                FrameItem::Group(group) => arabic_runs(&group.frame, out),
                FrameItem::Text(text) if text.text.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)) => {
                    let info = text.font.info();
                    let missing = text.glyphs.iter().any(|glyph| glyph.id == 0);
                    out.push((info.family.clone(), info.variant.weight.to_number(), missing));
                }
                _ => {}
            }
        }
    }

    #[test]
    fn arabic_text_falls_back_to_a_bundled_font_that_covers_it() {
        let fonts = FontSet::load(&root().join("fonts")).unwrap();
        let sentence = "يلتزم المورد بتسليم البضائع خلال ثلاثين يوما من تاريخ الطلب.";
        let doc = crate::markdown::read(format!("{sentence}\n\n**{sentence}**\n").as_bytes()).unwrap();
        let paged = super::super::layout(super::super::emit::emit(&doc, &fonts), fonts).unwrap();
        let mut runs = Vec::new();
        for page in paged.pages() {
            arabic_runs(&page.frame, &mut runs);
        }
        runs.dedup();
        let naskh = |weight| ("Noto Naskh Arabic".to_string(), weight, false);
        assert_eq!(runs, [naskh(400), naskh(700)]);
    }
}
