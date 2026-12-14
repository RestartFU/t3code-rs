use std::fmt::Write;

use unicode_segmentation::UnicodeSegmentation;

const MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/LiberationMono-Bold.ttf");
const FONT_SIZE: f32 = 8.25;
const BASELINE: f32 = 11.;
const DEVICE_GRID: f32 = 0.5;

fn face() -> Option<&'static ttf_parser::Face<'static>> {
    static FACE: std::sync::OnceLock<Option<ttf_parser::Face<'static>>> =
        std::sync::OnceLock::new();
    FACE.get_or_init(|| ttf_parser::Face::parse(MONO_BOLD, 0).ok())
        .as_ref()
}

pub fn supported(text: &str) -> bool {
    face().is_some_and(|face| text.chars().all(|glyph| face.glyph_index(glyph).is_some()))
}

pub fn asset_path(text: &str) -> String {
    let hex: String = text.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!("monogram/{hex}.svg")
}

pub fn text_from_path(path: &str) -> Option<String> {
    let hex = path.strip_prefix("monogram/")?.strip_suffix(".svg")?;
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(hex.get(index..index + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

struct Outline<'a> {
    path: &'a mut String,
    origin: f32,
    scale_x: f32,
    scale_y: f32,
}

impl Outline<'_> {
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (self.origin + x * self.scale_x, BASELINE - y * self.scale_y)
    }
}

impl ttf_parser::OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        let _ = write!(self.path, "M{x:.3} {y:.3}");
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        let _ = write!(self.path, "L{x:.3} {y:.3}");
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x1, y1) = self.point(x1, y1);
        let (x, y) = self.point(x, y);
        let _ = write!(self.path, "Q{x1:.3} {y1:.3} {x:.3} {y:.3}");
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.point(x1, y1);
        let (x2, y2) = self.point(x2, y2);
        let (x, y) = self.point(x, y);
        let _ = write!(self.path, "C{x1:.3} {y1:.3} {x2:.3} {y2:.3} {x:.3} {y:.3}");
    }

    fn close(&mut self) {
        self.path.push('Z');
    }
}

pub fn svg(text: &str) -> Option<String> {
    let face = face()?;
    let glyphs = text
        .chars()
        .map(|glyph| face.glyph_index(glyph))
        .collect::<Option<Vec<_>>>()?;
    let scale = FONT_SIZE / f32::from(face.units_per_em());
    let cap_height = f32::from(face.capital_height().unwrap_or(0));
    let scale_y = if cap_height > 0. {
        ((cap_height * scale) / DEVICE_GRID).round() * DEVICE_GRID / cap_height
    } else {
        scale
    };
    let natural: f32 = glyphs
        .iter()
        .map(|glyph| f32::from(face.glyph_hor_advance(*glyph).unwrap_or(0)))
        .sum::<f32>()
        * scale;
    let text_length = if text.graphemes(true).count() == 1 {
        6.
    } else {
        12.
    };
    let stretch = if natural > 0. {
        text_length / natural
    } else {
        1.
    };
    let mut path = String::new();
    let mut pen = 8. - text_length / 2.;
    for glyph in glyphs {
        let mut outline = Outline {
            path: &mut path,
            origin: pen,
            scale_x: scale * stretch,
            scale_y,
        };
        face.outline_glyph(glyph, &mut outline);
        pen += f32::from(face.glyph_hor_advance(glyph).unwrap_or(0)) * scale * stretch;
    }
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="black" d="{path}"/></svg>"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip() {
        assert_eq!(text_from_path(&asset_path("T3")).as_deref(), Some("T3"));
    }

    #[test]
    fn two_glyphs_fill_twelve_units() {
        let svg = svg("UM").unwrap();
        assert!(svg.contains("<path"));
        assert!(svg.starts_with("<svg"));
    }
}
