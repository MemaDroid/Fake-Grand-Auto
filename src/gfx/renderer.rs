// 3D scene renderer on wgpu: one instanced pipeline, texture array, merged static chunks,
// sky gradient, fog, plus a composite/blit stage that also hosts the 2D UI.

use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::mesh::MeshBuilder;
use super::ui::UiRenderer;
use crate::assets::{self as A, Assets};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
    pub uv: [f32; 2],
    pub col: [f32; 4],
    pub tex: f32,
}

#[derive(Clone, Copy)]
pub struct Instance {
    pub m: Mat4,
    pub tint: [f32; 4],
    /// x = emissive, y = alpha test, z = unlit, w = unused
    pub prm: [f32; 4],
    pub uvr: [f32; 4],
}

impl Instance {
    pub fn new(m: Mat4, tint: [f32; 4]) -> Instance {
        Instance { m, tint, prm: [0.0; 4], uvr: [0.0, 0.0, 1.0, 1.0] }
    }
    pub fn unlit(m: Mat4, tint: [f32; 4]) -> Instance {
        Instance { m, tint, prm: [0.0, 0.0, 1.0, 0.0], uvr: [0.0, 0.0, 1.0, 1.0] }
    }
    pub fn decal(m: Mat4, tint: [f32; 4]) -> Instance {
        Instance { m, tint, prm: [0.0, 0.0, 1.0, 0.0], uvr: [0.0, 0.0, 1.0, 1.0] }
    }
    pub fn with_uv(mut self, uv: [f32; 4]) -> Instance {
        self.uvr = uv;
        self
    }
    pub fn emissive(mut self, e: f32) -> Instance {
        self.prm[0] = e;
        self
    }
    pub fn alpha_test(mut self) -> Instance {
        self.prm[1] = 1.0;
        self
    }
}

pub type MeshId = u32;

pub struct DrawItem {
    pub mesh: MeshId,
    pub instances: Vec<Instance>,
}

#[derive(Clone)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y: f32,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
}

impl Camera {
    pub fn view_proj(&self) -> Mat4 {
        let view = Mat4::look_at_rh(self.eye, self.target, Vec3::Y);
        let proj = Mat4::perspective_rh(self.fov_y, self.aspect, self.near, self.far);
        proj * view
    }
}

#[derive(Clone, Copy)]
pub struct Atmosphere {
    pub sun_dir: Vec3,
    pub sun_col: Vec3,
    pub sun_intensity: f32,
    pub amb_col: Vec3,
    pub amb_intensity: f32,
    pub fog_col: Vec3,
    pub fog_density: f32,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Atmosphere {
            sun_dir: Vec3::new(-0.42, 0.21, -0.88).normalize(),
            sun_col: Vec3::new(1.0, 0.72, 0.45),
            sun_intensity: 1.25,
            amb_col: Vec3::new(0.36, 0.42, 0.6),
            amb_intensity: 0.85,
            fog_col: Vec3::new(0.75, 0.50, 0.42),
            fog_density: 0.0029,
        }
    }
}

pub struct DrawData {
    pub cam: Camera,
    pub atmo: Atmosphere,
    pub opaque: Vec<DrawItem>,
    pub decals: Vec<DrawItem>,
    pub additive: Vec<DrawItem>,
}

impl DrawData {
    pub fn new(cam: Camera, atmo: Atmosphere) -> DrawData {
        DrawData { cam, atmo, opaque: Vec::new(), decals: Vec::new(), additive: Vec::new() }
    }
    pub fn clear(&mut self) {
        self.opaque.clear();
        self.decals.clear();
        self.additive.clear();
    }
    pub fn push_opaque(&mut self, mesh: MeshId, instances: Vec<Instance>) {
        if !instances.is_empty() {
            self.opaque.push(DrawItem { mesh, instances });
        }
    }
    pub fn push_decal(&mut self, mesh: MeshId, instances: Vec<Instance>) {
        if !instances.is_empty() {
            self.decals.push(DrawItem { mesh, instances });
        }
    }
    pub fn push_add(&mut self, mesh: MeshId, instances: Vec<Instance>) {
        if !instances.is_empty() {
            self.additive.push(DrawItem { mesh, instances });
        }
    }
}

pub struct GpuMesh {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    pub count: u32,
}

