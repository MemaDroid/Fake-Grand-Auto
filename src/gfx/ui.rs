// Immediate-mode 2D UI renderer: rects, gradients, sprites, vector shapes and text.
// Batched by texture + scissor rect, single pipeline, drawn into the composite target.

use ab_glyph::{Font as _, ScaleFont};
use std::collections::BTreeMap;

use super::text::{self, Font};
use crate::assets as A;

pub const LOGICAL_W: f32 = 1280.0;
pub const LOGICAL_H: f32 = 720.0;

pub const FONT_UI: usize = 0;
pub const FONT_BOLD: usize = 1;
pub const FONT_LOGO: usize = 2;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UiVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub col: [f32; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct UiTex(pub u32);

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub struct UiSprite {
    pub tex: UiTex,
    pub uv: [f32; 4],
}

struct UiTexture {
    tex: wgpu::Texture,
    bg: wgpu::BindGroup,
    w: u32,
    h: u32,
}

struct Batch {
    tex: u32,
    start: u32,
    count: u32,
    scissor: [u32; 4],
}

pub struct UiRenderer {
    pipeline: wgpu::RenderPipeline,
    ubuf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    tex_bgl: wgpu::BindGroupLayout,
    textures: Vec<UiTexture>,
    verts: Vec<UiVertex>,
    batches: Vec<Batch>,
    cur_tex: u32,
    cur_start: u32,
    cur_scissor: [u32; 4],
    vbuf: Option<wgpu::Buffer>,
    vbuf_cap: u64,
    pub fonts: Vec<Font>,
    font_tex: [u32; 3],
    pub white: UiTex,
    pub map_tex: Option<UiTex>,
    pub mask: UiTex,
    pub sports: UiTex,
    pub suv: UiTex,
    pub cat: UiTex,
    pub dog: UiTex,
    pub micro: UiTex,
    pub face: UiTex,
    pub shop_icons: BTreeMap<String, UiSprite>,
    scale: [f32; 2],
    size: [f32; 2],
}

fn shader() -> &'static str {
    r#"
struct U { screen: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct V {
  @location(0) pos: vec2<f32>,
  @location(1) uv: vec2<f32>,
  @location(2) col: vec4<f32>,
};
struct O {
  @builtin(position) p: vec4<f32>,
  @location(0) uv: vec2<f32>,
  @location(1) col: vec4<f32>,
};

@vertex fn vs_main(v: V) -> O {
  var o: O;
  let px = v.pos * u.screen.zw;
  o.p = vec4<f32>(px.x / u.screen.x * 2.0 - 1.0, 1.0 - px.y / u.screen.y * 2.0, 0.0, 1.0);
  o.uv = v.uv;
  o.col = v.col;
  return o;
}

@fragment fn fs_main(i: O) -> @location(0) vec4<f32> {
  let s = textureSample(tex, samp, i.uv);
  return vec4<f32>(s.rgb * i.col.rgb, s.a * i.col.a);
}
"#
}

impl UiRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, assets: &A::Assets) -> Result<UiRenderer, &'static str> {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui shader"),
            source: wgpu::ShaderSource::Wgsl(shader().into()),
        });

        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui ubo"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ui tex layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ui pipeline layout"),
            bind_group_layouts: &[&tex_bgl],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ui pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<UiVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 8, shader_location: 1 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16, shader_location: 2 },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ui sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let mut fonts = vec![
            Font::new(A::FONT_UI)?,
            Font::new(A::FONT_BOLD)?,
            Font::new(A::FONT_LOGO)?,
        ];
        let warm = "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдеёжзийклмнопрстуфхцчшщъыьэюя0123456789$.,:;!?()-—/«»%+*#№";
        for (i, size) in [(0, 16.0f32), (0, 22.0), (0, 30.0), (0, 40.0), (1, 16.0), (1, 22.0), (1, 30.0), (1, 40.0)] {
            text::prewarm(&mut fonts[i], size, warm);
        }
        text::prewarm(&mut fonts[2], 168.0, "FGA");
        text::prewarm(&mut fonts[2], 78.0, "FAKE GRAND AUTO");

        let mut r = UiRenderer {
            pipeline,
            ubuf,
            sampler,
            tex_bgl,
            textures: Vec::new(),
            verts: Vec::with_capacity(65536),
            batches: Vec::new(),
            cur_tex: u32::MAX,
            cur_start: 0,
            cur_scissor: [0, 0, 1, 1],
            vbuf: None,
            vbuf_cap: 0,
            fonts,
            font_tex: [0; 3],
            white: UiTex(0),
            map_tex: None,
            mask: UiTex(0),
            sports: UiTex(0),
            suv: UiTex(0),
            cat: UiTex(0),
            dog: UiTex(0),
            micro: UiTex(0),
            face: UiTex(0),
            shop_icons: BTreeMap::new(),
            scale: [1.0, 1.0],
            size: [1280.0, 720.0],
        };

        let white_px = [255u8, 255, 255, 255];
        r.white = r.add_tex(device, queue, 1, 1, &white_px, false);
        r.mask = r.add_tex(device, queue, 512, 512, &A::minimap_mask(512), false);
        let upload_photo = |idx: f32, r: &mut UiRenderer| -> UiTex {
            let l = &assets.layers[idx as usize];
            r.add_tex(device, queue, A::TEX_SIZE, A::TEX_SIZE, &l.px, true)
        };
        r.sports = upload_photo(A::TEX_SPORTS, &mut r);
        r.suv = upload_photo(A::TEX_SUV, &mut r);
        r.cat = upload_photo(A::TEX_CAT, &mut r);
        r.dog = upload_photo(A::TEX_DOG, &mut r);
        r.micro = upload_photo(A::TEX_MICRO, &mut r);
        r.face = upload_photo(A::TEX_FACE, &mut r);
        for (name, layer) in &assets.icons {
            let tex = r.add_tex(device, queue, A::TEX_SIZE, A::TEX_SIZE, &layer.px, true);
            r.shop_icons.insert(name.clone(), UiSprite { tex, uv: layer.uv });
        }
        for i in 0..3 {
            let px = r.fonts[i].atlas.clone();
            let t = r.add_tex(device, queue, text::ATLAS, text::ATLAS, &px, false);
            r.font_tex[i] = t.0;
        }
        Ok(r)
    }

    pub fn add_tex(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        w: u32,
        h: u32,
        px: &[u8],
        srgb: bool,
    ) -> UiTex {
        let format = if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm };
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::ImageCopyTexture { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            px,
            wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            size,
        );
        let view = tex.create_view(&Default::default());
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui tex bg"),
            layout: &self.tex_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        self.textures.push(UiTexture { tex, bg, w, h });
        UiTex(self.textures.len() as u32 - 1)
    }

    pub fn set_map(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, px: &[u8]) {
        self.map_tex = Some(self.add_tex(device, queue, w, h, px, true));
    }

    pub fn begin(&mut self, w: u32, h: u32) {
        self.size = [w as f32, h as f32];
        self.scale = [w as f32 / LOGICAL_W, h as f32 / LOGICAL_H];
        self.verts.clear();
        self.batches.clear();
        self.cur_tex = u32::MAX;
        self.cur_start = 0;
        self.cur_scissor = [0, 0, w, h];
    }

    pub fn set_scissor(&mut self, rect: Option<[f32; 4]>) {
        let sc = rect
            .map(|r| {
                [
                    (r[0] * self.scale[0]).clamp(0.0, self.size[0]) as u32,
                    (r[1] * self.scale[1]).clamp(0.0, self.size[1]) as u32,
                    ((r[0] + r[2]) * self.scale[0]).clamp(0.0, self.size[0]) as u32,
                    ((r[1] + r[3]) * self.scale[1]).clamp(0.0, self.size[1]) as u32,
                ]
            })
            .unwrap_or([0, 0, self.size[0] as u32, self.size[1] as u32]);
        let sc = [sc[0], sc[1], sc[2].max(sc[0] + 1).min(self.size[0] as u32), sc[3].max(sc[1] + 1).min(self.size[1] as u32)];
        if sc != self.cur_scissor {
            self.close_batch();
            self.cur_scissor = sc;
        }
    }

    fn close_batch(&mut self) {
        let n = self.verts.len() as u32;
        if self.cur_tex != u32::MAX && n > self.cur_start {
            self.batches.push(Batch {
                tex: self.cur_tex,
                start: self.cur_start,
                count: n - self.cur_start,
                scissor: self.cur_scissor,
            });
        }
        self.cur_start = n;
    }

    fn use_tex(&mut self, tex: UiTex) {
        if tex.0 != self.cur_tex {
            self.close_batch();
            self.cur_tex = tex.0;
        }
    }

    pub fn quad(&mut self, v: [UiVertex; 4], tex: UiTex) {
        self.use_tex(tex);
        self.verts.extend_from_slice(&[v[0], v[1], v[2], v[0], v[2], v[3]]);
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, col: [f32; 4]) {
        let uv = [0.5, 0.5];
        let t = self.white;
        self.quad(
            [
                UiVertex { pos: [x, y], uv, col },
                UiVertex { pos: [x + w, y], uv, col },
                UiVertex { pos: [x + w, y + h], uv, col },
                UiVertex { pos: [x, y + h], uv, col },
            ],
            t,
        );
    }

    pub fn grad_rect(&mut self, x: f32, y: f32, w: f32, h: f32, top: [f32; 4], bot: [f32; 4]) {
        let uv = [0.5, 0.5];
        let t = self.white;
        self.quad(
            [
                UiVertex { pos: [x, y], uv, col: top },
                UiVertex { pos: [x + w, y], uv, col: top },
                UiVertex { pos: [x + w, y + h], uv, col: bot },
                UiVertex { pos: [x, y + h], uv, col: bot },
            ],
            t,
        );
    }

    pub fn rect_outline(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, col: [f32; 4]) {
        self.rect(x, y, w, t, col);
        self.rect(x, y + h - t, w, t, col);
        self.rect(x, y + t, t, h - t * 2.0, col);
        self.rect(x + w - t, y + t, t, h - t * 2.0, col);
    }

    pub fn sprite(&mut self, tex: UiTex, x: f32, y: f32, w: f32, h: f32, uv: [f32; 4], tint: [f32; 4]) {
        self.quad(
            [
                UiVertex { pos: [x, y], uv: [uv[0], uv[1]], col: tint },
                UiVertex { pos: [x + w, y], uv: [uv[2], uv[1]], col: tint },
                UiVertex { pos: [x + w, y + h], uv: [uv[2], uv[3]], col: tint },
                UiVertex { pos: [x, y + h], uv: [uv[0], uv[3]], col: tint },
            ],
            tex,
        );
    }

    pub fn shop_icon(&mut self, stem: &str, x: f32, y: f32, w: f32, h: f32, tint: [f32; 4]) -> bool {
        let Some(sprite) = self.shop_icons.get(stem).copied() else {
            return false;
        };
        self.sprite(sprite.tex, x, y, w, h, sprite.uv, tint);
        true
    }

    pub fn sprite_rot(&mut self, tex: UiTex, cx: f32, cy: f32, half: f32, angle: f32, uv: [f32; 4], tint: [f32; 4]) {
        self.sprite_rot_rect(tex, [cx, cy], [half, half], angle, uv, tint);
    }

    /// Draw a sprite rotated clockwise (radians) around `center` in logical UI space.
    pub fn sprite_rot_rect(&mut self, tex: UiTex, center: [f32; 2], half: [f32; 2], angle: f32, uv: [f32; 4], tint: [f32; 4]) {
        let (s, c) = angle.sin_cos();
        let [cx, cy] = center;
        let [hx, hy] = half;
        let corners = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)];
        let uvs = [[uv[0], uv[1]], [uv[2], uv[1]], [uv[2], uv[3]], [uv[0], uv[3]]];
        let mut v = [UiVertex { pos: [0.0; 2], uv: [0.0; 2], col: tint }; 4];
        for i in 0..4 {
            let (dx, dy) = corners[i];
            v[i].pos = [cx + dx * c - dy * s, cy + dx * s + dy * c];
            v[i].uv = uvs[i];
        }
        self.quad(v, tex);
    }

    pub fn tri(&mut self, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], col: [f32; 4]) {
        let t = self.white;
        self.use_tex(t);
        let uv = [0.5, 0.5];
        self.verts.extend_from_slice(&[
            UiVertex { pos: p0, uv, col },
            UiVertex { pos: p1, uv, col },
            UiVertex { pos: p2, uv, col },
        ]);
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, col: [f32; 4], seg: u32) {
        let seg = seg.max(6);
        for i in 0..seg {
            let a0 = i as f32 / seg as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / seg as f32 * std::f32::consts::TAU;
            self.tri([cx, cy], [cx + a0.cos() * r, cy + a0.sin() * r], [cx + a1.cos() * r, cy + a1.sin() * r], col);
        }
    }

    pub fn ring(&mut self, cx: f32, cy: f32, r0: f32, r1: f32, a0: f32, a1: f32, col: [f32; 4], seg: u32) {
        let seg = seg.max(2);
        for i in 0..seg {
            let t0 = a0 + (a1 - a0) * i as f32 / seg as f32;
            let t1 = a0 + (a1 - a0) * (i + 1) as f32 / seg as f32;
            let p00 = [cx + t0.cos() * r0, cy + t0.sin() * r0];
            let p01 = [cx + t0.cos() * r1, cy + t0.sin() * r1];
            let p10 = [cx + t1.cos() * r0, cy + t1.sin() * r0];
            let p11 = [cx + t1.cos() * r1, cy + t1.sin() * r1];
            self.quad(
                [
                    UiVertex { pos: p00, uv: [0.5, 0.5], col },
                    UiVertex { pos: p10, uv: [0.5, 0.5], col },
                    UiVertex { pos: p11, uv: [0.5, 0.5], col },
                    UiVertex { pos: p01, uv: [0.5, 0.5], col },
                ],
                self.white,
            );
        }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, col: [f32; 4]) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len = (dx * dx + dy * dy).sqrt().max(0.001);
        let nx = -dy / len * w * 0.5;
        let ny = dx / len * w * 0.5;
        self.quad(
            [
                UiVertex { pos: [x0 + nx, y0 + ny], uv: [0.5, 0.5], col },
                UiVertex { pos: [x1 + nx, y1 + ny], uv: [0.5, 0.5], col },
                UiVertex { pos: [x1 - nx, y1 - ny], uv: [0.5, 0.5], col },
                UiVertex { pos: [x0 - nx, y0 - ny], uv: [0.5, 0.5], col },
            ],
            self.white,
        );
    }

    pub fn star(&mut self, cx: f32, cy: f32, r: f32, col: [f32; 4]) {
        let pts = star_points(cx, cy, r);
        for i in 0..10 {
            self.tri([cx, cy], pts[i], pts[(i + 1) % 10], col);
        }
    }

    pub fn star_outline(&mut self, cx: f32, cy: f32, r: f32, w: f32, col: [f32; 4]) {
        let pts = star_points(cx, cy, r);
        for i in 0..10 {
            let a = pts[i];
            let b = pts[(i + 1) % 10];
            self.line(a[0], a[1], b[0], b[1], w, col);
        }
    }

    pub fn text(&mut self, font: usize, x: f32, y: f32, size: f32, col: [f32; 4], align: Align, s: &str) -> f32 {
        let w = self.fonts[font].measure(s, size);
        let mut pen = match align {
            Align::Left => x,
            Align::Center => x - w * 0.5,
            Align::Right => x - w,
        };
        let bucket = Font::bucket_pub(size);
        let scale = size / bucket;
        let tex = UiTex(self.font_tex[font]);
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in s.chars() {
            let gid = self.fonts[font].font.glyph_id(ch);
            if let Some(p) = prev {
                pen += self.fonts[font].font.as_scaled(ab_glyph::PxScale::from(bucket)).kern(p, gid) * scale;
            }
            if let Some(g) = self.fonts[font].glyph(ch, size) {
                let uv = g.uv;
                let gsize = g.size;
                let goff = g.offset;
                let adv = g.advance;
                if ch != ' ' {
                    let gx = pen + goff[0] * scale;
                    let gy = y + goff[1] * scale;
                    let gw = gsize[0] * scale;
                    let gh = gsize[1] * scale;
                    self.quad(
                        [
                            UiVertex { pos: [gx, gy], uv: [uv[0], uv[1]], col },
                            UiVertex { pos: [gx + gw, gy], uv: [uv[2], uv[1]], col },
                            UiVertex { pos: [gx + gw, gy + gh], uv: [uv[2], uv[3]], col },
                            UiVertex { pos: [gx, gy + gh], uv: [uv[0], uv[3]], col },
                        ],
                        tex,
                    );
                }
                pen += adv * scale;
            }
            prev = Some(gid);
        }
        w
    }

    pub fn text_shadow(&mut self, font: usize, x: f32, y: f32, size: f32, col: [f32; 4], align: Align, s: &str) -> f32 {
        self.text(font, x + 2.0, y + 2.0, size, [0.0, 0.0, 0.0, col[3] * 0.7], align, s);
        self.text(font, x, y, size, col, align, s)
    }

    pub fn text_wrapped(&mut self, font: usize, x: f32, y: f32, size: f32, col: [f32; 4], max_w: f32, s: &str) -> f32 {
        let mut yy = y;
        for line in s.split('\n') {
            let mut cur = String::new();
            for word in line.split(' ') {
                let test = if cur.is_empty() { word.to_string() } else { format!("{} {}", cur, word) };
                if self.fonts[font].measure(&test, size) > max_w && !cur.is_empty() {
                    self.text(font, x, yy, size, col, Align::Left, &cur);
                    yy += size * 1.35;
                    cur = word.to_string();
                } else {
                    cur = test;
                }
            }
            if !cur.is_empty() {
                self.text(font, x, yy, size, col, Align::Left, &cur);
            }
            yy += size * 1.5;
        }
        yy - y
    }

    pub fn render<'a>(&'a mut self, device: &wgpu::Device, queue: &wgpu::Queue, pass: &mut wgpu::RenderPass<'a>, w: u32, h: u32) {
        queue.write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&[w as f32, h as f32, self.scale[0], self.scale[1]]));
        for i in 0..3 {
            if self.fonts[i].dirty {
                let tid = self.font_tex[i] as usize;
                let (tw, th) = (self.textures[tid].w, self.textures[tid].h);
                queue.write_texture(
                    wgpu::ImageCopyTexture {
                        texture: &self.textures[tid].tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &self.fonts[i].atlas,
                    wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4 * tw), rows_per_image: Some(th) },
                    wgpu::Extent3d { width: tw, height: th, depth_or_array_layers: 1 },
                );
                self.fonts[i].dirty = false;
            }
        }
        self.close_batch();
        if self.verts.is_empty() || self.batches.is_empty() {
            self.verts.clear();
            self.batches.clear();
            return;
        }
        let nbytes = std::mem::size_of_val(self.verts.as_slice()) as u64;
        self.ensure_vbuf(device, nbytes);
        let Some(vbuf) = self.vbuf.as_ref() else {
            self.verts.clear();
            self.batches.clear();
            return;
        };
        queue.write_buffer(vbuf, 0, bytemuck::cast_slice(&self.verts));

        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, vbuf.slice(..));
        for b in &self.batches {
            let t = &self.textures[b.tex as usize];
            pass.set_bind_group(0, &t.bg, &[]);
            pass.set_scissor_rect(b.scissor[0], b.scissor[1], b.scissor[2].saturating_sub(b.scissor[0]).max(1), b.scissor[3].saturating_sub(b.scissor[1]).max(1));
            pass.draw(b.start..b.start + b.count, 0..1);
        }
        // restore full scissor for whatever comes next
        pass.set_scissor_rect(0, 0, w, h);
        self.verts.clear();
        self.batches.clear();
        self.cur_tex = u32::MAX;
        self.cur_start = 0;
        self.cur_scissor = [0, 0, w, h];
    }

    fn ensure_vbuf(&mut self, device: &wgpu::Device, bytes: u64) {
        if self.vbuf_cap < bytes || self.vbuf.is_none() {
            let cap = (bytes * 2).max(256 * 1024).next_power_of_two();
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ui verts"),
                size: cap,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vbuf = Some(buf);
            self.vbuf_cap = cap;
        }
    }
}

fn star_points(cx: f32, cy: f32, r: f32) -> [[f32; 2]; 10] {
    let mut pts = [[0.0f32; 2]; 10];
    for i in 0..10 {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let rr = if i % 2 == 0 { r } else { r * 0.44 };
        pts[i] = [cx + a.cos() * rr, cy + a.sin() * rr];
    }
    pts
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
