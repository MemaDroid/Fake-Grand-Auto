// Textures, fonts and procedural art for FGA.
// Optional runtime textures take precedence over the original embedded photos.

use std::collections::BTreeMap;
use std::path::PathBuf;

use image::imageops::FilterType;
use image::RgbaImage;

use crate::assets_loader::{asset_roots, decode_texture, texture};

pub const TEX_SIZE: u32 = 512;

pub const TEX_WHITE: f32 = 0.0;
pub const TEX_ASPHALT: f32 = 1.0;
pub const TEX_SIDEWALK: f32 = 2.0;
pub const TEX_BRICK: f32 = 3.0;
pub const TEX_TOWER: f32 = 4.0;
pub const TEX_MODERN: f32 = 5.0;
pub const TEX_CABIN: f32 = 6.0;
pub const TEX_WINDOW: f32 = 7.0;
pub const TEX_WINDOW2: f32 = 8.0;
pub const TEX_DOOR: f32 = 9.0;
pub const TEX_DOOR2: f32 = 10.0;
pub const TEX_FOLIAGE: f32 = 11.0;
pub const TEX_METAL: f32 = 12.0;
pub const TEX_GRASS: f32 = 13.0;
pub const TEX_WHEEL: f32 = 14.0;
pub const TEX_CAT: f32 = 15.0;
pub const TEX_DOG: f32 = 16.0;
pub const TEX_MICRO: f32 = 17.0;
pub const TEX_SPORTS: f32 = 18.0;
pub const TEX_SUV: f32 = 19.0;
pub const TEX_FACE: f32 = 20.0;
pub const TEX_GLOW: f32 = 21.0;
pub const TEX_SHADOW: f32 = 22.0;
pub const TEX_COUNT: u32 = 23;

pub const IMG_BRICK: &[u8] = include_bytes!("../assets/tex/brick.jpg");
pub const IMG_WHEEL: &[u8] = include_bytes!("../assets/tex/wheel.jpg");
pub const IMG_TOWER: &[u8] = include_bytes!("../assets/tex/tower.jpg");
pub const IMG_MODERN: &[u8] = include_bytes!("../assets/tex/modern.jpg");
pub const IMG_CABIN: &[u8] = include_bytes!("../assets/tex/cabin.jpg");
pub const IMG_WINDOW: &[u8] = include_bytes!("../assets/tex/window.jpg");
pub const IMG_WINDOW2: &[u8] = include_bytes!("../assets/tex/window2.jpg");
pub const IMG_DOOR: &[u8] = include_bytes!("../assets/tex/door.jpg");
pub const IMG_DOOR2: &[u8] = include_bytes!("../assets/tex/door2.jpg");
pub const IMG_CAT: &[u8] = include_bytes!("../assets/tex/cat.jpg");
pub const IMG_DOG: &[u8] = include_bytes!("../assets/tex/dog.jpg");
pub const IMG_MICRO: &[u8] = include_bytes!("../assets/tex/microwave.jpg");
pub const IMG_FACE: &[u8] = include_bytes!("../assets/tex/face.jpg");
pub const IMG_SPORTS: &[u8] = include_bytes!("../assets/tex/sports.jpg");
pub const IMG_SUV: &[u8] = include_bytes!("../assets/tex/suv.jpg");

pub const FONT_UI: &[u8] = include_bytes!("../assets/fonts/Roboto-Regular.ttf");
pub const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/Roboto-Bold.ttf");
pub const FONT_LOGO: &[u8] = include_bytes!("../assets/fonts/Rye-Regular.ttf");

pub struct Layer {
    pub px: Vec<u8>,
    /// aspect-correct uv rect inside the square layer
    pub uv: [f32; 4],
}

pub struct Assets {
    pub layers: Vec<Layer>,
    pub icons: BTreeMap<String, Layer>,
}

