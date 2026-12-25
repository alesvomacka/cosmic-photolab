// SPDX-License-Identifier: MPL-2.0
use image::{
    DynamicImage, ImageDecoder, ImageReader, Rgb, RgbImage, RgbaImage, codecs::jpeg::JpegEncoder,
    imageops::FilterType,
};
use std::{
    io::{Seek, Write},
    path::{Path, PathBuf},
};

pub const PAPERS: [&str; 3] = [
    "Postcard · 100 × 148 mm",
    "L · 89 × 119 mm",
    "Card · 54 × 86 mm",
];
pub const LAYOUTS: [&str; 5] = [
    "1 photo per page",
    "2 photos per page",
    "4 photos per page",
    "6 photos per page",
    "9 photos per page",
];
const GRID: [(usize, usize); 5] = [(1, 1), (1, 2), (2, 2), (2, 3), (3, 3)];

#[derive(Clone, Default)]
pub struct Batch {
    pub files: Vec<PathBuf>,
    pub paper: usize,
    pub portrait: bool,
    pub layout: usize,
    pub borderless: bool,
    pub fill: bool,
    pub mono: bool,
    pub gap: u32,
    pub tenths: i32,
}

fn load(path: &Path) -> image::ImageResult<DynamicImage> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut photo = DynamicImage::from_decoder(decoder)?;
    photo.apply_orientation(orientation);
    Ok(photo)
}

// Scale linear light, then encode back to sRGB.
fn exposure(tenths: i32) -> [u8; 256] {
    let gain = 2f32.powf(tenths as f32 / 10.);
    std::array::from_fn(|i| {
        let v = i as f32 / 255.;
        let linear = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        } * gain;
        let encoded = if linear <= 0.0031308 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1. / 2.4) - 0.055
        };
        (encoded * 255.).round() as u8
    })
}

