// Cars: low-poly models built from boxes, arcade physics with drift, traffic and police AI.

use glam::{Mat4, Vec3};

use crate::assets as A;
use crate::game::world::{Rng, World, N};
use crate::gfx::mesh::MeshBuilder;
use crate::gfx::renderer::{MeshId, Renderer};

pub const KIND_SEDAN: usize = 0;
pub const KIND_SPORT: usize = 1;
pub const KIND_SUV: usize = 2;
pub const KIND_VAN: usize = 3;
pub const KIND_POLICE: usize = 4;
pub const KIND_BUS: usize = 5;
pub const KINDS: usize = 6;

pub struct KindSpec {
    pub name: &'static str,
    pub len: f32,
    pub width: f32,
    pub max_speed: f32,
    pub accel: f32,
    pub brake: f32,
    pub steer: f32,
    pub grip: f32,
    pub health: f32,
    pub radius: f32,
}

pub const SPECS: [KindSpec; KINDS] = [
    KindSpec { name: "Седан", len: 4.5, width: 1.86, max_speed: 31.0, accel: 9.5, brake: 17.0, steer: 2.05, grip: 7.2, health: 130.0, radius: 1.28 },
    KindSpec { name: "Спорткар", len: 4.35, width: 1.98, max_speed: 43.0, accel: 15.0, brake: 19.0, steer: 2.25, grip: 6.4, health: 100.0, radius: 1.25 },
    KindSpec { name: "Внедорожник", len: 4.9, width: 2.02, max_speed: 29.0, accel: 8.5, brake: 16.0, steer: 1.8, grip: 6.8, health: 170.0, radius: 1.4 },
    KindSpec { name: "Фургон", len: 5.1, width: 1.98, max_speed: 25.0, accel: 7.5, brake: 15.0, steer: 1.7, grip: 6.6, health: 190.0, radius: 1.45 },
    KindSpec { name: "Полиция", len: 4.6, width: 1.9, max_speed: 38.0, accel: 12.5, brake: 18.0, steer: 2.15, grip: 7.0, health: 150.0, radius: 1.3 },
    KindSpec { name: "Автобус", len: 10.8, width: 2.5, max_speed: 21.0, accel: 4.8, brake: 11.0, steer: 1.15, grip: 5.6, health: 320.0, radius: 2.2 },
];

pub struct CarMeshes {
    pub body: Vec<MeshId>,
    pub trim: Vec<MeshId>,
    pub front: Vec<MeshId>,
    pub rear: Vec<MeshId>,
    pub wheels: Vec<MeshId>,
    pub bar: MeshId,
    pub quad: MeshId,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    None,
    Player,
    Traffic,
    Cop,
    Target,
    Bus,
}

#[derive(Clone, Copy)]
pub struct Ai {
    pub dir: Vec3,
    pub node: (i32, i32),
    pub cruise: f32,
    pub stuck: f32,
    pub brake_for: f32,
    pub rnd: f32,
}

pub struct Car {
    pub kind: usize,
    pub pos: Vec3,
    pub yaw: f32,
    pub vel: Vec3,
    pub steer: f32,
    pub color: [f32; 4],
    pub health: f32,
    pub max_health: f32,
    pub driver: Driver,
    pub alive: bool,
    pub wrecked: bool,
    pub brake: bool,
    pub ai: Ai,
    pub siren: f32,
    pub burn: f32,
    pub hit_flash: f32,
    pub wanted_car: bool,
    pub cops_out: bool,
    pub generation: u64,
    pub bus_route: Vec<Vec3>,
    pub bus_target: usize,
    pub flying: bool,
    pub vy: f32,
}