const SHOP_ICONS: [&str; 24] = [
    "weapon_pistol", "weapon_smg", "weapon_shotgun", "weapon_rifle", "ammo_refill", "armor",
    "tee_blue", "tee_cream", "hoodie_charcoal", "hoodie_wine", "jeans_indigo", "jeans_black",
    "cargo_olive", "cargo_sand", "no_hat", "cap_red", "cap_navy", "flatcap_brown", "flatcap_gray",
    "skin_porcelain", "skin_peach", "skin_tan", "skin_umber", "skin_ebony",
];

impl Assets {
    pub fn load() -> Assets {
        let roots = asset_roots();
        let surface = |name, fallback: fn() -> Layer| {
            texture(&roots, name, |src| prepare(src, Fit::Cover, Key::None, 0.0))
                .unwrap_or_else(fallback)
        };
        let building = |name, bytes, fit, style| {
            photo(&roots, name, bytes, fit, Key::None, None, || gen_building(style))
        };
        let sprite = |name, bytes, crop, style| {
            photo(&roots, name, bytes, Fit::Fit, Key::White, crop, || gen_icon(style))
        };
        let layers = vec![
            // White is the shared tint/geometry layer, including road markings.
            plain(255, 255, 255),
            surface("asphalt", gen_asphalt),
            surface("sidewalk", gen_sidewalk),
            building("brick", IMG_BRICK, Fit::Tile, Building::Brick),
            building("tower", IMG_TOWER, Fit::Cover, Building::Tower),
            building("modern", IMG_MODERN, Fit::Cover, Building::Modern),
            building("cabin", IMG_CABIN, Fit::Cover, Building::Cabin),
            building("window", IMG_WINDOW, Fit::Cover, Building::Window),
            building("window2", IMG_WINDOW2, Fit::Cover, Building::Window2),
            building("door", IMG_DOOR, Fit::Cover, Building::Door),
            building("door2", IMG_DOOR2, Fit::Cover, Building::Door2),
            surface("foliage", gen_foliage),
            surface("metal", gen_metal),
            surface("grass", gen_grass),
            sprite("wheel", IMG_WHEEL, None, Icon::Wheel),
            sprite("cat", IMG_CAT, None, Icon::Cat),
            sprite("dog", IMG_DOG, None, Icon::Dog),
            sprite("microwave", IMG_MICRO, None, Icon::Microwave),
            photo(&roots, "sports", IMG_SPORTS, Fit::Cover, Key::None, None, || gen_icon(Icon::Sports)),
            photo(&roots, "suv", IMG_SUV, Fit::Cover, Key::None, None, || gen_icon(Icon::Suv)),
            sprite("face", IMG_FACE, Some([0.16, 0.0, 0.84, 0.78]), Icon::Face),
            surface("glow", || gen_glow(Color(255, 236, 190))),
            surface("shadow", gen_shadow),
        ];
        debug_assert_eq!(layers.len() as u32, TEX_COUNT);
        let icons = SHOP_ICONS.iter().filter_map(|&name| {
            let layer = texture(&roots, &format!("icons/{name}"), |src| prepare(src, Fit::Fit, Key::None, 0.02))?;
            Some((name.to_owned(), layer))
        }).collect();
        Assets { layers, icons }
    }

    pub fn uv(&self, layer: f32) -> [f32; 4] {
        self.layers[layer as usize].uv
    }

