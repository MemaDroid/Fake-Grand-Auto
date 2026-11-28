// Particles, tire marks and ground decals. Everything is instanced quads,
// batched into three draws (glow billboards, soft smoke, flat marks).

use glam::{Mat4, Quat, Vec3};

use crate::assets as A;
use crate::game::world::World;
use crate::gfx::mesh::MeshBuilder;
use crate::gfx::renderer::{DrawData, Instance, MeshId, Renderer};

pub struct Particle {
    pub pos: Vec3,
    pub vel: Vec3,
    pub life: f32,
    pub max: f32,
    pub s0: f32,
    pub s1: f32,
    pub c0: [f32; 3],
    pub c1: [f32; 3],
    pub grav: f32,
    pub drag: f32,
    pub add: bool,
    pub a0: f32,
}

pub struct Skid {
    pub pos: Vec3,
    pub yaw: f32,
    pub life: f32,
    pub max: f32,
    pub w: f32,
    pub l: f32,
}

pub struct Decal {
    pub pos: Vec3,
    pub yaw: f32,
    pub size: f32,
    pub tint: [f32; 4],
    pub life: f32,
    pub max: f32,
}

pub struct Tracer {
    pub from: Vec3,
    pub to: Vec3,
    pub life: f32,
}

pub struct Fx {
    pub parts: Vec<Particle>,
    pub skids: Vec<Skid>,
    pub decals: Vec<Decal>,
    pub tracers: Vec<Tracer>,
    pub bill: MeshId,
    pub flat_shadow: MeshId,
    pub flat_white: MeshId,
    pub vertical: MeshId,
    seed: u32,
}

impl Fx {
    pub fn new(r: &mut Renderer, device: &wgpu::Device) -> Fx {
        let mut bill = MeshBuilder::new();
        bill.quad(
            Vec3::new(-0.5, -0.5, 0.0),
            Vec3::new(0.5, -0.5, 0.0),
            Vec3::new(0.5, 0.5, 0.0),
            Vec3::new(-0.5, 0.5, 0.0),
            Vec3::Z,
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            [1.0, 1.0, 1.0, 0.0],
            A::TEX_GLOW,
        );
        let mut shadow = MeshBuilder::new();
        shadow.ground_quad(Vec3::ZERO, 1.0, 1.0, 0.0, A::TEX_SHADOW, [1.0, 1.0], [1.0, 1.0, 1.0, 0.0]);
        let mut white = MeshBuilder::new();
        white.ground_quad(Vec3::ZERO, 1.0, 1.0, 0.0, A::TEX_WHITE, [1.0, 1.0], [1.0, 1.0, 1.0, 0.0]);
        let mut vertical = MeshBuilder::new();
        vertical.quad(
            Vec3::new(-0.5, 0.0, 0.0),
            Vec3::new(0.5, 0.0, 0.0),
            Vec3::new(0.5, 1.0, 0.0),
            Vec3::new(-0.5, 1.0, 0.0),
            Vec3::Z,
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            [1.0, 1.0, 1.0, 0.0],
            A::TEX_GLOW,
        );
        Fx {
            parts: Vec::with_capacity(512),
            skids: Vec::with_capacity(256),
            decals: Vec::with_capacity(64),
            tracers: Vec::with_capacity(32),
            bill: r.add_mesh(device, &bill),
            flat_shadow: r.add_mesh(device, &shadow),
            flat_white: r.add_mesh(device, &white),
            vertical: r.add_mesh(device, &vertical),
            seed: 0x1234_5678,
        }
    }