pub fn palette_color(rng: &mut Rng, kind: usize) -> [f32; 4] {
    let paints: &[[u32; 1]] = &[];
    let _ = paints;
    let list: &[u32] = match kind {
        KIND_SPORT => &[0x1d5fbf, 0xcf2b2b, 0xf2a33c, 0x24b06a, 0xe8e8e8, 0x141414],
        KIND_SUV => &[0xb8bcc4, 0x2a2d33, 0xf0f0f0, 0x6b6f76, 0x8a6a4a],
        KIND_VAN => &[0xe8e4da, 0x7d8a96, 0x95502f, 0x2f4a6e],
        KIND_POLICE => &[0x141821],
        KIND_BUS => &[0xd8a62d, 0x2c75a8, 0xb73a35],
        _ => &[0xd9d9d9, 0x22242a, 0x8b1f1f, 0x27406b, 0x3f6b43, 0xb8993a, 0x6e6e72],
    };
    let hex = list[(rng.next() as usize) % list.len()];
    hex_color(hex)
}

pub fn hex_color(hex: u32) -> [f32; 4] {
    let r = ((hex >> 16) & 255) as f32 / 255.0;
    let g = ((hex >> 8) & 255) as f32 / 255.0;
    let b = (hex & 255) as f32 / 255.0;
    [
        crate::gfx::ui::srgb_to_linear(r),
        crate::gfx::ui::srgb_to_linear(g),
        crate::gfx::ui::srgb_to_linear(b),
        1.0,
    ]
}