    /// Build the mip chain for a layer (alpha weighted box filter).
    pub fn mips(&self, layer: usize) -> Vec<(u32, u32, Vec<u8>)> {
        let mut out = Vec::new();
        let mut w = TEX_SIZE;
        let mut cur = self.layers[layer].px.clone();
        out.push((w, w, cur.clone()));
        while w > 1 {
            let nw = w / 2;
            let mut next = vec![0u8; (nw * nw * 4) as usize];
            for y in 0..nw as usize {
                for x in 0..nw as usize {
                    let mut acc = [0u32; 4];
                    let mut wa = 0u32;
                    for dy in 0..2 {
                        for dx in 0..2 {
                            let sx = x * 2 + dx;
                            let sy = y * 2 + dy;
                            let o = (sy * w as usize + sx) * 4;
                            let a = cur[o + 3] as u32;
                            acc[0] += cur[o] as u32 * a;
                            acc[1] += cur[o + 1] as u32 * a;
                            acc[2] += cur[o + 2] as u32 * a;
                            acc[3] += a;
                            wa += a;
                        }
                    }
                    let o = (y * nw as usize + x) * 4;
                    let a = acc[3] / 4;
                    if wa > 0 {
                        next[o] = (acc[0] / wa) as u8;
                        next[o + 1] = (acc[1] / wa) as u8;
                        next[o + 2] = (acc[2] / wa) as u8;
                    }
                    next[o + 3] = a.min(255) as u8;
                }
            }
            out.push((nw, nw, next.clone()));
            cur = next;
            w = nw;
        }
        out
    }
}

#[derive(Clone, Copy)]
pub enum Fit {
    Cover,
    Fit,
    Tile,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Key {
    None,
    White,
}

fn plain(r: u8, g: u8, b: u8) -> Layer {
    let mut px = vec![0u8; (TEX_SIZE * TEX_SIZE * 4) as usize];
    for p in px.chunks_exact_mut(4) {
        p[0] = r;
        p[1] = g;
        p[2] = b;
        p[3] = 255;
    }
    Layer { px, uv: [0.0, 0.0, 1.0, 1.0] }
}

fn fit_image(src: &RgbaImage, fit: Fit, margin: f32) -> (RgbaImage, [f32; 4]) {
    let sw = src.width() as f32;
    let sh = src.height() as f32;
    let max = TEX_SIZE as f32 * (1.0 - margin * 2.0);
    let (dw, dh) = match fit {
        Fit::Cover => (max, max),
        Fit::Fit | Fit::Tile => {
            if sw / sh > 1.0 {
                (max, max * sh / sw)
            } else {
                (max * sw / sh, max)
            }
        }
    };
    let (dw, dh) = (dw.max(1.0) as u32, dh.max(1.0) as u32);
    let resized = image::imageops::resize(src, dw, dh, FilterType::Triangle);
    if (dw, dh) == (TEX_SIZE, TEX_SIZE) {
        return (resized, [0.0, 0.0, 1.0, 1.0]);
    }
    let mut canvas = RgbaImage::new(TEX_SIZE, TEX_SIZE);
    let ox = (TEX_SIZE - dw) / 2;
    let oy = (TEX_SIZE - dh) / 2;
    image::imageops::replace(&mut canvas, &resized, ox.into(), oy.into());
    let uv = [ox, oy, ox + dw, oy + dh].map(|p| p as f32 / TEX_SIZE as f32);
    (canvas, uv)
}

fn key_white(img: &mut RgbaImage) {
    for p in img.pixels_mut() {
        let mn = p[0].min(p[1]).min(p[2]) as f32;
        let a = ((240.0 - mn) * 6.0).clamp(0.0, 255.0);
        p[3] = (p[3] as f32 * a / 255.0) as u8;
    }
}

fn prepare(src: RgbaImage, fit: Fit, key: Key, margin: f32) -> Option<Layer> {
    // Preserve authored alpha; only use the legacy white key on opaque photos.
    let needs_key = key == Key::White && src.pixels().all(|p| p[3] == 255);
    let (mut img, uv) = fit_image(&src, fit, margin);
    if needs_key {
        key_white(&mut img);
    }
    img.pixels().any(|p| p[3] != 0).then(|| Layer { px: img.into_raw(), uv })
}

fn photo(
    roots: &[PathBuf],
    name: &str,
    embedded: &[u8],
    fit: Fit,
    key: Key,
    crop: Option<[f32; 4]>,
    fallback: impl FnOnce() -> Layer,
) -> Layer {
    texture(roots, name, |src| {
        // Overrides for fitted sprites are already framed (including `face`).
        // Materials/cards fill their layer because existing mesh UVs can sample all of it.
        let (fit, margin) = if matches!(fit, Fit::Fit) { (fit, 0.02) } else { (Fit::Cover, 0.0) };
        prepare(src, fit, key, margin)
    })
    .or_else(|| {
        let mut src = decode_texture(embedded)?;
        let mut margin = 0.02;
        if let Some([left, top, right, bottom]) = crop {
            let x = (left * src.width() as f32) as u32;
            let y = (top * src.height() as f32) as u32;
            let w = (((right - left) * src.width() as f32) as u32).clamp(1, src.width() - x);
            let h = (((bottom - top) * src.height() as f32) as u32).clamp(1, src.height() - y);
            src = image::imageops::crop_imm(&src, x, y, w, h).to_image();
            margin = 0.03;
        }
        prepare(src, fit, key, margin)
    })
    .unwrap_or_else(fallback)
}

// ---------- tiny seeded noise ----------

pub struct Noise(u32);

impl Noise {
    pub fn new(seed: u32) -> Self {
        Noise(seed.wrapping_mul(747796405).wrapping_add(2891336453))
    }
    pub fn next_f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 & 0xffffff) as f32 / 0xffffff as f32
    }
    fn hash(x: i32, y: i32, seed: u32) -> f32 {
        let mut h = (x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263) ^ seed;
        h = (h ^ (h >> 13)).wrapping_mul(1274126177);
        (h & 0xffff) as f32 / 65535.0
    }
    pub fn value(&self, x: f32, y: f32, seed: u32) -> f32 {
        let xi = x.floor() as i32;
        let yi = y.floor() as i32;
        let xf = x - xi as f32;
        let yf = y - yi as f32;
        let u = xf * xf * (3.0 - 2.0 * xf);
        let v = yf * yf * (3.0 - 2.0 * yf);
        let a = Self::hash(xi, yi, seed);
        let b = Self::hash(xi + 1, yi, seed);
        let c = Self::hash(xi, yi + 1, seed);
        let d = Self::hash(xi + 1, yi + 1, seed);
        let ab = a + (b - a) * u;
        let cd = c + (d - c) * u;
        ab + (cd - ab) * v
    }
    pub fn fbm(&self, x: f32, y: f32, oct: u32, seed: u32) -> f32 {
        let mut f = 0.0;
        let mut amp = 0.5;
        let mut px = x;
        let mut py = y;
        for i in 0..oct {
            f += self.value(px, py, seed.wrapping_add(i * 131)) * amp;
            amp *= 0.5;
            px *= 2.0;
            py *= 2.0;
        }
        f
    }
}

