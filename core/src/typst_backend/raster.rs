use crate::error::Error;
use crate::limits::MAX_PREVIEW_PIXELS;
use crate::{Preview, PreviewFormat};
use image::imageops::FilterType;
use image::RgbaImage;
use std::io::Write;
use typst::layout::{Frame, FrameItem, FrameKind, Size, Transform};
use typst::utils::Scalar;
use typst::visualize::{Paint, RelativeTo};
use typst_layout::Page;
use typst_render::RenderOptions;

const SMALLEST_TILE_PIXELS: f64 = 0.75;

pub fn draw(page: &Page, preview: &Preview) -> Result<Vec<u8>, Error> {
    let scale = preview.scale;
    let megapixels = |pixels: f64| (pixels / 1_000_000.0).ceil();
    let limit = MAX_PREVIEW_PIXELS as f64;

    let size = page.frame.size();
    let width = side(size.x.to_pt(), scale);
    let height = side(size.y.to_pt(), scale);
    if width * height > limit {
        return Err(Error::limit(format!(
            "the preview would be {width} by {height} pixels, more than the {} megapixel limit: use a smaller scale",
            megapixels(limit)
        )));
    }

    let survey = Survey::of(page);
    let drawn = scale.max(SMALLEST_TILE_PIXELS / survey.smallest_tile);
    let needed = side(size.x.to_pt(), drawn) * side(size.y.to_pt(), drawn) + survey.pixels(drawn);
    if !(needed <= limit) {
        let advice = if drawn > scale { "" } else { ": use a smaller scale" };
        return Err(Error::limit(format!(
            "the page with its pictures and fills takes {} megapixels to draw, more than the {} megapixel limit{advice}",
            megapixels(needed),
            megapixels(limit)
        )));
    }

    let options = RenderOptions {
        pixel_per_pt: Scalar::new(drawn),
        render_bleed: false,
    };
    let pixmap = typst_render::render(page, &options);
    let mut drawing = RgbaImage::from_raw(pixmap.width(), pixmap.height(), pixmap.take()).ok_or_else(|| Error::new("the page could not be drawn"))?;
    if drawn > scale {
        drawing = image::imageops::resize(&drawing, width as u32, height as u32, FilterType::Triangle);
    }
    let (width, height) = drawing.dimensions();
    match preview.format {
        PreviewFormat::Png => encode(drawing.as_raw(), width, height),
        PreviewFormat::Rgba => Ok(rgba(drawing.into_raw(), width, height)),
    }
}

fn rgba(mut premultiplied: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
    for pixel in premultiplied.chunks_exact_mut(4) {
        let paper = u8::MAX - pixel[3];
        for channel in &mut pixel[..3] {
            *channel = channel.saturating_add(paper);
        }
        pixel[3] = u8::MAX;
    }
    premultiplied.extend_from_slice(&width.to_le_bytes());
    premultiplied.extend_from_slice(&height.to_le_bytes());
    premultiplied
}

struct Survey {
    smallest_tile: f64,
    textures: Vec<(f64, f64)>,
}

impl Survey {
    fn of(page: &Page) -> Survey {
        let mut survey = Survey {
            smallest_tile: f64::INFINITY,
            textures: Vec::new(),
        };
        let size = page.frame.size();
        if let Some(fill) = page.fill_or_white() {
            survey.paint(&fill, size, size, false);
        }
        survey.frame(&page.frame, Transform::identity(), size);
        survey
    }

    fn pixels(&self, scale: f64) -> f64 {
        let side = |points: f64| (points.abs() * scale).ceil().max(scale.ceil());
        self.textures.iter().map(|(width, height)| side(*width) * side(*height)).sum()
    }