fn build_body(kind: usize, cap_uv: [f32; 4]) -> (MeshBuilder, MeshBuilder, MeshBuilder, MeshBuilder, MeshBuilder) {
    let s = &SPECS[kind];
    let mut body = MeshBuilder::new();
    let mut trim = MeshBuilder::new();
    let mut front = MeshBuilder::new();
    let mut rear = MeshBuilder::new();
    let mut wheels = MeshBuilder::new();
    let w = s.width;
    let l = s.len;
    let paint = [1.0, 1.0, 1.0, 0.0];
    let glass = [0.13, 0.17, 0.24, 0.0];
    let dark = [0.12, 0.12, 0.14, 0.0];
    let chrome = [0.55, 0.56, 0.6, 0.0];

    match kind {
        KIND_SPORT => {
            body.box3(Vec3::new(0.0, 0.5, 0.0), Vec3::new(w, 0.42, l), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 0.78, 0.35), Vec3::new(w * 0.97, 0.18, l * 0.62), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 1.12, -0.15), Vec3::new(w * 0.78, 0.34, l * 0.34), A::TEX_WHITE, 1.0, paint);
            trim.box3(Vec3::new(0.0, 1.13, -0.05), Vec3::new(w * 0.8, 0.26, l * 0.36), A::TEX_WHITE, 1.0, glass);
            body.box3(Vec3::new(0.0, 1.02, -l * 0.44), Vec3::new(w * 0.92, 0.07, 0.4), A::TEX_WHITE, 1.0, paint);
            trim.box3(Vec3::new(0.0, 1.12, -l * 0.45), Vec3::new(w * 0.8, 0.2, 0.32), A::TEX_WHITE, 1.0, dark);
            trim.box3(Vec3::new(0.0, 0.38, l * 0.49), Vec3::new(w * 0.98, 0.22, 0.18), A::TEX_WHITE, 1.0, dark);
            trim.box3(Vec3::new(0.0, 0.38, -l * 0.49), Vec3::new(w * 0.98, 0.22, 0.18), A::TEX_WHITE, 1.0, dark);
        }
        KIND_SUV => {
            body.box3(Vec3::new(0.0, 0.72, 0.0), Vec3::new(w, 0.8, l), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 1.4, -0.25), Vec3::new(w * 0.9, 0.58, l * 0.56), A::TEX_WHITE, 1.0, paint);
            trim.box3(Vec3::new(0.0, 1.42, -0.25), Vec3::new(w * 0.92, 0.4, l * 0.58), A::TEX_WHITE, 1.0, glass);
            body.box3(Vec3::new(0.0, 1.72, -0.25), Vec3::new(w * 0.88, 0.08, l * 0.5), A::TEX_WHITE, 1.0, paint);
            trim.box3(Vec3::new(0.0, 0.55, l * 0.49), Vec3::new(w * 1.0, 0.3, 0.2), A::TEX_WHITE, 1.0, dark);
            trim.box3(Vec3::new(0.0, 0.55, -l * 0.49), Vec3::new(w * 1.0, 0.3, 0.2), A::TEX_WHITE, 1.0, dark);
            // roof rails
            trim.box3(Vec3::new(w * 0.36, 1.78, -0.25), Vec3::new(0.06, 0.05, l * 0.44), A::TEX_WHITE, 1.0, chrome);
            trim.box3(Vec3::new(-w * 0.36, 1.78, -0.25), Vec3::new(0.06, 0.05, l * 0.44), A::TEX_WHITE, 1.0, chrome);
        }
        KIND_VAN => {
            body.box3(Vec3::new(0.0, 0.55, 0.0), Vec3::new(w, 0.5, l), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 1.45, -0.2), Vec3::new(w, 1.3, l * 0.92), A::TEX_WHITE, 1.0, paint);
            trim.box3(Vec3::new(0.0, 1.62, l * 0.46), Vec3::new(w * 0.96, 0.5, 0.06), A::TEX_WHITE, 1.0, glass);
            trim.box3(Vec3::new(w * 0.48, 1.62, -0.1), Vec3::new(0.05, 0.5, l * 0.5), A::TEX_WHITE, 1.0, glass);
            trim.box3(Vec3::new(-w * 0.48, 1.62, -0.1), Vec3::new(0.05, 0.5, l * 0.5), A::TEX_WHITE, 1.0, glass);
            trim.box3(Vec3::new(0.0, 0.42, l * 0.5), Vec3::new(w * 1.0, 0.28, 0.2), A::TEX_WHITE, 1.0, dark);
            trim.box3(Vec3::new(0.0, 0.42, -l * 0.5), Vec3::new(w * 1.0, 0.28, 0.2), A::TEX_WHITE, 1.0, dark);
        }
        KIND_BUS => {
            body.box3(Vec3::new(0.0, 0.72, 0.0), Vec3::new(w, 0.62, l), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 1.62, -0.1), Vec3::new(w * 0.96, 1.12, l * 0.94), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 2.23, -0.15), Vec3::new(w * 0.98, 0.12, l * 0.9), A::TEX_WHITE, 1.0, [0.82, 0.84, 0.85, 0.0]);
            trim.box3(Vec3::new(0.0, 1.82, l * 0.39), Vec3::new(w * 0.91, 0.68, 0.05), A::TEX_WHITE, 1.0, glass);
            for sx in [-1.0f32, 1.0] {
                trim.box3(Vec3::new(sx * w * 0.485, 1.82, -0.15), Vec3::new(0.045, 0.68, l * 0.76), A::TEX_WHITE, 1.0, glass);
            }
            for z in [-3.4, -1.7, 0.0, 1.7, 3.4] {
                body.box3(Vec3::new(w * 0.49, 1.82, z), Vec3::new(0.025, 0.75, 0.055), A::TEX_WHITE, 1.0, paint);
                body.box3(Vec3::new(-w * 0.49, 1.82, z), Vec3::new(0.025, 0.75, 0.055), A::TEX_WHITE, 1.0, paint);
            }
            body.box3(Vec3::new(0.0, 1.05, l * 0.485), Vec3::new(w * 0.88, 0.16, 0.04), A::TEX_WHITE, 1.0, [0.15, 0.45, 0.75, 0.0]);
        }
        KIND_POLICE => {
            body.box3(Vec3::new(0.0, 0.6, 0.0), Vec3::new(w, 0.58, l), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 0.93, 0.7), Vec3::new(w * 0.94, 0.12, l * 0.32), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 0.93, -1.3), Vec3::new(w * 0.94, 0.12, l * 0.24), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 1.3, -0.15), Vec3::new(w * 0.86, 0.48, l * 0.44), A::TEX_WHITE, 1.0, paint);
            trim.box3(Vec3::new(0.0, 1.31, -0.15), Vec3::new(w * 0.88, 0.32, l * 0.46), A::TEX_WHITE, 1.0, glass);
            // white doors
            trim.box3(Vec3::new(w * 0.5, 0.66, 0.1), Vec3::new(0.04, 0.4, l * 0.42), A::TEX_WHITE, 1.0, [0.92, 0.93, 0.94, 0.0]);
            trim.box3(Vec3::new(-w * 0.5, 0.66, 0.1), Vec3::new(0.04, 0.4, l * 0.42), A::TEX_WHITE, 1.0, [0.92, 0.93, 0.94, 0.0]);
            trim.box3(Vec3::new(0.0, 0.42, l * 0.49), Vec3::new(w * 1.0, 0.3, 0.2), A::TEX_WHITE, 1.0, dark);
            trim.box3(Vec3::new(0.0, 0.42, -l * 0.49), Vec3::new(w * 1.0, 0.3, 0.2), A::TEX_WHITE, 1.0, dark);
        }
        _ => {
            body.box3(Vec3::new(0.0, 0.6, 0.0), Vec3::new(w, 0.56, l), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 0.92, 0.75), Vec3::new(w * 0.95, 0.12, l * 0.34), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 0.92, -1.25), Vec3::new(w * 0.95, 0.12, l * 0.22), A::TEX_WHITE, 1.0, paint);
            body.box3(Vec3::new(0.0, 1.24, -0.2), Vec3::new(w * 0.85, 0.42, l * 0.4), A::TEX_WHITE, 1.0, paint);
            trim.box3(Vec3::new(0.0, 1.26, -0.2), Vec3::new(w * 0.87, 0.28, l * 0.42), A::TEX_WHITE, 1.0, glass);
            trim.box3(Vec3::new(0.0, 0.45, l * 0.49), Vec3::new(w * 1.0, 0.26, 0.2), A::TEX_WHITE, 1.0, dark);
            trim.box3(Vec3::new(0.0, 0.45, -l * 0.49), Vec3::new(w * 1.0, 0.26, 0.2), A::TEX_WHITE, 1.0, dark);
        }
    }

    // headlights / taillights
    let ly = if kind == KIND_SUV { 0.95 } else if kind == KIND_VAN || kind == KIND_BUS { 0.88 } else { 0.82 };
    for sx in [-1.0f32, 1.0] {
        front.box3(Vec3::new(sx * w * 0.32, ly, l * 0.5 - 0.01), Vec3::new(0.42, 0.14, 0.05), A::TEX_WHITE, 1.0, [1.0, 0.97, 0.9, 0.0]);
        rear.box3(Vec3::new(sx * w * 0.33, ly, -l * 0.5 + 0.01), Vec3::new(0.38, 0.14, 0.05), A::TEX_WHITE, 1.0, [1.0, 0.1, 0.08, 0.0]);
    }

    // wheels
    let wr = if kind == KIND_BUS { 0.47 } else if kind == KIND_SUV || kind == KIND_VAN { 0.42 } else { 0.36 };
    let wz = if kind == KIND_BUS { 3.75 } else { l * 0.5 - 1.05 };
    let wx = w * 0.5 - 0.06;
    for sz in [-1.0f32, 1.0] {
        for sx in [-1.0f32, 1.0] {
            wheels.wheel(Vec3::new(sx * wx, wr, sz * wz), wr, 0.28, 14, A::TEX_WHEEL, A::TEX_WHITE, cap_uv);
        }
    }

    (body, trim, front, rear, wheels)
}

