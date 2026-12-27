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
    pub contrast: i32,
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

// Apply exposure in linear light, then adjust contrast around mid-gray in sRGB.
fn tone_curve(tenths: i32, contrast: i32) -> [u8; 256] {
    let gain = 2f32.powf(tenths as f32 / 10.);
    let slope = 1. + contrast as f32 / 100.;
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
        ((encoded.clamp(0., 1.) - 0.5) * slope * 255. + 127.5).round() as u8
    })
}

// Offset the loss of midtone contrast as gamma increases, up to +40% at 2.00.
pub fn print_contrast(gamma: u32) -> u32 {
    (gamma - 100) * 40 / 100
}

fn print_gains(gamma: u32) -> [f32; 256] {
    let contrast = print_contrast(gamma) as f32 / 100.;
    let exponent = 100. / gamma as f32;
    std::array::from_fn(|i| {
        if i == 0 {
            return 1.;
        }
        let x = i as f32 / 255.;
        // The S-curve steepens midtones without moving black, middle gray or white.
        let adjusted = x + contrast * 4. * x * (1. - x) * (x - 0.5);
        adjusted.powf(exponent) / x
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
    fn render(&self, page: usize, dpi: u32, gamma: u32) -> Result<RgbImage, String> {
        Ok(self.adjust_for_print(&self.compose(page, dpi)?, gamma))
    }

    pub fn adjust(&self, sheet: &RgbaImage) -> RgbImage {
        self.adjust_for_print(sheet, 100)
    }

    fn adjust_for_print(&self, sheet: &RgbaImage, gamma: u32) -> RgbImage {
        let lut = tone_curve(self.tenths, self.contrast);
        let gains = (gamma != 100).then(|| print_gains(gamma));
        RgbImage::from_fn(sheet.width(), sheet.height(), |x, y| {
            let p = sheet.get_pixel(x, y);
            let mut rgb: [u8; 3] = std::array::from_fn(|c| lut[p[c] as usize]);
            if let Some(gains) = &gains {
                // A shared gain changes HSV value while preserving hue and saturation.
                let peak = rgb[0].max(rgb[1]).max(rgb[2]);
                let gain = gains[peak as usize];
                rgb = rgb.map(|v| (v as f32 * gain).round() as u8);
            }
            // Composite onto white paper only after all adjustments.
            let a = p[3] as u16;
            Rgb(rgb.map(|v| 255 - (((255 - v) as u16 * a + 127) / 255) as u8))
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
    pub fn pdf(
        &self,
        out: &mut (impl Write + Seek),
        gamma: u32,
    ) -> Result<(), Box<dyn std::error::Error>> {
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
            let sheet = self.render(i, 300, gamma)?;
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
        assert_eq!(tone_curve(0, 0), std::array::from_fn(|i| i as u8));
        assert_eq!(tone_curve(10, 0)[128], 176);
        assert_eq!(tone_curve(10, 0)[200], 255);
        assert_eq!(tone_curve(-10, 0)[255], 188);
    }

    #[test]
    fn contrast_scales_about_mid_gray_after_exposure() {
        let low = tone_curve(0, -50);
        let high = tone_curve(0, 100);
        assert_eq!((low[64], low[192]), (96, 160));
        assert_eq!((high[64], high[192]), (1, 255));
        assert_eq!(tone_curve(0, -100), [128; 256]);
        assert_eq!(tone_curve(10, -50)[128], 152);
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
        let sheet = b.render(1, 100, 100).unwrap();
        assert_eq!(sheet.dimensions(), (394, 583));
        assert_eq!(*sheet.get_pixel(90, 110), red);
        assert_eq!(*sheet.get_pixel(90, 10), white);
        assert_eq!(*sheet.get_pixel(290, 110), white);
        b.fill = true;
        b.contrast = -50;
        let sheet = b.render(1, 100, 100).unwrap();
        assert_eq!(*sheet.get_pixel(90, 10), Rgb([159, 64, 64]));
        assert_eq!(*sheet.get_pixel(0, 0), white);
        assert_eq!(*sheet.get_pixel(90, 400), white);
    }

    #[test]
    fn print_gamma_lifts_midtones_without_changing_preview_or_paper() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("photo.png");
        RgbImage::from_pixel(32, 32, Rgb([32, 64, 128]))
            .save(&file)
            .unwrap();
        let batch = Batch {
            files: vec![file],
            gap: 2,
            ..Default::default()
        };
        let preview = batch.adjust(&batch.compose(0, 100).unwrap());
        assert_eq!(batch.render(0, 100, 100).unwrap(), preview);
        assert_eq!(*preview.get_pixel(290, 190), Rgb([32, 64, 128]));
        let print = batch.render(0, 100, 150).unwrap();
        assert_eq!(*print.get_pixel(290, 190), Rgb([40, 81, 161]));
        assert_eq!(*print.get_pixel(0, 0), Rgb([255; 3]));
    }

    #[test]
    fn gamma_compensation_restores_contrast_and_keeps_tones_ordered() {
        for gamma in 100..=200 {
            let gains = print_gains(gamma);
            let values: Vec<_> = (0..256).map(|i| i as f32 * gains[i]).collect();
            assert_eq!(values[0], 0.);
            assert_eq!(values[255], 255.);
            assert!(values.windows(2).all(|pair| pair[0] < pair[1]));
        }
        let gains = print_gains(150);
        let plain_gamma = |v: f32| (v / 255.).powf(1. / 1.5) * 255.;
        assert!(64. * gains[64] < plain_gamma(64.));
        assert!(192. * gains[192] > plain_gamma(192.));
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
        batch.pdf(&mut pdf, 150).unwrap();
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