pub struct Renderer {
    pub meshes: Vec<GpuMesh>,
    pub ui: UiRenderer,
    scene_bg: wgpu::BindGroup,
    cam_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    opaque_pipe: wgpu::RenderPipeline,
    alpha_pipe: wgpu::RenderPipeline,
    add_pipe: wgpu::RenderPipeline,
    sky_pipe: wgpu::RenderPipeline,
    blit_pipe: wgpu::RenderPipeline,
    present_pipe: wgpu::RenderPipeline,
    blit_bgl: wgpu::BindGroupLayout,
    // targets
    scene_tex: Option<wgpu::Texture>,
    scene_view: Option<wgpu::TextureView>,
    comp_tex: Option<wgpu::Texture>,
    comp_view: Option<wgpu::TextureView>,
    depth_view: Option<wgpu::TextureView>,
    blit_bg: Option<wgpu::BindGroup>,
    comp_bg: Option<wgpu::BindGroup>,
    size_scene: (u32, u32),
    size_comp: (u32, u32),
    pub scale: f32,
    inst_buf: Option<wgpu::Buffer>,
    inst_cap: u64,
    present_format: wgpu::TextureFormat,
    pub last_draws: u32,
}

const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

fn scene_shader() -> &'static str {
    r#"
struct Cam {
  vp: mat4x4<f32>,
  inv_vp: mat4x4<f32>,
  sun_dir: vec4<f32>,
  sun_col: vec4<f32>,
  amb_col: vec4<f32>,
  fog_col: vec4<f32>,
  cam_pos: vec4<f32>,
};
@group(0) @binding(0) var<uniform> cam: Cam;
@group(0) @binding(1) var albedo: texture_2d_array<f32>;
@group(0) @binding(2) var samp: sampler;

struct VIn {
  @location(0) pos: vec3<f32>,
  @location(1) nrm: vec3<f32>,
  @location(2) uv: vec2<f32>,
  @location(3) col: vec4<f32>,
  @location(4) texidx: f32,
  @location(5) m0: vec4<f32>,
  @location(6) m1: vec4<f32>,
  @location(7) m2: vec4<f32>,
  @location(8) m3: vec4<f32>,
  @location(9) tint: vec4<f32>,
  @location(10) prm: vec4<f32>,
  @location(11) uvr: vec4<f32>,
};

struct VOut {
  @builtin(position) clip: vec4<f32>,
  @location(0) uv: vec2<f32>,
  @location(1) col: vec4<f32>,
  @location(2) nrm: vec3<f32>,
  @location(3) world: vec3<f32>,
  @location(4) @interpolate(flat) prm: vec4<f32>,
  @location(5) @interpolate(flat) texidx: f32,
};

@vertex fn vs_main(v: VIn) -> VOut {
  let m = mat4x4<f32>(v.m0, v.m1, v.m2, v.m3);
  let world = m * vec4<f32>(v.pos, 1.0);
  var o: VOut;
  o.clip = cam.vp * world;
  o.uv = v.uvr.xy + v.uv * v.uvr.zw;
  o.col = v.col * v.tint;
  let nrm = (m * vec4<f32>(v.nrm, 0.0)).xyz;
  o.nrm = normalize(nrm + vec3<f32>(0.0, 0.0001, 0.0));
  o.world = world.xyz;
  o.prm = v.prm;
  o.texidx = v.texidx;
  return o;
}

@fragment fn fs_main(i: VOut) -> @location(0) vec4<f32> {
  let s = textureSample(albedo, samp, i.uv, i32(i.texidx));
  if (i.prm.y > 0.5 && s.a < 0.45) { discard; }
  var col = s.rgb * i.col.rgb;
  if (i.prm.z < 0.5) {
    let n = normalize(i.nrm);
    let hemi = mix(0.55, 1.12, clamp(n.y * 0.5 + 0.5, 0.0, 1.0));
    let sun = cam.sun_col.rgb * max(dot(n, normalize(cam.sun_dir.xyz)), 0.0) * cam.sun_dir.w;
    col = col * (cam.amb_col.rgb * cam.amb_col.w * hemi + sun);
    let view = normalize(cam.cam_pos.xyz - i.world);
    let rim = pow(1.0 - clamp(dot(n, view), 0.0, 1.0), 3.5) * 0.10;
    col = col + cam.amb_col.rgb * rim;
  }
  col = col + i.col.rgb * i.prm.x;
  let d = length(cam.cam_pos.xyz - i.world);
  let f = 1.0 - exp(-pow(d * cam.fog_col.w, 2.2));
  col = mix(col, cam.fog_col.rgb, clamp(f, 0.0, 0.995));
  return vec4<f32>(col, s.a * i.col.a);
}
"#
}