pub fn build_meshes(r: &mut Renderer, device: &wgpu::Device, wheel_uv: [f32; 4]) -> CarMeshes {
    let mut body = Vec::new();
    let mut trim = Vec::new();
    let mut front = Vec::new();
    let mut rear = Vec::new();
    let mut wheels = Vec::new();
    for kind in 0..KINDS {
        let (b, t, f, r2, w) = build_body(kind, wheel_uv);
        body.push(r.add_mesh(device, &b));
        trim.push(r.add_mesh(device, &t));
        front.push(r.add_mesh(device, &f));
        rear.push(r.add_mesh(device, &r2));
        wheels.push(r.add_mesh(device, &w));
    }
    let mut bar = MeshBuilder::new();
    bar.box3(Vec3::new(-0.28, 1.62, -0.15), Vec3::new(0.42, 0.14, 0.24), A::TEX_WHITE, 1.0, [1.0, 0.2, 0.2, 0.0]);
    bar.box3(Vec3::new(0.28, 1.62, -0.15), Vec3::new(0.42, 0.14, 0.24), A::TEX_WHITE, 1.0, [0.2, 0.35, 1.0, 0.0]);
    let bar_id = r.add_mesh(device, &bar);
    let mut quad = MeshBuilder::new();
    quad.quad(
        Vec3::new(-0.5, 0.0, 0.0),
        Vec3::new(0.5, 0.0, 0.0),
        Vec3::new(0.5, 1.0, 0.0),
        Vec3::new(-0.5, 1.0, 0.0),
        Vec3::Z,
        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        [1.0, 1.0, 1.0, 0.0],
        A::TEX_WHITE,
    );
    let quad_id = r.add_mesh(device, &quad);
    CarMeshes { body, trim, front, rear, wheels, bar: bar_id, quad: quad_id }
}