pub struct Color(pub u8, pub u8, pub u8);

fn gen_asphalt() -> Layer {
    let n = Noise::new(7);
    let mut img = RgbaImage::new(TEX_SIZE, TEX_SIZE);
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let fx = x as f32 / 32.0;
            let fy = y as f32 / 32.0;
            let big = n.fbm(fx * 0.25, fy * 0.25, 3, 11);
            let grain = Noise::hash(x as i32, y as i32, 99);
            let v = 30.0 + big * 22.0 + grain * 16.0;
            let mut c = [v as u8, (v + 1.5) as u8, (v + 3.5) as u8, 255];
            // cracks
            let cr = n.fbm(fx * 0.12 + 5.0, fy * 0.12, 2, 51);
            if (cr - 0.5).abs() < 0.012 {
                c[0] = c[0].saturating_sub(14);
                c[1] = c[1].saturating_sub(14);
                c[2] = c[2].saturating_sub(12);
            }
            img.get_pixel_mut(x, y).0 = c;
        }
    }
    Layer { px: img.into_raw(), uv: [0.0, 0.0, 1.0, 1.0] }
}

fn gen_sidewalk() -> Layer {
    let n = Noise::new(19);
    let mut img = RgbaImage::new(TEX_SIZE, TEX_SIZE);
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let grain = Noise::hash(x as i32, y as i32, 5) * 12.0;
            let dirt = n.fbm(x as f32 / 40.0, y as f32 / 40.0, 3, 8) * 22.0;
            let v = 128.0 + grain - dirt;
            let cell = 64;
            let gx = x % cell;
            let gy = y % cell;
            let line = if gx < 2 || gy < 2 { 26.0 } else { 0.0 };
            let mut c = [v as u8, v as u8, (v - 3.0) as u8, 255];
            c[0] = c[0].saturating_sub(line as u8);
            c[1] = c[1].saturating_sub(line as u8);
            c[2] = c[2].saturating_sub(line as u8);
            img.get_pixel_mut(x, y).0 = c;
        }
    }
    Layer { px: img.into_raw(), uv: [0.0, 0.0, 1.0, 1.0] }
}

