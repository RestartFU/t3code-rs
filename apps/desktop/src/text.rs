use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result};
use gpui::{
    point, px, size, Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, FontStyle, GlyphId,
    Hsla, IsZero, LineLayout, MissingGlyphSink, Pixels, PlatformTextSystem, RenderGlyphParams,
    ShapedGlyph, ShapedGlyphs, Size, TextRenderingMode, SUBPIXEL_VARIANTS_X, SUBPIXEL_VARIANTS_Y,
};
use swash::scale::image::{Content, Image};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Format, Vector};

use crate::assets::bundled_font;

pub static ACTIVE: std::sync::OnceLock<Arc<DevicePixelAdvances>> = std::sync::OnceLock::new();

pub fn set_scale(scale: f32) {
    if let Some(text) = ACTIVE.get() {
        text.set_scale(scale);
    }
}

pub struct DevicePixelAdvances {
    inner: Arc<dyn PlatformTextSystem>,
    scale: AtomicU32,
    faces: Mutex<HashMap<FontId, &'static [u8]>>,
    images: Mutex<HashMap<RenderGlyphParams, Image>>,
    context: Mutex<ScaleContext>,
}

impl DevicePixelAdvances {
    pub fn new(inner: Arc<dyn PlatformTextSystem>, scale: f32) -> Self {
        Self {
            inner,
            scale: AtomicU32::new(scale.to_bits()),
            faces: Mutex::default(),
            images: Mutex::default(),
            context: Mutex::new(ScaleContext::new()),
        }
    }

    fn face(&self, font_id: FontId) -> Option<&'static [u8]> {
        self.faces.lock().ok()?.get(&font_id).copied()
    }

    fn render(&self, params: &RenderGlyphParams, bytes: &'static [u8]) -> Option<Image> {
        let font = swash::FontRef::from_index(bytes, 0)?;
        let mut context = self.context.lock().ok()?;
        let mut scaler = context
            .builder(font)
            .size(f32::from(params.font_size) * params.scale_factor)
            .hint(false)
            .build();
        let offset = Vector::new(
            params.subpixel_variant.x as f32 / SUBPIXEL_VARIANTS_X as f32 / params.scale_factor,
            params.subpixel_variant.y as f32 / SUBPIXEL_VARIANTS_Y as f32 / params.scale_factor,
        );
        let glyph = u16::try_from(params.glyph_id.0).ok()?;
        Render::new(&[Source::Bitmap(StrikeWith::ExactSize), Source::Outline])
            .format(Format::Alpha)
            .offset(offset)
            .render(&mut scaler, glyph)
    }

    pub fn set_scale(&self, scale: f32) {
        self.scale.store(scale.to_bits(), Ordering::Relaxed);
    }

    fn scale(&self) -> f32 {
        f32::from_bits(self.scale.load(Ordering::Relaxed))
    }

    fn nominal(&self, font_id: FontId, glyph: GlyphId, font_size: Pixels) -> Option<f32> {
        let units = self.inner.font_metrics(font_id).units_per_em as f32;
        let advance = self.inner.advance(font_id, glyph).ok()?.width;
        Some(advance * f32::from(font_size) / units)
    }
}

pub fn snap_advances(
    layout: &mut LineLayout,
    scale: f32,
    nominal: impl Fn(FontId, GlyphId) -> Option<f32>,
) {
    let positions: Vec<f32> = layout
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter().map(|glyph| f32::from(glyph.position.x)))
        .chain(std::iter::once(f32::from(layout.width)))
        .collect();
    let snap = |value: f32| (value * scale).round() / scale;
    let mut index = 0;
    let mut x = 0.0f32;
    for run in &mut layout.runs {
        let font_id = run.font_id;
        let glyphs: Vec<ShapedGlyph> = std::mem::take(&mut run.glyphs)
            .into_vec()
            .into_iter()
            .map(|mut glyph| {
                let actual = positions[index + 1] - positions[index];
                let advance = match nominal(font_id, glyph.id) {
                    Some(nominal) => snap(nominal) + snap(actual - nominal),
                    None => actual,
                };
                glyph.position.x = px(x);
                x += advance;
                index += 1;
                glyph
            })
            .collect();
        run.glyphs = ShapedGlyphs::from_vec(glyphs);
    }
    layout.width = px(x);
}