impl Car {
    pub fn new(kind: usize, pos: Vec3, yaw: f32, color: [f32; 4]) -> Car {
        let s = &SPECS[kind];
        Car {
            kind,
            pos,
            yaw,
            vel: Vec3::ZERO,
            steer: 0.0,
            color,
            health: s.health,
            max_health: s.health,
            driver: Driver::None,
            alive: true,
            wrecked: false,
            brake: false,
            ai: Ai { dir: Vec3::Z, node: (0, 0), cruise: 12.0, stuck: 0.0, brake_for: 0.0, rnd: 0.37 + pos.x * 0.13 + pos.z * 0.29 },
            siren: 0.0,
            burn: 0.0,
            hit_flash: 0.0,
            wanted_car: false,
            cops_out: false,
            generation: 0,
            bus_route: Vec::new(),
            bus_target: 0,
            flying: false,
            vy: 0.0,
        }
    }

    pub fn spec(&self) -> &'static KindSpec {
        &SPECS[self.kind]
    }

    pub fn forward(&self) -> Vec3 {
        Vec3::new(self.yaw.sin(), 0.0, self.yaw.cos())
    }

    pub fn speed_kmh(&self) -> f32 {
        self.vel.length() * 3.6
    }

    pub fn drive_flying(&mut self, dt: f32, throttle: f32, steer_in: f32, rise: f32, world: &World) {
        self.steer += (steer_in - self.steer) * (dt * 5.0).min(1.0);
        self.yaw += self.steer * self.spec().steer * dt * (0.45 + self.vel.length().min(20.0) * 0.025);
        let forward = self.forward();
        let mut horizontal = Vec3::new(self.vel.x, 0.0, self.vel.z);
        horizontal += forward * throttle * self.spec().accel * dt;
        horizontal *= (1.0 - dt * if throttle == 0.0 { 1.2 } else { 0.12 }).max(0.0);
        let max = self.spec().max_speed * 1.4;
        if horizontal.length() > max { horizontal = horizontal.normalize() * max; }
        self.vy = (self.vy + rise * 16.0 * dt - self.vy * dt * 1.7).clamp(-9.0, 11.0);
        self.vel = horizontal + Vec3::Y * self.vy;
        self.pos += self.vel * dt;
        world.clamp_point(&mut self.pos);
        let ground = world.ground_height(self.pos.x, self.pos.z) + 0.62;
        if self.pos.y < ground {
            self.pos.y = ground;
            self.vy = 0.0;
        }
        if self.pos.y > 65.0 {
            self.pos.y = 65.0;
            self.vy = self.vy.min(0.0);
        }
    }

    /// throttle: -1..1, steer: -1..1, handbrake
    pub fn drive(&mut self, dt: f32, throttle: f32, steer_in: f32, handbrake: bool, world: &World) {
        if self.wrecked {
            self.vel *= 1.0 - 2.0 * dt;
            self.pos += self.vel * dt;
            return;
        }
        let s = self.spec();
        let fwd = self.forward();
        let fwd_speed = self.vel.dot(fwd);
        self.steer += (steer_in - self.steer) * (dt * 8.0).min(1.0);

        // engine / brakes
        let mut a = 0.0;
        if throttle > 0.01 {
            let ratio = (fwd_speed / s.max_speed).clamp(0.0, 1.0);
            a += s.accel * throttle * (1.0 - ratio * 0.85);
        } else if throttle < -0.01 {
            if fwd_speed > 0.6 {
                a += s.brake * throttle;
            } else {
                a += 6.0 * throttle;
            }
        }
        self.brake = throttle < -0.01 && fwd_speed > 0.6 || handbrake;
        self.vel += fwd * a * dt;

        // drag
        let drag = 0.55 + 0.012 * self.vel.length();
        self.vel *= 1.0 - drag * dt;

        // lateral grip
        let f2 = self.forward();
        let forward_speed = self.vel.dot(f2);
        let lat = self.vel - f2 * forward_speed;
        let grip = if handbrake { 2.2 } else { s.grip };
        self.vel -= lat * (grip * dt).min(1.0);

        // top speed clamp
        let sp = self.vel.length();
        let cap = s.max_speed * if handbrake { 1.0 } else { 1.02 };
        if sp > cap {
            self.vel *= cap / sp;
        }

        // steering
        let speed_f = (forward_speed.abs() / 7.0).clamp(0.0, 1.0);
        let high_f = 1.0 - 0.45 * (sp / s.max_speed).clamp(0.0, 1.0);
        let turn = self.steer * s.steer * speed_f * high_f * forward_speed.signum();
        self.yaw += turn * dt;
        if handbrake && sp > 6.0 {
            self.yaw += self.steer * 0.55 * dt;
        }

        self.pos += self.vel * dt;
        // collisions
        let r = s.radius;
        let before = self.vel;
        if let Some(n) = world.collide_circle(&mut self.pos, r) {
            let n3 = Vec3::new(n.x, 0.0, n.y);
            let into = before.dot(-n3).max(0.0);
            self.vel *= 0.55;
            self.vel += n3 * into * 0.25;
            let dmg = into * 3.2 - 2.0;
            if dmg > 0.0 {
                self.health -= dmg;
                self.hit_flash = 0.25;
            }
            if into > 12.0 {
                self.vel *= 0.4;
            }
        }
        world.clamp_point(&mut self.pos);
        let gh = world.ground_height(self.pos.x, self.pos.z);
        self.pos.y += (gh - self.pos.y) * (dt * 10.0).min(1.0);
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        if self.health <= 0.0 {
            self.health = 0.0;
            self.wrecked = true;
        }
    }

    /// Simple road-bound autopilot used by traffic and cops.
    pub fn ai_drive(&mut self, dt: f32, world: &World, target: Option<Vec3>) {
        let mut ai = self.ai;
        let target_pos = if let Some(t) = target {
            t
        } else {
            let (k, l) = ai.node;
            let base = Vec3::new(
                crate::game::world::road_center(k.clamp(0, N)),
                0.0,
                crate::game::world::road_center(l.clamp(0, N)),
            );
            let right = ai.dir.cross(Vec3::Y);
            base + right * 4.0
        };

        let to = target_pos - self.pos;
        let dist = Vec3::new(to.x, 0.0, to.z).length();
        if target.is_none() && dist < 7.0 {
            let (k, l) = ai.node;
            let nk = k + ai.dir.x as i32;
            let nl = l + ai.dir.z as i32;
            if nk < 0 || nk > N || nl < 0 || nl > N {
                ai.dir = -ai.dir;
            } else {
                ai.node = (nk, nl);
                ai.rnd = (ai.rnd * 9301.0 + 49297.0) % 233280.0;
                let r = ai.rnd / 233280.0;
                if nk == 0 || nk == N || nl == 0 || nl == N || r < 0.22 {
                    let opts = if ai.dir.x.abs() > 0.5 {
                        [Vec3::Z, Vec3::NEG_Z]
                    } else {
                        [Vec3::X, Vec3::NEG_X]
                    };
                    ai.rnd = (ai.rnd * 9301.0 + 49297.0) % 233280.0;
                    let r2 = ai.rnd / 233280.0;
                    if r2 < 0.65 {
                        let mut d = opts[(r2 * 10.0) as usize % 2];
                        if (nk == 0 && d.x < 0.0) || (nk == N && d.x > 0.0) {
                            d = -d;
                        }
                        if (nl == 0 && d.z < 0.0) || (nl == N && d.z > 0.0) {
                            d = -d;
                        }
                        ai.dir = d;
                    }
                }
            }
        }
        self.ai = ai;

        let desired_yaw = to.x.atan2(to.z);
        let diff = wrap_angle(desired_yaw - self.yaw);
        let ahead = self.pos + self.forward() * 7.0;
        let blocked = world.seg_blocked(self.pos + Vec3::Y * 0.5, ahead + Vec3::Y * 0.5);
        let mut throttle = 1.0f32;
        let mut steer = (diff * 1.7).clamp(-1.0, 1.0);
        let close = target.is_some() && dist < 6.0;
        if blocked || self.ai.brake_for > 0.0 || close {
            throttle = -0.6;
        }
        if diff.abs() > 1.3 && !blocked {
            throttle = 0.35;
        }
        let speed = self.vel.length();
        if speed > self.ai.cruise + 4.0 {
            throttle = -0.2;
        }
        if target.is_some() {
            throttle = if diff.abs() > 1.1 { 0.5 } else { 1.0 };
            if blocked && speed > 8.0 {
                throttle = -1.0;
            }
            steer = (diff * 2.2).clamp(-1.0, 1.0);
        }
        self.ai.brake_for = (self.ai.brake_for - dt).max(0.0);
        self.drive(dt, throttle, steer, false, world);
    }

    pub fn damage(&mut self, d: f32) {
        self.health -= d;
        self.hit_flash = 0.25;
        if self.health <= 0.0 {
            self.health = 0.0;
            self.wrecked = true;
        }
    }
}

