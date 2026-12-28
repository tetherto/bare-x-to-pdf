use crate::error::Error;
use crate::limits::MAX_PREVIEW_PIXELS;
use std::io::Write;
use typst::utils::Scalar;
use typst_layout::Page;
use typst_render::RenderOptions;

pub fn png(page: &Page, scale: f64) -> Result<Vec<u8>, Error> {
    let size = page.frame.size();
    let width = side(size.x.to_pt(), scale);
    let height = side(size.y.to_pt(), scale);
    if width * height > MAX_PREVIEW_PIXELS as f64 {
        return Err(Error::limit(format!(
            "the preview would be {width} by {height} pixels, more than the {} megapixel limit: use a smaller scale",
            MAX_PREVIEW_PIXELS / 1_000_000
        )));
    }

    let options = RenderOptions {
        pixel_per_pt: Scalar::new(scale),
        render_bleed: false,
    };
    let pixmap = typst_render::render(page, &options);
    encode(pixmap.data(), pixmap.width(), pixmap.height())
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
    fn transparent_pixels_are_drawn_on_white_paper() {
        let premultiplied = [10, 20, 30, 255, 0, 0, 0, 0, 100, 0, 0, 100, 0, 0, 0, 255];
        let (info, pixels) = decode(&encode(&premultiplied, 2, 2).unwrap());
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(pixels, [10, 20, 30, 255, 255, 255, 255, 155, 155, 0, 0, 0]);
    }
}