impl Batch {
    pub fn media(&self) -> &'static str {
        [
            ["Postcard", "Postcard.Borderless"],
            ["89x119mm", "89x119mm.Borderless"],
            ["54x86mm", "54x86mm.Borderless"],
        ][self.paper][self.borderless as usize]
    }
    fn oriented<T>(&self, (short, long): (T, T)) -> (T, T) {
        if self.portrait {
            (short, long)
        } else {
            (long, short)
        }
    }
    fn mm(&self) -> (u32, u32) {
        self.oriented([(100, 148), (89, 119), (54, 86)][self.paper])
    }
    pub fn grid(&self) -> (usize, usize) {
        self.oriented(GRID[self.layout])
    }
    pub fn per_page(&self) -> usize {
        let (x, y) = self.grid();
        x * y
    }
    pub fn pages(&self) -> usize {
        self.files.len().div_ceil(self.per_page())
    }
    fn render(&self, page: usize, dpi: u32) -> Result<RgbImage, String> {
        Ok(self.adjust(&self.compose(page, dpi)?))
    }

    // Transparent gaps become white paper after exposure correction.
    pub fn adjust(&self, sheet: &RgbaImage) -> RgbImage {
        let lut = exposure(self.tenths);
        RgbImage::from_fn(sheet.width(), sheet.height(), |x, y| {
            let p = sheet.get_pixel(x, y);
            let a = p[3] as u16;
            Rgb(std::array::from_fn(|c| {
                255 - (((255 - lut[p[c] as usize]) as u16 * a + 127) / 255) as u8
            }))
        })
    }

    pub fn compose(&self, page: usize, dpi: u32) -> Result<RgbaImage, String> {
        let (cols, rows) = self.grid();
        let (mw, mh) = self.mm();
        let pixels = |mm: u32| (mm * dpi * 10 + 127) / 254;
        let (w, h, g) = (pixels(mw), pixels(mh), pixels(self.gap));
        let (cw, ch) = ((w - g) / cols as u32 - g, (h - g) / rows as u32 - g);
        let mut sheet = RgbaImage::new(w, h);
        for (i, path) in self
            .files
            .iter()
            .skip(page * self.per_page())
            .take(self.per_page())
            .enumerate()
        {
            let mut photo = load(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if (photo.width() > photo.height()) != (cw > ch) {
                photo = photo.rotate90();
            }
            let filter = if dpi < 300 {
                FilterType::Triangle
            } else {
                FilterType::Lanczos3
            };
            photo = if self.fill {
                photo.resize_to_fill(cw, ch, filter)
            } else {
                photo.resize(cw, ch, filter)
            };
            if self.mono {
                photo = photo.grayscale();
            }
            let rgba = photo.into_rgba8();
            let x = g + (i % cols) as u32 * (cw + g) + (cw - rgba.width()) / 2;
            let y = g + (i / cols) as u32 * (ch + g) + (ch - rgba.height()) / 2;
            image::imageops::replace(&mut sheet, &rgba, x.into(), y.into());
        }
        Ok(sheet)
    }

    // One JPEG XObject per sheet. Stream pages to disk so memory usage stays
    // independent of batch size. Object 1 is the catalog and 2 is the page tree.
    pub fn pdf(&self, out: &mut (impl Write + Seek)) -> Result<(), Box<dyn std::error::Error>> {
        let mut offsets = vec![];
        let (mw, mh) = self.mm();
        let (w, h) = (mw as f64 * 72. / 25.4, mh as f64 * 72. / 25.4);
        writeln!(out, "%PDF-1.4")?;
        offsets.push(out.stream_position()?);
        writeln!(out, "1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj")?;
        offsets.push(out.stream_position()?);
        write!(
            out,
            "2 0 obj << /Type /Pages /Count {} /Kids [",
            self.pages()
        )?;
        for i in 0..self.pages() {
            write!(out, "{} 0 R ", 3 + i * 3)?;
        }
        writeln!(out, "] >> endobj")?;
        for i in 0..self.pages() {
            let sheet = self.render(i, 300)?;
            let mut data = vec![];
            JpegEncoder::new_with_quality(&mut data, 97).encode_image(&sheet)?;
            let id = 3 + i * 3;
            offsets.push(out.stream_position()?);
            writeln!(
                out,
                "{id} 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.4} {h:.4}] /Resources << /XObject << /Photo {} 0 R >> >> /Contents {} 0 R >> endobj",
                id + 2,
                id + 1
            )?;
            let draw = format!("q {w:.4} 0 0 {h:.4} 0 0 cm /Photo Do Q");
            offsets.push(out.stream_position()?);
            writeln!(
                out,
                "{} 0 obj << /Length {} >>\nstream\n{draw}\nendstream\nendobj",
                id + 1,
                draw.len()
            )?;
            offsets.push(out.stream_position()?);
            writeln!(
                out,
                "{} 0 obj << /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream",
                id + 2,
                sheet.width(),
                sheet.height(),
                data.len()
            )?;
            out.write_all(&data)?;
            writeln!(out, "\nendstream\nendobj")?;
        }
        let start = out.stream_position()?;
        let size = offsets.len() + 1;
        writeln!(out, "xref\n0 {size}\n0000000000 65535 f ")?;
        for offset in offsets {
            writeln!(out, "{offset:010} 00000 n ")?;
        }
        writeln!(
            out,
            "trailer << /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF"
        )?;
        out.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stops_scale_linear_light_and_clip() {
        assert_eq!(exposure(0), std::array::from_fn(|i| i as u8));
        assert_eq!(exposure(10)[128], 176);
        assert_eq!(exposure(10)[200], 255);
        assert_eq!(exposure(-10)[255], 188);
    }

    #[test]
    fn landscape_by_default_and_rotation_swaps_grid_and_sheet() {
        let mut batch = Batch {
            layout: 1,
            ..Default::default()
        };
        assert_eq!(batch.compose(0, 100).unwrap().dimensions(), (583, 394));
        assert_eq!(batch.grid(), (2, 1));
        batch.portrait = true;
        assert_eq!(batch.compose(0, 100).unwrap().dimensions(), (394, 583));
        assert_eq!(batch.grid(), (1, 2));
    }

    #[test]
    fn partial_sheet_keeps_empty_cells_white() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("photo.png");
        let red = Rgb([190, 0, 0]);
        let white = Rgb([255; 3]);
        RgbImage::from_pixel(32, 32, red).save(&file).unwrap();
        let mut b = Batch {
            files: vec![file; 5],
            layout: 2,
            portrait: true,
            gap: 2,
            ..Default::default()
        };
        assert_eq!(b.pages(), 2);
        let sheet = b.render(1, 100).unwrap();
        assert_eq!(sheet.dimensions(), (394, 583));
        assert_eq!(*sheet.get_pixel(90, 110), red);
        assert_eq!(*sheet.get_pixel(90, 10), white);
        assert_eq!(*sheet.get_pixel(290, 110), white);
        b.fill = true;
        let sheet = b.render(1, 100).unwrap();
        assert_eq!(*sheet.get_pixel(90, 10), red);
        assert_eq!(*sheet.get_pixel(0, 0), white);
        assert_eq!(*sheet.get_pixel(90, 400), white);
    }

    #[test]
    fn multipage_pdf_has_valid_page_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("photo.jpg");
        RgbImage::from_pixel(100, 160, Rgb([100, 50, 30]))
            .save(&file)
            .unwrap();
        let batch = Batch {
            files: vec![file; 3],
            layout: 1,
            paper: 2,
            borderless: true,
            ..Default::default()
        };
        assert_eq!(batch.media(), "54x86mm.Borderless");
        let mut pdf = std::io::Cursor::new(Vec::new());
        batch.pdf(&mut pdf).unwrap();
        let bytes = pdf.into_inner();
        let tail = std::str::from_utf8(&bytes[bytes.len() - 250..]).unwrap();
        let pos = tail
            .split("startxref\n")
            .nth(1)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let table = std::str::from_utf8(&bytes[pos..]).unwrap();
        assert!(table.starts_with("xref\n0 9\n"));
        for (i, line) in table.lines().skip(3).take(8).enumerate() {
            let offset = line[..10].parse::<usize>().unwrap();
            assert!(bytes[offset..].starts_with(format!("{} 0 obj", i + 1).as_bytes()));
        }
        let path = dir.path().join("batch.pdf");
        std::fs::write(&path, bytes).unwrap();
        if let Ok(result) = std::process::Command::new("pdfinfo")
            .env("LC_ALL", "C")
            .arg(path)
            .output()
        {
            assert!(result.status.success());
            assert!(
                String::from_utf8_lossy(&result.stdout)
                    .lines()
                    .any(|line| line.starts_with("Pages:") && line.ends_with('2'))
            );
        }
    }
}