fn gen_foliage() -> Layer {
    let n = Noise::new(31);
    let mut img = RgbaImage::new(TEX_SIZE, TEX_SIZE);
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let f = n.fbm(x as f32 / 24.0, y as f32 / 24.0, 4, 3);
            let g = 44.0 + f * 70.0;
            let r = 24.0 + f * 44.0;
            let b = 18.0 + f * 26.0;
            img.get_pixel_mut(x, y).0 = [r as u8, g as u8, b as u8, 255];
        }
    }
    Layer { px: img.into_raw(), uv: [0.0, 0.0, 1.0, 1.0] }
}

fn gen_grass() -> Layer {
    let n = Noise::new(47);
    let mut img = RgbaImage::new(TEX_SIZE, TEX_SIZE);
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let f = n.fbm(x as f32 / 30.0, y as f32 / 30.0, 3, 13);
            let grain = Noise::hash(x as i32, y as i32, 7);
            let g = 56.0 + f * 42.0 + grain * 10.0;
            img.get_pixel_mut(x, y).0 = [(g * 0.55) as u8, g as u8, (g * 0.38) as u8, 255];
        }
    }
    Layer { px: img.into_raw(), uv: [0.0, 0.0, 1.0, 1.0] }
}

fn gen_metal() -> Layer {
    let mut img = RgbaImage::new(TEX_SIZE, TEX_SIZE);
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let streak = Noise::hash(x as i32 / 3, y as i32, 21) * 18.0;
            let v = 112.0 + streak;
            img.get_pixel_mut(x, y).0 = [v as u8, (v + 3.0) as u8, (v + 8.0) as u8, 255];
        }
    }
    Layer { px: img.into_raw(), uv: [0.0, 0.0, 1.0, 1.0] }
}

fn gen_glow(c: Color) -> Layer {
    let mut img = RgbaImage::new(TEX_SIZE, TEX_SIZE);
    let half = TEX_SIZE as f32 / 2.0;
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let dx = (x as f32 - half) / half;
            let dy = (y as f32 - half) / half;
            let r = (dx * dx + dy * dy).sqrt().min(1.0);
            let a = (1.0 - r).powf(2.4);
            img.get_pixel_mut(x, y).0 = [c.0, c.1, c.2, (a * 255.0) as u8];
        }
    }
    Layer { px: img.into_raw(), uv: [0.0, 0.0, 1.0, 1.0] }
}

fn gen_shadow() -> Layer {
    let mut img = RgbaImage::new(TEX_SIZE, TEX_SIZE);
    let half = TEX_SIZE as f32 / 2.0;
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let dx = (x as f32 - half) / half;
            let dy = (y as f32 - half) / half;
            let r = (dx * dx + dy * dy).sqrt().min(1.0);
            let a = (1.0 - r).powf(1.6);
            img.get_pixel_mut(x, y).0 = [6, 6, 10, (a * 170.0) as u8];
        }
    }
    Layer { px: img.into_raw(), uv: [0.0, 0.0, 1.0, 1.0] }
}