impl PlatformTextSystem for DevicePixelAdvances {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.inner.add_fonts(fonts)
    }

    fn set_missing_glyph_sink(&self, sink: Option<Arc<dyn MissingGlyphSink>>) {
        self.inner.set_missing_glyph_sink(sink)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.inner.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        let font_id = self.inner.font_id(descriptor)?;
        let italic = descriptor.style != FontStyle::Normal;
        if let Some(font) = bundled_font(&descriptor.family, descriptor.weight.0, italic) {
            if let Ok(mut faces) = self.faces.lock() {
                faces.insert(font_id, font.bytes);
            }
        }
        Ok(font_id)
    }

    fn prewarm_fonts(&self, font_ids: &[FontId]) {
        self.inner.prewarm_fonts(font_ids)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.inner.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        self.inner.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        self.inner.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.inner.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        let Some(bytes) = self.face(params.font_id).filter(|_| !params.is_emoji) else {
            return self.inner.glyph_raster_bounds(params);
        };
        let Some(image) = self.render(params, bytes) else {
            return Ok(Bounds::default());
        };
        let bounds = Bounds {
            origin: point(image.placement.left.into(), (-image.placement.top).into()),
            size: size(image.placement.width.into(), image.placement.height.into()),
        };
        if !bounds.is_zero() {
            if let Ok(mut images) = self.images.lock() {
                images.insert(params.clone(), image);
            }
        }
        Ok(bounds)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        let Some(bytes) = self.face(params.font_id).filter(|_| !params.is_emoji) else {
            return self.inner.rasterize_glyph(params, raster_bounds);
        };
        let cached = self
            .images
            .lock()
            .ok()
            .and_then(|mut images| images.remove(params));
        let image = match cached {
            Some(image) => image,
            None => self
                .render(params, bytes)
                .context("no glyph image for nonempty raster bounds")?,
        };
        let data = match (image.content, params.subpixel_rendering) {
            (Content::Mask, true) => image.data.iter().flat_map(|&a| [a, a, a, a]).collect(),
            _ => image.data,
        };
        Ok((raster_bounds.size, data))
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let mut layout = self.inner.layout_line(text, font_size, runs);
        snap_advances(&mut layout, self.scale(), |font_id, glyph| {
            self.nominal(font_id, glyph, font_size)
        });
        layout
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        match self.face(font_id) {
            Some(_) => TextRenderingMode::Grayscale,
            None => self.inner.recommended_rendering_mode(font_id, font_size),
        }
    }

    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.inner.glyph_dilation_for_color(color)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, ShapedRun};

    use super::*;

    fn glyph(id: u32, x: f32) -> ShapedGlyph {
        ShapedGlyph {
            id: GlyphId(id),
            position: point(px(x), px(0.)),
            index: id as usize,
            is_emoji: false,
        }
    }

    #[test]
    fn snaps_nominal_advances_and_kerning_separately_to_device_pixels() {
        let mut layout = LineLayout {
            font_size: px(14.),
            width: px(20.8),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs: ShapedGlyphs::from_vec(vec![glyph(1, 0.), glyph(2, 6.9), glyph(3, 13.4)]),
            }],
            ..Default::default()
        };
        snap_advances(&mut layout, 2., |_, glyph| match glyph.0 {
            1 => Some(7.2),
            2 => Some(6.6),
            _ => None,
        });
        let xs: Vec<f32> = layout.runs[0]
            .glyphs
            .iter()
            .map(|glyph| f32::from(glyph.position.x))
            .collect();
        assert_eq!(xs, vec![0., 6.5, 13.]);
        assert!((f32::from(layout.width) - 20.4).abs() < 1e-4);
    }
}