pub fn wrap_angle(mut a: f32) -> f32 {
    while a > std::f32::consts::PI {
        a -= std::f32::consts::TAU;
    }
    while a < -std::f32::consts::PI {
        a += std::f32::consts::TAU;
    }
    a
}

pub fn identity(t: Vec3, yaw: f32) -> Mat4 {
    Mat4::from_translation(t) * Mat4::from_rotation_y(yaw)
}

pub fn spawn_traffic_car(rng: &mut Rng, world: &World) -> Car {
    let mut tries = 0;
    loop {
        tries += 1;
        let k = rng.irange(0, N);
        let l = rng.irange(0, N);
        let horizontal = rng.chance(0.5);
        let along = rng.range(-24.0, 24.0);
        let mut pos = if horizontal {
            Vec3::new(crate::game::world::road_center(k) + along, 0.0, crate::game::world::road_center(l) - 4.0)
        } else {
            Vec3::new(crate::game::world::road_center(k) + 4.0, 0.0, crate::game::world::road_center(l) + along)
        };
        if tries > 8 {
            pos = world.start + Vec3::new(30.0, 0.0, 0.0);
        }
        if !world.seg_blocked(pos + Vec3::Y, world.start + Vec3::Y * 2.0) || tries > 8 {
            let kind = {
                let r = rng.f();
                if r < 0.46 {
                    KIND_SEDAN
                } else if r < 0.66 {
                    KIND_SUV
                } else if r < 0.84 {
                    KIND_VAN
                } else {
                    KIND_SPORT
                }
            };
            let yaw = if horizontal { std::f32::consts::FRAC_PI_2 } else { 0.0 };
            let dir = if horizontal { Vec3::X } else { Vec3::Z };
            let color = palette_color(rng, kind);
            let mut car = Car::new(kind, pos, yaw, color);
            car.driver = Driver::Traffic;
            car.ai.dir = dir;
            car.ai.node = (k, l);
            car.ai.cruise = rng.range(9.0, 15.0);
            return car;
        }
    }
}