#[derive(Clone, Copy)]
enum Building {
    Brick,
    Tower,
    Modern,
    Cabin,
    Window,
    Window2,
    Door,
    Door2,
}

fn gen_building(style: Building) -> Layer {
    use Building::*;
    let img = RgbaImage::from_fn(TEX_SIZE, TEX_SIZE, |x, y| {
        let [r, g, b]: [u8; 3] = match style {
            Brick => {
                let row = y / 32;
                let bx = (x + row % 2 * 32) / 64;
                if y % 32 < 3 || (x + row % 2 * 32) % 64 < 3 {
                    [137, 127, 115]
                } else {
                    let v = (Noise::hash(bx as i32, row as i32, 81) * 34.0) as u8;
                    [126 + v, 53 + v / 2, 39 + v / 3]
                }
            }
            Tower | Modern => {
                let width = if matches!(style, Tower) { 64 } else { 128 };
                if x % width < width / 6 || y % 64 < 9 {
                    if matches!(style, Tower) { [129, 120, 106] } else { [93, 112, 121] }
                } else if (x / width + 3 * (y / 64)) % 7 == 0 {
                    [160, 143, 105]
                } else {
                    [43, 67, 79]
                }
            }
            Cabin => if y % 64 < 4 { [72, 45, 32] } else { [139, 102, 66] },
            Window | Window2 => {
                let frame = if matches!(style, Window) { [142, 133, 115] } else { [91, 109, 115] };
                if x < 30 || x >= TEX_SIZE - 30 || y < 30 || y >= TEX_SIZE - 30 || x.abs_diff(TEX_SIZE / 2) < 12 || y.abs_diff(TEX_SIZE / 2) < 12 {
                    frame
                } else if (x + y) % 192 < 18 {
                    [100, 134, 143]
                } else {
                    [46, 71, 86]
                }
            }
            Door | Door2 => {
                let wood = if matches!(style, Door) { [119, 77, 52] } else { [55, 91, 90] };
                if x < 22 || x >= TEX_SIZE - 22 || y < 18 || y % 164 < 5 || x.abs_diff(TEX_SIZE / 2) < 4 {
                    [51, 47, 43]
                } else if x.abs_diff(411).pow(2) + y.abs_diff(283).pow(2) < 120 {
                    [187, 151, 83]
                } else {
                    wood
                }
            }
        };
        let grain = (Noise::hash(x as i32, y as i32, 91) * 11.0) as u8;
        image::Rgba([r + grain, g + grain, b + grain, 255])
    });
    Layer { px: img.into_raw(), uv: [0.0, 0.0, 1.0, 1.0] }
}

#[derive(Clone, Copy)]
enum Icon {
    Wheel,
    Cat,
    Dog,
    Microwave,
    Sports,
    Suv,
    Face,
}