fn sky_shader() -> &'static str {
    r#"
struct Cam {
  vp: mat4x4<f32>,
  inv_vp: mat4x4<f32>,
  sun_dir: vec4<f32>,
  sun_col: vec4<f32>,
  amb_col: vec4<f32>,
  fog_col: vec4<f32>,
  cam_pos: vec4<f32>,
};
@group(0) @binding(0) var<uniform> cam: Cam;

struct VOut {
  @builtin(position) clip: vec4<f32>,
  @location(0) ndc: vec2<f32>,
};

@vertex fn vs_sky(@builtin(vertex_index) vi: u32) -> VOut {
  var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
  var o: VOut;
  o.clip = vec4<f32>(p[vi], 0.0, 1.0);
  o.ndc = p[vi];
  return o;
}

fn hash2(p: vec2<f32>) -> f32 {
  var h = dot(p, vec2<f32>(127.1, 311.7));
  return fract(sin(h) * 43758.5453);
}

fn noise2(p: vec2<f32>) -> f32 {
  let i = floor(p);
  let f = fract(p);
  let u = f * f * (3.0 - 2.0 * f);
  let a = hash2(i);
  let b = hash2(i + vec2<f32>(1.0, 0.0));
  let c = hash2(i + vec2<f32>(0.0, 1.0));
  let d = hash2(i + vec2<f32>(1.0, 1.0));
  return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

@fragment fn fs_sky(i: VOut) -> @location(0) vec4<f32> {
  let p = cam.inv_vp * vec4<f32>(i.ndc, 1.0, 1.0);
  let dir = normalize(p.xyz / p.w - cam.cam_pos.xyz);
  let h = clamp(dir.y, -1.0, 1.0);
  let zenith = vec3<f32>(0.035, 0.075, 0.17);
  let mid = vec3<f32>(0.30, 0.20, 0.30);
  let horizon = vec3<f32>(1.02, 0.50, 0.26);
  var sky = mix(mid, zenith, clamp(pow(h, 0.62), 0.0, 1.0));
  sky = mix(horizon, sky, clamp(pow(clamp(h, 0.0, 1.0), 0.28), 0.0, 1.0));
  // sun
  let sd = normalize(cam.sun_dir.xyz);
  let s = max(dot(dir, sd), 0.0);
  sky = sky + cam.sun_col.rgb * (pow(s, 900.0) * 3.0 + pow(s, 24.0) * 0.35 + pow(s, 4.0) * 0.06);
  // clouds
  if (h > 0.02) {
    let cp = dir.xz / (h + 0.12) * 1.9 + vec2<f32>(3.0, 1.0);
    let c = smoothstep(0.52, 0.85, noise2(cp) * 0.62 + noise2(cp * 2.4) * 0.38);
    let cloud_col = mix(vec3<f32>(0.55, 0.34, 0.32), vec3<f32>(1.05, 0.72, 0.50), pow(s, 2.0));
    sky = mix(sky, cloud_col, c * 0.55 * smoothstep(0.02, 0.25, h));
  }
  // below horizon fades into fog haze
  sky = mix(cam.fog_col.rgb, sky, smoothstep(-0.06, 0.03, h));
  // subtle grain to prevent banding
  let grain = (hash2(i.clip.xy) - 0.5) * 0.012;
  return vec4<f32>(sky + grain, 1.0);
}
"#
}

fn blit_shader() -> &'static str {
    r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
