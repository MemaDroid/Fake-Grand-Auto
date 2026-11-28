// Font rasterization into a glyph atlas (ab_glyph) for the UI layer.

use ab_glyph::{Font as _, FontArc, GlyphId, PxScale, ScaleFont};
use std::collections::HashMap;

pub const ATLAS: u32 = 1024;

pub struct Glyph {
    pub uv: [f32; 4],
    pub size: [f32; 2],
    pub offset: [f32; 2],
    pub advance: f32,
}

pub struct Font {
    pub font: FontArc,
    pub atlas: Vec<u8>,
    glyphs: HashMap<(char, u32), Glyph>,
    shelf_x: u32,
    shelf_y: u32,
    shelf_h: u32,
    pub dirty: bool,
}

impl Font {
    pub fn new(bytes: &'static [u8]) -> Result<Font, &'static str> {
        let font = FontArc::try_from_slice(bytes).map_err(|_| "не удалось загрузить шрифт")?;
        Ok(Font {
            font,
            atlas: vec![0; (ATLAS * ATLAS * 4) as usize],
            glyphs: HashMap::new(),
            shelf_x: 2,
            shelf_y: 2,
            shelf_h: 0,
            dirty: true,
        })
    }

    fn bucket(size: f32) -> u32 {
        match size {
            s if s <= 13.0 => 14,
            s if s <= 17.0 => 18,
            s if s <= 21.0 => 22,
            s if s <= 26.0 => 28,
            s if s <= 33.0 => 36,
            s if s <= 42.0 => 46,
            s if s <= 56.0 => 58,
            s if s <= 76.0 => 78,
            s if s <= 120.0 => 122,
            _ => 168,
        }
    }

    pub fn bucket_pub(size: f32) -> f32 {
        Self::bucket(size) as f32
    }

    pub fn glyph(&mut self, ch: char, size: f32) -> Option<&Glyph> {
        let bucket = Self::bucket(size);
        let key = (ch, bucket);
        if self.glyphs.contains_key(&key) {
            return self.glyphs.get(&key);
        }
        self.raster(ch, bucket as f32)?;
        self.glyphs.get(&key)
    }

    fn raster(&mut self, ch: char, px: f32) -> Option<()> {
        let scaled = self.font.as_scaled(PxScale::from(px));
        let gid: GlyphId = self.font.glyph_id(ch);
        let advance = scaled.h_advance(gid);
        let mut glyph = scaled.scaled_glyph(ch);
        glyph.position = ab_glyph::point(0.0, scaled.ascent());
        let outlined = match self.font.outline_glyph(glyph) {
            Some(o) => o,
            None => {
                self.glyphs.insert(
                    (ch, px as u32),
                    Glyph { uv: [0.0, 0.0, 0.0, 0.0], size: [0.0, 0.0], offset: [0.0, 0.0], advance },
                );
                return Some(());
            }
        };
        let bounds = outlined.px_bounds();
        let gw = bounds.width().ceil() as u32 + 2;
        let gh = bounds.height().ceil() as u32 + 2;
        if self.shelf_x + gw >= ATLAS {
            self.shelf_x = 2;
            self.shelf_y += self.shelf_h + 2;
            self.shelf_h = 0;
        }
        if self.shelf_y + gh >= ATLAS {
            return None;
        }
        let ox = self.shelf_x;
        let oy = self.shelf_y;
        outline_raster(&outlined, &mut self.atlas, ox + 1, oy + 1);
        self.shelf_x += gw + 2;
        self.shelf_h = self.shelf_h.max(gh);
        self.dirty = true;
        self.glyphs.insert(
            (ch, px as u32),
            Glyph {
                uv: [
                    ox as f32 / ATLAS as f32,
                    oy as f32 / ATLAS as f32,
                    (ox + gw) as f32 / ATLAS as f32,
                    (oy + gh) as f32 / ATLAS as f32,
                ],
                size: [gw as f32, gh as f32],
                offset: [bounds.min.x - 1.0, bounds.min.y - 1.0],
                advance,
            },
        );
        Some(())
    }

    pub fn measure(&mut self, text: &str, size: f32) -> f32 {
        let bucket = Self::bucket(size) as f32;
        let mut w = 0.0;
        let scale = size / bucket;
        let mut prev: Option<GlyphId> = None;
        for ch in text.chars() {
            let gid = self.font.glyph_id(ch);
            if let Some(p) = prev {
                w += self.font.as_scaled(PxScale::from(bucket)).kern(p, gid) * scale;
            }
            if let Some(g) = self.glyph(ch, size) {
                w += g.advance * scale;
            }
            prev = Some(gid);
        }
        w
    }
}

fn outline_raster(g: &ab_glyph::OutlinedGlyph, atlas: &mut [u8], ox: u32, oy: u32) {
    g.draw(|x, y, cov| {
        let px = ox + x;
        let py = oy + y;
        if px >= ATLAS || py >= ATLAS {
            return;
        }
        let o = ((py * ATLAS + px) * 4) as usize;
        let c = (cov * 255.0) as u8;
        if c > atlas[o + 3] {
            atlas[o] = 255;
            atlas[o + 1] = 255;
            atlas[o + 2] = 255;
            atlas[o + 3] = c;
        }
    });
}

/// Pre-rasterize a glyph set so text never hitches mid-game.
pub fn prewarm(font: &mut Font, size: f32, chars: &str) {
    for ch in chars.chars() {
        font.glyph(ch, size);
    }
}