    fn frame(&mut self, frame: &Frame, transform: Transform, container: Size) {
        for (_, item) in frame.items() {
            match item {
                FrameItem::Group(group) => {
                    let inner = match group.frame.kind() {
                        FrameKind::Soft => container,
                        FrameKind::Hard => group.frame.size(),
                    };
                    self.frame(&group.frame, transform.pre_concat(group.transform), inner);
                }
                FrameItem::Text(text) => {
                    self.paint(&text.fill, Size::zero(), container, true);
                    if let Some(stroke) = &text.stroke {
                        self.paint(&stroke.paint, Size::zero(), container, true);
                    }
                }
                FrameItem::Shape(shape, _) => {
                    if let Some(fill) = &shape.fill {
                        self.paint(fill, shape.bbox(false).size(), container, false);
                    }
                    if let Some(stroke) = &shape.stroke {
                        self.paint(&stroke.paint, shape.bbox(true).size(), container, false);
                    }
                }
                FrameItem::Image(image, size, _) => {
                    let aspect = image.width() / image.height();
                    let stretch = transform.sx.get().hypot(transform.kx.get()).max(transform.sx.get().hypot(transform.ky.get()));
                    let width = stretch * size.x.to_pt().max(aspect * size.y.to_pt());
                    self.textures.push((width, width / aspect));
                }
                FrameItem::Link(..) | FrameItem::Tag(..) => {}
            }
        }
    }

    fn paint(&mut self, paint: &Paint, item: Size, container: Size, on_text: bool) {
        match paint {
            Paint::Solid(_) => {}
            Paint::Gradient(gradient) => {
                let size = match gradient.unwrap_relative(on_text) {
                    RelativeTo::Self_ => item,
                    RelativeTo::Parent => container,
                };
                self.textures.push((size.x.to_pt(), size.y.to_pt()));
            }
            Paint::Tiling(tiling) => {
                let tile = tiling.size() + tiling.spacing();
                for side in [tile.x.to_pt(), tile.y.to_pt()] {
                    self.smallest_tile = if side > 0.0 { self.smallest_tile.min(side) } else { 0.0 };
                }
                self.textures.push((tile.x.to_pt(), tile.y.to_pt()));
                self.frame(tiling.frame(), Transform::identity(), tiling.size());
            }
        }
    }
}

fn side(points: f64, scale: f64) -> f64 {
    (points * scale).round().max(1.0)
}

fn encode(premultiplied: &[u8], width: u32, height: u32) -> Result<Vec<u8>, Error> {
    let failed = |e: &dyn std::fmt::Display| Error::new(format!("png encoding failed: {e}"));

    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|e| failed(&e))?;
    let mut stream = writer.stream_writer().map_err(|e| failed(&e))?;

    let mut row = Vec::with_capacity(width as usize * 3);
    for pixels in premultiplied.chunks_exact(width as usize * 4) {
        row.clear();
        for pixel in pixels.chunks_exact(4) {
            let paper = u8::MAX - pixel[3];
            row.extend_from_slice(&[pixel[0].saturating_add(paper), pixel[1].saturating_add(paper), pixel[2].saturating_add(paper)]);
        }
        stream.write_all(&row).map_err(|e| failed(&e))?;
    }
    stream.finish().map_err(|e| failed(&e))?;
    writer.finish().map_err(|e| failed(&e))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(png: &[u8]) -> (png::OutputInfo, Vec<u8>) {
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        pixels.truncate(info.buffer_size());
        (info, pixels)
    }

    #[test]
    fn raw_pixels_are_opaque_on_white_paper_and_end_with_their_size() {
        let premultiplied = vec![10, 20, 30, 255, 0, 0, 0, 0, 100, 0, 0, 100, 0, 0, 0, 255];
        let pixels = rgba(premultiplied, 2, 2);
        assert_eq!(pixels[..16], [10, 20, 30, 255, 255, 255, 255, 255, 255, 155, 155, 255, 0, 0, 0, 255]);
        assert_eq!(pixels[16..], [2, 0, 0, 0, 2, 0, 0, 0]);
    }

    #[test]
    fn transparent_pixels_are_drawn_on_white_paper() {
        let premultiplied = [10, 20, 30, 255, 0, 0, 0, 0, 100, 0, 0, 100, 0, 0, 0, 255];
        let (info, pixels) = decode(&encode(&premultiplied, 2, 2).unwrap());
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(pixels, [10, 20, 30, 255, 255, 255, 255, 155, 155, 0, 0, 0]);
    }
}