struct O { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs_blit(@builtin(vertex_index) vi: u32) -> O {
  var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
  var o: O;
  o.p = vec4<f32>(p[vi], 0.0, 1.0);
  o.uv = vec2<f32>((p[vi].x + 1.0) * 0.5, 1.0 - (p[vi].y + 1.0) * 0.5);
  return o;
}
@fragment fn fs_blit(i: O) -> @location(0) vec4<f32> {
  return textureSample(src, samp, i.uv);
}
"#
}

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, assets: &Assets, present_format: wgpu::TextureFormat) -> Result<Renderer, &'static str> {
        let scene_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene shader"),
            source: wgpu::ShaderSource::Wgsl(scene_shader().into()),
        });
        let sky_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sky shader"),
            source: wgpu::ShaderSource::Wgsl(sky_shader().into()),
        });
        let blit_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blit shader"),
            source: wgpu::ShaderSource::Wgsl(blit_shader().into()),
        });

        // ----- texture array -----
        let layers = A::TEX_COUNT;
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("albedo array"),
            size: wgpu::Extent3d { width: A::TEX_SIZE, height: A::TEX_SIZE, depth_or_array_layers: layers },
            mip_level_count: 10,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for l in 0..layers as usize {
            for (level, (w, h, px)) in assets.mips(l).into_iter().enumerate() {
                queue.write_texture(
                    wgpu::ImageCopyTexture {
                        texture: &tex,
                        mip_level: level as u32,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: l as u32 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &px,
                    wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
            }
        }
        let tex_view = tex.create_view(&wgpu::TextureViewDescriptor {
            label: Some("albedo array view"),
            format: None,
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            aspect: wgpu::TextureAspect::All,
            base_mip_level: 0,
            mip_level_count: None,
            base_array_layer: 0,
            array_layer_count: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("world sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let cam_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cam ubo"),
            size: 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene bgl"),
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
                        view_dimension: wgpu::TextureViewDimension::D2Array,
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
        let scene_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene bg"),
            layout: &scene_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: cam_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&tex_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });

        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene layout"),
            bind_group_layouts: &[&scene_bgl],
            push_constant_ranges: &[],
        });

        let vbuf_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 24, shader_location: 2 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 32, shader_location: 3 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32, offset: 48, shader_location: 4 },
            ],
        };
        let inst_layout = wgpu::VertexBufferLayout {
            array_stride: 112,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 5 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16, shader_location: 6 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 32, shader_location: 7 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 48, shader_location: 8 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 64, shader_location: 9 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 80, shader_location: 10 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 96, shader_location: 11 },
            ],
        };

        let prim = wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        };
        let depth = wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        };
        let msaa = wgpu::MultisampleState::default();

        let opaque_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("opaque"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &scene_mod,
                entry_point: "vs_main",
                compilation_options: Default::default(),
                buffers: &[vbuf_layout.clone(), inst_layout.clone()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &scene_mod,
                entry_point: "fs_main",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: prim.clone(),
            depth_stencil: Some(depth.clone()),
            multisample: msaa,
            multiview: None,
        });
        let alpha_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("alpha"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &scene_mod,
                entry_point: "vs_main",
                compilation_options: Default::default(),
                buffers: &[vbuf_layout.clone(), inst_layout.clone()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &scene_mod,
                entry_point: "fs_main",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..prim.clone() },
            depth_stencil: Some(wgpu::DepthStencilState { depth_write_enabled: false, ..depth.clone() }),
            multisample: msaa,
            multiview: None,
        });
        let add_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("additive"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &scene_mod,
                entry_point: "vs_main",
                compilation_options: Default::default(),
                buffers: &[vbuf_layout.clone(), inst_layout.clone()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &scene_mod,
                entry_point: "fs_main",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
                        alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..prim.clone() },
            depth_stencil: Some(wgpu::DepthStencilState { depth_write_enabled: false, ..depth.clone() }),
            multisample: msaa,
            multiview: None,
        });
        let sky_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky"),
            layout: Some(&scene_layout),
            vertex: wgpu::VertexState {
                module: &sky_mod,
                entry_point: "vs_sky",
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_mod,
                entry_point: "fs_sky",
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: SCENE_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..prim },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: msaa,
            multiview: None,
        });

        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blit layout"),
            bind_group_layouts: &[&blit_bgl],
            push_constant_ranges: &[],
        });
        let make_blit = |format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("blit"),
                layout: Some(&blit_layout),
                vertex: wgpu::VertexState {
                    module: &blit_mod,
                    entry_point: "vs_blit",
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &blit_mod,
                    entry_point: "fs_blit",
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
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
            })
        };
        let blit_pipe = make_blit(SCENE_FORMAT);
        let present_pipe = make_blit(present_format);

        let ui = UiRenderer::new(device, queue, assets)?;

        Ok(Renderer {
            meshes: Vec::new(),
            ui,
            scene_bg,
            cam_buf,
            sampler,
            opaque_pipe,
            alpha_pipe,
            add_pipe,
            sky_pipe,
            blit_pipe,
            present_pipe,
            blit_bgl,
            scene_tex: None,
            scene_view: None,
            comp_tex: None,
            comp_view: None,
            depth_view: None,
            blit_bg: None,
            comp_bg: None,
            size_scene: (0, 0),
            size_comp: (0, 0),
            scale: 1.0,
            inst_buf: None,
            inst_cap: 0,
            present_format,
            last_draws: 0,
        })
    }

    pub fn add_mesh(&mut self, device: &wgpu::Device, mb: &MeshBuilder) -> MeshId {
        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh vb"),
            contents: bytemuck::cast_slice(&mb.verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh ib"),
            contents: bytemuck::cast_slice(&mb.idx),
            usage: wgpu::BufferUsages::INDEX,
        });
        self.meshes.push(GpuMesh { vbuf, ibuf, count: mb.idx.len() as u32 });
        (self.meshes.len() - 1) as MeshId
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, w: u32, h: u32, scale: f32) {
        let sw = ((w as f32 * scale) as u32).max(16);
        let sh = ((h as f32 * scale) as u32).max(16);
        if self.size_comp == (w, h) && self.size_scene == (sw, sh) && self.comp_view.is_some() {
            return;
        }
        self.size_comp = (w, h);
        self.size_scene = (sw, sh);
        self.scale = scale;
        let scene = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scene rt"),
            size: wgpu::Extent3d { width: sw, height: sh, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let comp = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("comp rt"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d { width: sw, height: sh, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let scene_view = scene.create_view(&Default::default());
        let comp_view = comp.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let mk_bg = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("blit bg"),
                layout: &self.blit_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            })
        };
        self.blit_bg = Some(mk_bg(&scene_view));
        self.comp_bg = Some(mk_bg(&comp_view));
        self.scene_view = Some(scene_view);
        self.comp_view = Some(comp_view);
        self.depth_view = Some(depth_view);
        self.scene_tex = Some(scene);
        self.comp_tex = Some(comp);
    }

    fn upload_cam(&self, queue: &wgpu::Queue, draw: &DrawData) {
        let vp = draw.cam.view_proj();
        let inv = vp.inverse();
        let a = &draw.atmo;
        let mut data = [0f32; 60];
        let mut o = 0;
        let mut put_mat = |m: Mat4, o: &mut usize| {
            let arr = m.to_cols_array();
            data[*o..*o + 16].copy_from_slice(&arr);
            *o += 16;
        };
        put_mat(vp, &mut o);
        put_mat(inv, &mut o);
        let mut put4 = |v: [f32; 4], o: &mut usize| {
            data[*o..*o + 4].copy_from_slice(&v);
            *o += 4;
        };
        let sd = a.sun_dir;
        put4([sd.x, sd.y, sd.z, a.sun_intensity], &mut o);
        put4([a.sun_col.x, a.sun_col.y, a.sun_col.z, 0.0], &mut o);
        put4([a.amb_col.x, a.amb_col.y, a.amb_col.z, a.amb_intensity], &mut o);
        put4([a.fog_col.x, a.fog_col.y, a.fog_col.z, a.fog_density], &mut o);
        put4([draw.cam.eye.x, draw.cam.eye.y, draw.cam.eye.z, 0.0], &mut o);
        queue.write_buffer(&self.cam_buf, 0, bytemuck::cast_slice(&data));
    }

    fn pack_instances(items: &[DrawItem]) -> (Vec<u8>, Vec<(u32, u32, usize)>) {
        let mut bytes: Vec<u8> = Vec::new();
        let mut plan = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let off = bytes.len() as u32;
            for inst in &item.instances {
                let m = inst.m.to_cols_array();
                for v in m.iter() {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
                for v in inst.tint.iter().chain(inst.prm.iter()).chain(inst.uvr.iter()) {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
            }
            plan.push((off, item.instances.len() as u32, i));
        }
        (bytes, plan)
    }

    fn ensure_inst_buf(&mut self, device: &wgpu::Device, bytes: u64) {
        if self.inst_cap < bytes || self.inst_buf.is_none() {
            let cap = (bytes * 2).max(1 << 20).next_power_of_two();
            self.inst_buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("instances"),
                size: cap,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.inst_cap = cap;
        }
    }

    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        draw: &DrawData,
    ) {
        self.ensure_targets(device, target_size.0, target_size.1, self.scale);
        self.upload_cam(queue, draw);
        let (sw, sh) = self.size_scene;
        let (cw, ch) = self.size_comp;

        let mut all: Vec<DrawItem> = Vec::new();
        let mut kinds = Vec::new();
        for item in &draw.opaque {
            all.push(DrawItem { mesh: item.mesh, instances: item.instances.clone() });
            kinds.push(0u8);
        }
        for item in &draw.decals {
            all.push(DrawItem { mesh: item.mesh, instances: item.instances.clone() });
            kinds.push(1);
        }
        for item in &draw.additive {
            all.push(DrawItem { mesh: item.mesh, instances: item.instances.clone() });
            kinds.push(2);
        }
        let (bytes, plan) = Self::pack_instances(&all);
        self.ensure_inst_buf(device, bytes.len() as u64);
        let (Some(scene_view), Some(depth_view), Some(comp_view), Some(blit_bg), Some(comp_bg)) = (
            self.scene_view.as_ref(),
            self.depth_view.as_ref(),
            self.comp_view.as_ref(),
            self.blit_bg.as_ref(),
            self.comp_bg.as_ref(),
        ) else {
            return;
        };
        if !bytes.is_empty() {
            let Some(inst_buf) = self.inst_buf.as_ref() else {
                return;
            };
            queue.write_buffer(inst_buf, 0, &bytes);
        }
        let inst_buf = self.inst_buf.as_ref();

        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.03, g: 0.04, b: 0.07, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.scene_bg, &[]);
            pass.set_viewport(0.0, 0.0, sw as f32, sh as f32, 0.0, 1.0);
            // sky
            pass.set_pipeline(&self.sky_pipe);
            pass.draw(0..3, 0..1);
            self.last_draws = 1;

            if let Some(inst_buf) = inst_buf.as_ref() {
                let mut draws = 1;
                for kind in 0..3u8 {
                    let sub: Vec<usize> = (0..plan.len()).filter(|i| kinds[*i] == kind).collect();
                    if sub.is_empty() {
                        continue;
                    }
                    // build compact plan/items for this kind
                    let items: Vec<&DrawItem> = sub.iter().map(|i| &all[*i]).collect();
                    let plan_sub: Vec<(u32, u32, usize)> = sub
                        .iter()
                        .enumerate()
                        .map(|(j, i)| (plan[*i].0, plan[*i].1, j))
                        .collect();
                    pass.set_pipeline(match kind {
                        0 => &self.opaque_pipe,
                        1 => &self.alpha_pipe,
                        _ => &self.add_pipe,
                    });
                    for (off, count, idx) in plan_sub.iter().cloned() {
                        let item = items[idx];
                        let mesh = &self.meshes[item.mesh as usize];
                        let stride = 112u64;
                        let start = off as u64;
                        let end = start + stride * count as u64;
                        pass.set_vertex_buffer(0, mesh.vbuf.slice(..));
                        pass.set_vertex_buffer(1, inst_buf.slice(start..end));
                        pass.set_index_buffer(mesh.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..mesh.count, 0, 0..count);
                        draws += 1;
                    }
                }
                self.last_draws = draws;
            }
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("comp pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: comp_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.blit_pipe);
            pass.set_bind_group(0, blit_bg, &[]);
            pass.draw(0..3, 0..1);
            self.ui.render(device, queue, &mut pass, cw, ch);
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.present_pipe);
            pass.set_bind_group(0, comp_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit(Some(enc.finish()));
    }

    /// Renders the frame and reads back the composite target (for --shot mode).
    pub fn render_and_capture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        draw: &DrawData,
        size: (u32, u32),
    ) -> Vec<u8> {
        // offscreen present target
        let out = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shot target"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.present_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let out_view = out.create_view(&Default::default());
        self.render(device, queue, &out_view, size, draw);
        let Some(comp_tex) = self.comp_tex.as_ref() else {
            return vec![0; size.0 as usize * size.1 as usize * 4];
        };

        let padded = ((size.0 * 4 + 255) / 256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded * size.1) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("readback") });
        enc.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: comp_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &buf,
                layout: wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(size.1) },
            },
            wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        );
        queue.submit(Some(enc.finish()));
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::Maintain::Wait);
        if !matches!(rx.recv(), Ok(Ok(()))) {
            buf.unmap();
            return vec![0; size.0 as usize * size.1 as usize * 4];
        }
        let data = slice.get_mapped_range();
        let mut px = Vec::with_capacity((size.0 * size.1 * 4) as usize);
        let is_bgra = matches!(
            self.present_format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        for y in 0..size.1 {
            let row = (y * padded) as usize;
            for x in 0..size.0 {
                let o = row + (x * 4) as usize;
                if is_bgra {
                    px.push(data[o + 2]);
                    px.push(data[o + 1]);
                    px.push(data[o]);
                } else {
                    px.push(data[o]);
                    px.push(data[o + 1]);
                    px.push(data[o + 2]);
                }
                px.push(255);
            }
        }
        drop(data);
        buf.unmap();
        px
    }
}