    fn rnd(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed & 0xffffff) as f32 / 0xffffff as f32
    }

    fn rr(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.rnd()
    }

    fn push(&mut self, p: Particle) {
        if self.parts.len() >= 480 {
            self.parts.drain(0..160);
        }
        self.parts.push(p);
    }

    pub fn tracer(&mut self, from: Vec3, to: Vec3) {
        if self.tracers.len() >= 48 { self.tracers.remove(0); }
        self.tracers.push(Tracer { from, to, life: 0.055 });
    }

    pub fn sparks(&mut self, pos: Vec3, dir: Vec3, n: usize) {
        for _ in 0..n {
            let v = Vec3::new(self.rr(-1.0, 1.0), self.rr(0.0, 1.4), self.rr(-1.0, 1.0)) * 7.0 + dir * 3.0;
            let life = self.rr(0.15, 0.4);
            let s0 = self.rr(0.1, 0.2);
            self.push(Particle {
                pos,
                vel: v,
                life,
                max: 0.45,
                s0,
                s1: 0.02,
                c0: [1.6, 1.1, 0.5],
                c1: [0.6, 0.2, 0.05],
                grav: 9.0,
                drag: 1.2,
                add: true,
                a0: 1.0,
            });
        }
    }

    pub fn blood(&mut self, pos: Vec3, dir: Vec3) {
        for _ in 0..8 {
            let v = Vec3::new(self.rr(-0.6, 0.6), self.rr(0.2, 1.2), self.rr(-0.6, 0.6)) * 3.0 + dir * 2.0;
            let life = self.rr(0.2, 0.5);
            let s0 = self.rr(0.08, 0.16);
            self.push(Particle {
                pos,
                vel: v,
                life,
                max: 0.5,
                s0,
                s1: 0.04,
                c0: [0.45, 0.02, 0.02],
                c1: [0.2, 0.0, 0.0],
                grav: 12.0,
                drag: 0.5,
                add: false,
                a0: 0.9,
            });
        }
        let yaw = self.rr(0.0, 6.28);
        let size = self.rr(0.7, 1.2);
        self.decals.push(Decal {
            pos: pos - Vec3::Y * (pos.y - 0.02),
            yaw,
            size,
            tint: [2.2, 0.25, 0.25, 0.75],
            life: 18.0,
            max: 18.0,
        });
    }

    pub fn smoke(&mut self, pos: Vec3, n: usize, size: f32, dark: f32) {
        for _ in 0..n {
            let p = pos + Vec3::new(self.rr(-0.3, 0.3), self.rr(0.0, 0.4), self.rr(-0.3, 0.3));
            let v = Vec3::new(self.rr(-0.6, 0.6), self.rr(1.0, 2.4), self.rr(-0.6, 0.6));
            let life = self.rr(0.9, 1.8);
            self.push(Particle {
                pos: p,
                vel: v,
                life,
                max: 1.8,
                s0: size * 0.5,
                s1: size * 1.6,
                c0: [dark, dark, dark * 1.05],
                c1: [dark * 0.6, dark * 0.6, dark * 0.65],
                grav: -0.6,
                drag: 0.9,
                add: false,
                a0: 0.38,
            });
        }
    }

    pub fn dust(&mut self, pos: Vec3, n: usize) {
        for _ in 0..n {
            let v = Vec3::new(self.rr(-1.2, 1.2), self.rr(0.4, 1.6), self.rr(-1.2, 1.2));
            let life = self.rr(0.4, 0.9);
            let s0 = self.rr(0.25, 0.5);
            let s1 = self.rr(0.7, 1.2);
            self.push(Particle {
                pos,
                vel: v,
                life,
                max: 0.9,
                s0,
                s1,
                c0: [0.36, 0.33, 0.3],
                c1: [0.22, 0.2, 0.19],
                grav: -0.4,
                drag: 1.6,
                add: false,
                a0: 0.3,
            });
        }
    }

    pub fn explosion(&mut self, pos: Vec3) {
        for _ in 0..30 {
            let v = Vec3::new(self.rr(-1.0, 1.0), self.rr(0.2, 1.0), self.rr(-1.0, 1.0)) * self.rr(4.0, 12.0);
            let p = pos + Vec3::new(self.rr(-0.6, 0.6), self.rr(0.3, 1.2), self.rr(-0.6, 0.6));
            let life = self.rr(0.25, 0.6);
            let s0 = self.rr(0.6, 1.4);
            let s1 = self.rr(1.4, 2.6);
            self.push(Particle {
                pos: p,
                vel: v,
                life,
                max: 0.6,
                s0,
                s1,
                c0: [2.2, 1.1, 0.35],
                c1: [0.5, 0.12, 0.02],
                grav: -1.5,
                drag: 1.4,
                add: true,
                a0: 1.0,
            });
        }
        for _ in 0..22 {
            let p = pos + Vec3::new(self.rr(-1.0, 1.0), self.rr(0.4, 2.2), self.rr(-1.0, 1.0));
            let v = Vec3::new(self.rr(-2.0, 2.0), self.rr(1.5, 4.0), self.rr(-2.0, 2.0));
            let life = self.rr(1.0, 2.4);
            let s0 = self.rr(1.0, 1.8);
            let s1 = self.rr(3.0, 5.0);
            self.push(Particle {
                pos: p,
                vel: v,
                life,
                max: 2.4,
                s0,
                s1,
                c0: [0.16, 0.14, 0.13],
                c1: [0.1, 0.1, 0.1],
                grav: -0.8,
                drag: 0.7,
                add: false,
                a0: 0.55,
            });
        }
        self.sparks(pos, Vec3::Y, 14);
        let yaw = self.rr(0.0, 6.28);
        let size = self.rr(5.0, 7.5);
        self.decals.push(Decal {
            pos: pos - Vec3::Y * (pos.y - 0.02),
            yaw,
            size,
            tint: [1.0, 0.85, 0.8, 0.85],
            life: 60.0,
            max: 60.0,
        });
    }

    pub fn muzzle(&mut self, pos: Vec3, dir: Vec3) {
        for _ in 0..4 {
            let v = dir * self.rr(2.0, 5.0) + Vec3::new(self.rr(-0.7, 0.7), self.rr(-0.2, 0.5), self.rr(-0.7, 0.7));
            let life = self.rr(0.04, 0.1);
            let s0 = self.rr(0.25, 0.45);
            self.push(Particle {
                pos,
                vel: v,
                life,
                max: 0.1,
                s0,
                s1: 0.05,
                c0: [2.5, 1.9, 0.9],
                c1: [0.8, 0.4, 0.1],
                grav: 0.0,
                drag: 0.0,
                add: true,
                a0: 1.0,
            });
        }
    }

    pub fn small_glow(&mut self, pos: Vec3, col: [f32; 3], life: f32, size: f32) {
        self.push(Particle {
            pos,
            vel: Vec3::ZERO,
            life,
            max: life,
            s0: size,
            s1: size * 0.4,
            c0: col,
            c1: [0.0, 0.0, 0.0],
            grav: 0.0,
            drag: 0.0,
            add: true,
            a0: 1.0,
        });
    }

    pub fn skid(&mut self, pos: Vec3, yaw: f32, w: f32) {
        if self.skids.len() >= 320 {
            self.skids.drain(0..80);
        }
        self.skids.push(Skid {
            pos: pos - Vec3::Y * (pos.y - 0.015),
            yaw,
            life: 26.0,
            max: 26.0,
            w,
            l: 0.55,
        });
    }

    pub fn update(&mut self, dt: f32, world: &World) {
        let _ = world;
        for tracer in &mut self.tracers { tracer.life -= dt; }
        self.tracers.retain(|tracer| tracer.life > 0.0);
        for p in &mut self.parts {
            p.life -= dt;
            p.vel.y -= p.grav * dt;
            p.vel *= 1.0 - (p.drag * dt).min(0.9);
            p.pos += p.vel * dt;
            if p.pos.y < 0.03 {
                p.pos.y = 0.03;
                p.vel.y *= -0.25;
                p.vel.x *= 0.6;
                p.vel.z *= 0.6;
            }
        }
        self.parts.retain(|p| p.life > 0.0);
        for s in &mut self.skids {
            s.life -= dt;
        }
        self.skids.retain(|s| s.life > 0.0);
        for d in &mut self.decals {
            d.life -= dt;
        }
        self.decals.retain(|d| d.life > 0.0);
    }

    pub fn build(&self, draw: &mut DrawData, eye: Vec3) {
        let mut add: Vec<Instance> = Vec::new();
        let mut smoke: Vec<Instance> = Vec::new();
        for p in &self.parts {
            let t = 1.0 - (p.life / p.max).clamp(0.0, 1.0);
            let size = p.s0 + (p.s1 - p.s0) * t;
            let dir = (eye - p.pos).normalize_or_zero();
            let right = Vec3::Y.cross(dir).normalize_or_zero();
            let up = dir.cross(right).normalize_or_zero();
            let m = Mat4::from_cols(
                (right * size).extend(0.0),
                (up * size).extend(0.0),
                (dir * size).extend(0.0),
                p.pos.extend(1.0),
            );
            let c = [
                p.c0[0] + (p.c1[0] - p.c0[0]) * t,
                p.c0[1] + (p.c1[1] - p.c0[1]) * t,
                p.c0[2] + (p.c1[2] - p.c0[2]) * t,
            ];
            if p.add {
                add.push(Instance::unlit(m, [c[0], c[1], c[2], 1.0]));
            } else {
                let a = p.a0 * (1.0 - t) * (t * 6.0).clamp(0.0, 1.0);
                smoke.push(Instance::unlit(m, [c[0], c[1], c[2], a]));
            }
        }
        let mut tracer_instances: Vec<Instance> = Vec::new();
        for tracer in &self.tracers {
            let delta = tracer.to - tracer.from;
            let length = delta.length();
            if length < 0.01 { continue; }
            let direction = delta / length;
            let rotation = Quat::from_rotation_arc(Vec3::Y, direction);
            let matrix = Mat4::from_translation((tracer.from + tracer.to) * 0.5)
                * Mat4::from_quat(rotation)
                * Mat4::from_scale(Vec3::new(0.022, length, 0.022));
            tracer_instances.push(Instance::unlit(matrix, [2.4, 1.85, 0.85, (tracer.life / 0.055).clamp(0.0, 1.0)]));
        }
        draw.push_add(self.vertical, tracer_instances);
        draw.push_add(self.bill, add);
        draw.push_decal(self.bill, smoke);

        let mut sk: Vec<Instance> = Vec::new();
        for s in &self.skids {
            let a = (s.life / s.max).clamp(0.0, 1.0) * 0.5;
            let m = Mat4::from_translation(s.pos)
                * Mat4::from_rotation_y(s.yaw)
                * Mat4::from_scale(Vec3::new(s.w, 1.0, s.l));
            sk.push(Instance::decal(m, [0.035, 0.035, 0.04, a]));
        }
        draw.push_decal(self.flat_white, sk);

        let mut dc: Vec<Instance> = Vec::new();
        for d in &self.decals {
            let a = (d.life / d.max).clamp(0.0, 1.0);
            let m = Mat4::from_translation(d.pos) * Mat4::from_rotation_y(d.yaw) * Mat4::from_scale(Vec3::splat(d.size));
            let mut c = d.tint;
            c[3] *= a;
            dc.push(Instance::decal(m, c));
        }
        draw.push_decal(self.flat_shadow, dc);
    }
}