fn gen_icon(style: Icon) -> Layer {
    use Icon::*;
    let img = RgbaImage::from_fn(TEX_SIZE, TEX_SIZE, |x, y| {
        let x = (x as f32 + 0.5) / TEX_SIZE as f32;
        let y = (y as f32 + 0.5) / TEX_SIZE as f32;
        let oval = |cx, cy, rx, ry| {
            let dx: f32 = (x - cx) / rx;
            let dy: f32 = (y - cy) / ry;
            dx * dx + dy * dy <= 1.0
        };
        let rect = |l, t, r, b| x >= l && x <= r && y >= t && y <= b;
        let clear = [0, 0, 0, 0];
        let dark = [24, 26, 31, 255];
        let glass = [117, 164, 183, 255];
        let pixel = match style {
            Wheel if oval(0.5, 0.5, 0.075, 0.075) => dark,
            Wheel if oval(0.5, 0.5, 0.28, 0.28) => {
                let angle = (y - 0.5).atan2(x - 0.5);
                if (angle * 5.0).cos() > 0.67 { [107, 113, 122, 255] } else { [190, 195, 201, 255] }
            }
            Wheel if oval(0.5, 0.5, 0.46, 0.46) => dark,
            Cat | Dog => {
                let cat = matches!(style, Cat);
                let fur = if cat { [222, 148, 69, 255] } else { [153, 108, 75, 255] };
                let ear = if cat {
                    y > 0.12 && y < 0.43 && ((x - 0.27).abs().min((x - 0.73).abs()) < (y - 0.12) * 0.58)
                } else {
                    oval(0.21, 0.47, 0.13, 0.22) || oval(0.79, 0.47, 0.13, 0.22)
                };
                if oval(0.37, 0.52, 0.033, 0.047) || oval(0.63, 0.52, 0.033, 0.047) || oval(0.5, 0.64, 0.052, 0.032) {
                    dark
                } else if oval(0.5, 0.66, 0.17, 0.094) {
                    [237, 194, 147, 255]
                } else if oval(0.5, 0.54, 0.32, 0.28) || ear {
                    fur
                } else {
                    clear
                }
            }
            Microwave if rect(0.15, 0.33, 0.66, 0.66) => dark,
            Microwave if rect(0.75, 0.35, 0.86, 0.42) => glass,
            Microwave if oval(0.8, 0.57, 0.049, 0.049) => dark,
            Microwave if rect(0.08, 0.25, 0.92, 0.75) => [149, 156, 157, 255],
            Sports | Suv => {
                let sports = matches!(style, Sports);
                let roof = if sports { 0.39 } else { 0.27 };
                if oval(0.25, 0.67, 0.09, 0.09) || oval(0.75, 0.67, 0.09, 0.09) {
                    dark
                } else if rect(0.3, roof + 0.025, 0.69, 0.49) {
                    glass
                } else if oval(0.5, 0.59, 0.44, 0.12) || rect(0.27, roof, 0.72, 0.58) {
                    if sports { [200, 62, 71, 255] } else { [117, 145, 88, 255] }
                } else if y > 0.69 {
                    [49, 50, 57, 255]
                } else {
                    [66, 83, 108, 255]
                }
            }
            Face if oval(0.4, 0.48, 0.025, 0.025) || oval(0.6, 0.48, 0.025, 0.025) || oval(0.5, 0.66, 0.065, 0.014) => dark,
            Face if y > 0.35 && oval(0.5, 0.51, 0.26, 0.35) => [211, 167, 133, 255],
            Face if oval(0.5, 0.37, 0.27, 0.24) => [68, 46, 37, 255],
            _ => clear,
        };
        image::Rgba(pixel)
    });
    Layer { px: img.into_raw(), uv: [0.0, 0.0, 1.0, 1.0] }
}

/// Load an authored alpha mask, or generate the circular minimap mask as before.
pub fn minimap_mask(size: u32) -> Vec<u8> {
    if size == 0 {
        return Vec::new();
    }
    if let Some(px) = texture(&asset_roots(), "minimap_mask", |img| {
        (img.pixels().any(|p| p[3] < 255) && img.pixels().any(|p| p[3] > 0))
            .then(|| image::imageops::resize(&img, size, size, FilterType::Triangle).into_raw())
    }) {
        return px;
    }
    let mut px = vec![0u8; (size * size * 4) as usize];
    let half = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - half) / half;
            let dy = (y as f32 + 0.5 - half) / half;
            let r = (dx * dx + dy * dy).sqrt();
            let o = ((y * size + x) * 4) as usize;
            // outside the circle -> opaque, inside -> transparent with soft rim
            let a = ((r - 0.985) * 120.0).clamp(0.0, 1.0);
            px[o] = 8;
            px[o + 1] = 9;
            px[o + 2] = 12;
            px[o + 3] = (a * 255.0) as u8;
        }
    }
    px
}
