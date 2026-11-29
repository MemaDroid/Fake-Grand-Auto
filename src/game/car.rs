// Cars: low-poly models, substepped vehicle physics, traffic and police AI.

use std::f32::consts::{PI, TAU};

use glam::{Mat4, Vec2, Vec3, Vec3Swizzles};

use crate::assets as A;
use crate::game::peds::Ped;
use crate::game::world::{road_center, Rng, SignalState, World, N};
use crate::gfx::mesh::MeshBuilder;
use crate::gfx::renderer::{MeshId, Renderer};

pub const KIND_SEDAN: usize = 0;
pub const KIND_SPORT: usize = 1;
pub const KIND_SUV: usize = 2;
pub const KIND_VAN: usize = 3;
pub const KIND_POLICE: usize = 4;
pub const KIND_BUS: usize = 5;
// New kinds are appended so existing save/UI indices remain valid.
pub const KIND_LUXURY: usize = 6;
pub const KIND_CLASSIC: usize = 7;
pub const KINDS: usize = 8;

/// Relative traffic spawn weights. Police and bus entries are intentionally
/// zero; mission code can still construct those kinds directly.
pub const TRAFFIC_WEIGHTS: [f32; KINDS] = [0.32, 0.12, 0.16, 0.12, 0.0, 0.0, 0.08, 0.20];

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
    KindSpec {
        name: "Седан",
        len: 4.5,
        width: 1.86,
        max_speed: 31.0,
        accel: 9.5,
        brake: 17.0,
        steer: 2.05,
        grip: 7.2,
        health: 130.0,
        radius: 1.28,
    },
    KindSpec {
        name: "Спорткар",
        len: 4.35,
        width: 1.98,
        max_speed: 43.0,
        accel: 15.0,
        brake: 19.0,
        steer: 2.25,
        grip: 6.4,
        health: 100.0,
        radius: 1.25,
    },
    KindSpec {
        name: "Внедорожник",
        len: 4.9,
        width: 2.02,
        max_speed: 29.0,
        accel: 8.5,
        brake: 16.0,
        steer: 1.8,
        grip: 6.8,
        health: 170.0,
        radius: 1.4,
    },
    KindSpec {
        name: "Фургон",
        len: 5.1,
        width: 1.98,
        max_speed: 25.0,
        accel: 7.5,
        brake: 15.0,
        steer: 1.7,
        grip: 6.6,
        health: 190.0,
        radius: 1.45,
    },
    KindSpec {
        name: "Полиция",
        len: 4.6,
        width: 1.9,
        max_speed: 38.0,
        accel: 12.5,
        brake: 18.0,
        steer: 2.15,
        grip: 7.0,
        health: 150.0,
        radius: 1.3,
    },
    KindSpec {
        name: "Автобус",
        len: 10.8,
        width: 2.5,
        max_speed: 21.0,
        accel: 4.8,
        brake: 11.0,
        steer: 1.15,
        grip: 5.6,
        health: 320.0,
        radius: 2.2,
    },
    KindSpec {
        name: "Ламборгини",
        len: 4.55,
        width: 2.06,
        max_speed: 56.0,
        accel: 18.5,
        brake: 23.0,
        steer: 2.35,
        grip: 7.5,
        health: 105.0,
        radius: 1.3,
    },
    KindSpec {
        name: "Жигули",
        len: 4.1,
        width: 1.68,
        max_speed: 18.0,
        accel: 5.8,
        brake: 12.5,
        steer: 1.85,
        grip: 5.7,
        health: 110.0,
        radius: 1.2,
    },
];

pub struct CarMeshes {
    pub body: Vec<MeshId>,
    pub trim: Vec<MeshId>,
    pub front: Vec<MeshId>,
    pub rear: Vec<MeshId>,
    pub wheels: Vec<MeshId>,
    /// One hinged door mesh per vehicle kind, instanced for each side.
    pub doors: Vec<MeshId>,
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
    pub reverse: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorSide {
    Left,
    Right,
}

impl DoorSide {
    pub fn sign(self) -> f32 {
        match self {
            DoorSide::Left => -1.0,
            DoorSide::Right => 1.0,
        }
    }

    pub const ALL: [DoorSide; 2] = [DoorSide::Left, DoorSide::Right];
}

#[derive(Clone, Copy, Debug)]
pub struct DoorState {
    /// Current animation amount in 0..=1.
    pub amount: f32,
    /// Requested state; `door_open` reports the animated state.
    pub target: f32,
}

#[derive(Clone)]
pub struct Car {
    pub kind: usize,
    pub deal_id: Option<usize>,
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
    pub grounded: bool,
    /// Visual ramp/flight pitch in radians. Negative points the nose up.
    pub pitch: f32,
    pub roll: f32,
    pub doors: [DoorState; 2],
}

pub fn palette_color(rng: &mut Rng, kind: usize) -> [f32; 4] {
    let list: &[u32] = match kind {
        KIND_SPORT => &[0x1d5fbf, 0xcf2b2b, 0xf2a33c, 0x24b06a, 0xe8e8e8, 0x141414],
        KIND_SUV => &[0xb8bcc4, 0x2a2d33, 0xf0f0f0, 0x6b6f76, 0x8a6a4a],
        KIND_VAN => &[0xe8e4da, 0x7d8a96, 0x95502f, 0x2f4a6e],
        KIND_POLICE => &[0x141821],
        KIND_BUS => &[0xd8a62d, 0x2c75a8, 0xb73a35],
        KIND_LUXURY => &[0xf2c400, 0xd41424, 0x15171b, 0xe8e8e8, 0x2d9c65],
        KIND_CLASSIC => &[0x7a9b76, 0xd7d2b8, 0x9e3e32, 0x315b83, 0xb7a06a],
        _ => &[
            0xd9d9d9, 0x22242a, 0x8b1f1f, 0x27406b, 0x3f6b43, 0xb8993a, 0x6e6e72,
        ],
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

fn build_body(
    kind: usize,
    cap_uv: [f32; 4],
) -> (
    MeshBuilder,
    MeshBuilder,
    MeshBuilder,
    MeshBuilder,
    MeshBuilder,
) {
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
            body.box3(
                Vec3::new(0.0, 0.5, 0.0),
                Vec3::new(w, 0.42, l),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 0.78, 0.35),
                Vec3::new(w * 0.97, 0.18, l * 0.62),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 1.12, -0.15),
                Vec3::new(w * 0.78, 0.34, l * 0.34),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            trim.box3(
                Vec3::new(0.0, 1.13, -0.05),
                Vec3::new(w * 0.8, 0.26, l * 0.36),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            body.box3(
                Vec3::new(0.0, 1.02, -l * 0.44),
                Vec3::new(w * 0.92, 0.07, 0.4),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            trim.box3(
                Vec3::new(0.0, 1.12, -l * 0.45),
                Vec3::new(w * 0.8, 0.2, 0.32),
                A::TEX_WHITE,
                1.0,
                dark,
            );
            trim.box3(
                Vec3::new(0.0, 0.38, l * 0.49),
                Vec3::new(w * 0.98, 0.22, 0.18),
                A::TEX_WHITE,
                1.0,
                dark,
            );
            trim.box3(
                Vec3::new(0.0, 0.38, -l * 0.49),
                Vec3::new(w * 0.98, 0.22, 0.18),
                A::TEX_WHITE,
                1.0,
                dark,
            );
        }
        KIND_SUV => {
            body.box3(
                Vec3::new(0.0, 0.72, 0.0),
                Vec3::new(w, 0.8, l),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 1.4, -0.25),
                Vec3::new(w * 0.9, 0.58, l * 0.56),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            trim.box3(
                Vec3::new(0.0, 1.42, -0.25),
                Vec3::new(w * 0.92, 0.4, l * 0.58),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            body.box3(
                Vec3::new(0.0, 1.72, -0.25),
                Vec3::new(w * 0.88, 0.08, l * 0.5),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            trim.box3(
                Vec3::new(0.0, 0.55, l * 0.49),
                Vec3::new(w, 0.3, 0.2),
                A::TEX_WHITE,
                1.0,
                dark,
            );
            trim.box3(
                Vec3::new(0.0, 0.55, -l * 0.49),
                Vec3::new(w, 0.3, 0.2),
                A::TEX_WHITE,
                1.0,
                dark,
            );
            trim.box3(
                Vec3::new(w * 0.36, 1.78, -0.25),
                Vec3::new(0.06, 0.05, l * 0.44),
                A::TEX_WHITE,
                1.0,
                chrome,
            );
            trim.box3(
                Vec3::new(-w * 0.36, 1.78, -0.25),
                Vec3::new(0.06, 0.05, l * 0.44),
                A::TEX_WHITE,
                1.0,
                chrome,
            );
        }
        KIND_VAN => {
            body.box3(
                Vec3::new(0.0, 0.55, 0.0),
                Vec3::new(w, 0.5, l),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 1.45, -0.2),
                Vec3::new(w, 1.3, l * 0.92),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            trim.box3(
                Vec3::new(0.0, 1.62, l * 0.46),
                Vec3::new(w * 0.96, 0.5, 0.06),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            trim.box3(
                Vec3::new(w * 0.48, 1.62, -0.1),
                Vec3::new(0.05, 0.5, l * 0.5),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            trim.box3(
                Vec3::new(-w * 0.48, 1.62, -0.1),
                Vec3::new(0.05, 0.5, l * 0.5),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            trim.box3(
                Vec3::new(0.0, 0.42, l * 0.5),
                Vec3::new(w, 0.28, 0.2),
                A::TEX_WHITE,
                1.0,
                dark,
            );
            trim.box3(
                Vec3::new(0.0, 0.42, -l * 0.5),
                Vec3::new(w, 0.28, 0.2),
                A::TEX_WHITE,
                1.0,
                dark,
            );
        }
        KIND_BUS => {
            body.box3(
                Vec3::new(0.0, 0.72, 0.0),
                Vec3::new(w, 0.62, l),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 1.62, -0.1),
                Vec3::new(w * 0.96, 1.12, l * 0.94),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 2.23, -0.15),
                Vec3::new(w * 0.98, 0.12, l * 0.9),
                A::TEX_WHITE,
                1.0,
                [0.82, 0.84, 0.85, 0.0],
            );
            trim.box3(
                Vec3::new(0.0, 1.82, l * 0.39),
                Vec3::new(w * 0.91, 0.68, 0.05),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            for sx in [-1.0f32, 1.0] {
                trim.box3(
                    Vec3::new(sx * w * 0.485, 1.82, -0.15),
                    Vec3::new(0.045, 0.68, l * 0.76),
                    A::TEX_WHITE,
                    1.0,
                    glass,
                );
            }
            for z in [-3.4, -1.7, 0.0, 1.7, 3.4] {
                body.box3(
                    Vec3::new(w * 0.49, 1.82, z),
                    Vec3::new(0.025, 0.75, 0.055),
                    A::TEX_WHITE,
                    1.0,
                    paint,
                );
                body.box3(
                    Vec3::new(-w * 0.49, 1.82, z),
                    Vec3::new(0.025, 0.75, 0.055),
                    A::TEX_WHITE,
                    1.0,
                    paint,
                );
            }
            body.box3(
                Vec3::new(0.0, 1.05, l * 0.485),
                Vec3::new(w * 0.88, 0.16, 0.04),
                A::TEX_WHITE,
                1.0,
                [0.15, 0.45, 0.75, 0.0],
            );
        }
        KIND_POLICE => {
            body.box3(
                Vec3::new(0.0, 0.6, 0.0),
                Vec3::new(w, 0.58, l),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 0.93, 0.7),
                Vec3::new(w * 0.94, 0.12, l * 0.32),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 0.93, -1.3),
                Vec3::new(w * 0.94, 0.12, l * 0.24),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 1.3, -0.15),
                Vec3::new(w * 0.86, 0.48, l * 0.44),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            trim.box3(
                Vec3::new(0.0, 1.31, -0.15),
                Vec3::new(w * 0.88, 0.32, l * 0.46),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            trim.box3(
                Vec3::new(0.0, 0.42, l * 0.49),
                Vec3::new(w, 0.3, 0.2),
                A::TEX_WHITE,
                1.0,
                dark,
            );
            trim.box3(
                Vec3::new(0.0, 0.42, -l * 0.49),
                Vec3::new(w, 0.3, 0.2),
                A::TEX_WHITE,
                1.0,
                dark,
            );
        }
        KIND_LUXURY => {
            // Low wedge body, cab-forward cockpit and a large rear wing.
            body.box3(
                Vec3::new(0.0, 0.43, 0.0),
                Vec3::new(w, 0.34, l),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 0.68, 0.48),
                Vec3::new(w * 0.96, 0.22, l * 0.5),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 0.98, 0.2),
                Vec3::new(w * 0.74, 0.3, l * 0.28),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            trim.box3(
                Vec3::new(0.0, 1.0, 0.28),
                Vec3::new(w * 0.76, 0.22, l * 0.29),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            body.box3(
                Vec3::new(0.0, 1.04, -l * 0.38),
                Vec3::new(w * 0.9, 0.09, 0.36),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            for sx in [-1.0f32, 1.0] {
                body.box3(
                    Vec3::new(sx * w * 0.34, 1.18, -l * 0.39),
                    Vec3::new(0.08, 0.34, 0.12),
                    A::TEX_WHITE,
                    1.0,
                    dark,
                );
            }
            trim.box3(
                Vec3::new(0.0, 0.34, l * 0.5),
                Vec3::new(w * 0.96, 0.18, 0.16),
                A::TEX_WHITE,
                1.0,
                dark,
            );
            trim.box3(
                Vec3::new(0.0, 0.34, -l * 0.5),
                Vec3::new(w * 0.96, 0.18, 0.16),
                A::TEX_WHITE,
                1.0,
                dark,
            );
        }
        KIND_CLASSIC => {
            // Boxy compact sedan with chrome bumpers and a small upright cabin.
            body.box3(
                Vec3::new(0.0, 0.58, 0.0),
                Vec3::new(w, 0.5, l),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 0.91, 0.68),
                Vec3::new(w * 0.94, 0.13, l * 0.31),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 0.91, -1.2),
                Vec3::new(w * 0.94, 0.13, l * 0.24),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 1.2, -0.22),
                Vec3::new(w * 0.82, 0.4, l * 0.4),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            trim.box3(
                Vec3::new(0.0, 1.22, -0.2),
                Vec3::new(w * 0.84, 0.26, l * 0.41),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            trim.box3(
                Vec3::new(0.0, 0.42, l * 0.51),
                Vec3::new(w * 1.02, 0.16, 0.14),
                A::TEX_WHITE,
                1.0,
                chrome,
            );
            trim.box3(
                Vec3::new(0.0, 0.42, -l * 0.51),
                Vec3::new(w * 1.02, 0.16, 0.14),
                A::TEX_WHITE,
                1.0,
                chrome,
            );
            trim.box3(
                Vec3::new(0.0, 0.36, l * 0.49),
                Vec3::new(w * 0.96, 0.2, 0.18),
                A::TEX_WHITE,
                1.0,
                dark,
            );
            trim.box3(
                Vec3::new(0.0, 0.36, -l * 0.49),
                Vec3::new(w * 0.96, 0.2, 0.18),
                A::TEX_WHITE,
                1.0,
                dark,
            );
        }
        _ => {
            body.box3(
                Vec3::new(0.0, 0.6, 0.0),
                Vec3::new(w, 0.56, l),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 0.92, 0.75),
                Vec3::new(w * 0.95, 0.12, l * 0.34),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 0.92, -1.25),
                Vec3::new(w * 0.95, 0.12, l * 0.22),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            body.box3(
                Vec3::new(0.0, 1.24, -0.2),
                Vec3::new(w * 0.85, 0.42, l * 0.4),
                A::TEX_WHITE,
                1.0,
                paint,
            );
            trim.box3(
                Vec3::new(0.0, 1.26, -0.2),
                Vec3::new(w * 0.87, 0.28, l * 0.42),
                A::TEX_WHITE,
                1.0,
                glass,
            );
            trim.box3(
                Vec3::new(0.0, 0.45, l * 0.49),
                Vec3::new(w, 0.26, 0.2),
                A::TEX_WHITE,
                1.0,
                dark,
            );
            trim.box3(
                Vec3::new(0.0, 0.45, -l * 0.49),
                Vec3::new(w, 0.26, 0.2),
                A::TEX_WHITE,
                1.0,
                dark,
            );
        }
    }

    // Dark wells stay on the body while the separate painted doors swing out.
    if !matches!(kind, KIND_BUS | KIND_SUV) {
        let door_len = door_length(kind);
        for side in [-1.0f32, 1.0] {
            trim.box3(
                Vec3::new(side * (w * 0.5 + 0.012), 0.76, -0.05),
                Vec3::new(0.02, 0.66, door_len + 0.05),
                A::TEX_WHITE,
                1.0,
                [0.025, 0.03, 0.04, 0.0],
            );
        }
    }

    let ly = if matches!(kind, KIND_SUV | KIND_LUXURY) {
        0.8
    } else if matches!(kind, KIND_VAN | KIND_BUS) {
        0.88
    } else {
        0.72
    };
    for sx in [-1.0f32, 1.0] {
        front.box3(
            Vec3::new(sx * w * 0.32, ly, l * 0.5 - 0.01),
            Vec3::new(0.42, 0.14, 0.05),
            A::TEX_WHITE,
            1.0,
            [1.0, 0.97, 0.9, 0.0],
        );
        rear.box3(
            Vec3::new(sx * w * 0.33, ly, -l * 0.5 + 0.01),
            Vec3::new(0.38, 0.14, 0.05),
            A::TEX_WHITE,
            1.0,
            [1.0, 0.1, 0.08, 0.0],
        );
    }

    let wr = if kind == KIND_BUS {
        0.47
    } else if matches!(kind, KIND_SUV | KIND_VAN) {
        0.42
    } else if kind == KIND_CLASSIC {
        0.33
    } else {
        0.36
    };
    let wz = if kind == KIND_BUS {
        3.75
    } else {
        l * 0.5 - 1.05
    };
    let wx = w * 0.5 - 0.06;
    for sz in [-1.0f32, 1.0] {
        for sx in [-1.0f32, 1.0] {
            wheels.wheel(
                Vec3::new(sx * wx, wr, sz * wz),
                wr,
                0.28,
                14,
                A::TEX_WHEEL,
                A::TEX_WHITE,
                cap_uv,
            );
        }
    }

    (body, trim, front, rear, wheels)
}

fn door_length(kind: usize) -> f32 {
    match kind {
        KIND_BUS => 3.4,
        KIND_VAN => 1.9,
        KIND_LUXURY | KIND_SPORT => 1.45,
        KIND_CLASSIC => 1.35,
        _ => 1.65,
    }
}

/// Door geometry is relative to its front hinge: x=0, panel extends toward -Z.
fn build_door(kind: usize) -> MeshBuilder {
    let s = &SPECS[kind];
    let length = door_length(kind);
    let height = if kind == KIND_BUS {
        1.35
    } else if matches!(kind, KIND_SUV | KIND_VAN) {
        0.95
    } else {
        0.78
    };
    let center_y = if kind == KIND_BUS { 1.15 } else { 0.72 };
    let mut door = MeshBuilder::new();
    door.box3(
        Vec3::new(0.0, center_y, -length * 0.5),
        Vec3::new(0.065, height, length),
        A::TEX_WHITE,
        1.0,
        [1.0, 1.0, 1.0, 0.0],
    );
    if !matches!(kind, KIND_BUS | KIND_VAN) {
        door.box3(
            Vec3::new(0.0, center_y + height * 0.42, -length * 0.46),
            Vec3::new(0.07, height * 0.42, length * 0.78),
            A::TEX_WHITE,
            1.0,
            [0.09, 0.14, 0.21, 0.0],
        );
    }
    door.box3(
        Vec3::new(
            if kind == KIND_POLICE { 0.0 } else { 0.0 },
            center_y - height * 0.1,
            -length * 0.78,
        ),
        Vec3::new(0.075, 0.055, 0.24),
        A::TEX_WHITE,
        1.0,
        [0.65, 0.66, 0.7, 0.0],
    );
    let _ = s;
    door
}

pub fn build_meshes(r: &mut Renderer, device: &wgpu::Device, wheel_uv: [f32; 4]) -> CarMeshes {
    let mut body = Vec::new();
    let mut trim = Vec::new();
    let mut front = Vec::new();
    let mut rear = Vec::new();
    let mut wheels = Vec::new();
    let mut doors = Vec::new();
    for kind in 0..KINDS {
        let (b, t, f, r2, w) = build_body(kind, wheel_uv);
        body.push(r.add_mesh(device, &b));
        trim.push(r.add_mesh(device, &t));
        front.push(r.add_mesh(device, &f));
        rear.push(r.add_mesh(device, &r2));
        wheels.push(r.add_mesh(device, &w));
        let d = build_door(kind);
        doors.push(r.add_mesh(device, &d));
    }
    let mut bar = MeshBuilder::new();
    bar.box3(
        Vec3::new(-0.28, 1.62, -0.15),
        Vec3::new(0.42, 0.14, 0.24),
        A::TEX_WHITE,
        1.0,
        [1.0, 0.2, 0.2, 0.0],
    );
    bar.box3(
        Vec3::new(0.28, 1.62, -0.15),
        Vec3::new(0.42, 0.14, 0.24),
        A::TEX_WHITE,
        1.0,
        [0.2, 0.35, 1.0, 0.0],
    );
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
    CarMeshes {
        body,
        trim,
        front,
        rear,
        wheels,
        doors,
        bar: bar_id,
        quad: quad_id,
    }
}

impl Car {
    pub fn new(kind: usize, pos: Vec3, yaw: f32, color: [f32; 4]) -> Car {
        let kind = kind.min(KINDS - 1);
        let s = &SPECS[kind];
        Car {
            kind,
            deal_id: None,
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
            ai: Ai {
                dir: Vec3::Z,
                node: (0, 0),
                cruise: 12.0,
                stuck: 0.0,
                brake_for: 0.0,
                rnd: 0.37 + pos.x * 0.13 + pos.z * 0.29,
                reverse: 0.0,
            },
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
            grounded: true,
            pitch: 0.0,
            roll: 0.0,
            doors: [
                DoorState {
                    amount: 0.0,
                    target: 0.0,
                },
                DoorState {
                    amount: 0.0,
                    target: 0.0,
                },
            ],
        }
    }

    pub fn spec(&self) -> &'static KindSpec {
        &SPECS[self.kind]
    }

    pub fn forward(&self) -> Vec3 {
        Vec3::new(self.yaw.sin(), 0.0, self.yaw.cos())
    }

    pub fn right(&self) -> Vec3 {
        Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin())
    }

    pub fn speed_kmh(&self) -> f32 {
        self.vel.length() * 3.6
    }

    /// Full render transform, including ramp pitch and collision bank.
    pub fn render_transform(&self) -> Mat4 {
        Mat4::from_translation(self.pos + Vec3::Y * 0.02)
            * Mat4::from_rotation_y(self.yaw)
            * Mat4::from_rotation_x(self.pitch)
            * Mat4::from_rotation_z(self.roll)
    }

    pub fn door_open(&self, side: DoorSide) -> bool {
        self.doors[side as usize].amount > 0.04
    }

    /// Choose the door nearest an outside observer/player position.
    pub fn door_side(&self, observer: Vec3) -> DoorSide {
        if (observer - self.pos).dot(self.right()) >= 0.0 {
            DoorSide::Right
        } else {
            DoorSide::Left
        }
    }

    pub fn open_door(&mut self, side: DoorSide, open: bool) {
        self.doors[side as usize].target = if open { 1.0 } else { 0.0 };
    }

    pub fn update_doors(&mut self, dt: f32) {
        if !dt.is_finite() {
            return;
        }
        let dt = dt.clamp(0.0, 0.1);
        // Doors cannot safely stay open at speed.
        if self.vel.length() > 7.0 {
            for door in &mut self.doors {
                door.target = 0.0;
            }
        }
        for door in &mut self.doors {
            let blend = (dt * 5.5).min(1.0);
            door.amount += (door.target - door.amount) * blend;
            if (door.target - door.amount).abs() < 0.002 {
                door.amount = door.target;
            }
            door.amount = door.amount.clamp(0.0, 1.0);
        }
    }

    pub fn door_tint(&self) -> [f32; 4] {
        if self.kind == KIND_POLICE {
            [0.92, 0.93, 0.94, 1.0]
        } else {
            self.color
        }
    }

    /// Transform for `CarMeshes.doors[kind]` on the requested side.
    pub fn door_transform(&self, side: DoorSide) -> Mat4 {
        let length = door_length(self.kind);
        let hinge = Vec3::new(
            side.sign() * (self.spec().width * 0.5 + 0.025),
            0.0,
            length * 0.5 - 0.05,
        );
        let angle = -side.sign() * self.doors[side as usize].amount * 1.12;
        self.render_transform() * Mat4::from_translation(hinge) * Mat4::from_rotation_y(angle)
    }

    pub fn drive_flying(
        &mut self,
        dt: f32,
        throttle: f32,
        steer_in: f32,
        rise: f32,
        world: &mut World,
    ) {
        self.update_doors(dt);
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let steps = ((self.vel.length() * dt / 0.8).ceil() as usize).clamp(1, 20);
        let step = dt / steps as f32;
        for _ in 0..steps {
            self.flying_step(step, throttle, steer_in, rise, world);
        }
        self.resolve_world_collisions(world);
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        if self.health <= 0.0 {
            self.health = 0.0;
            self.wrecked = true;
        }
    }

    fn flying_step(&mut self, dt: f32, throttle: f32, steer_in: f32, rise: f32, world: &mut World) {
        let s = self.spec();
        self.steer += (steer_in - self.steer) * (dt * 5.0).min(1.0);
        self.yaw += self.steer * s.steer * dt * (0.45 + self.vel.length().min(20.0) * 0.025);
        let forward = self.forward();
        let mut horizontal = Vec3::new(self.vel.x, 0.0, self.vel.z);
        horizontal += forward * throttle * s.accel * dt;
        horizontal *= (1.0 - dt * if throttle.abs() < 0.01 { 1.2 } else { 0.12 }).max(0.0);
        let max = s.max_speed * 1.4;
        if horizontal.length() > max {
            horizontal = horizontal.normalize() * max;
        }
        self.vy = (self.vy + rise * 16.0 * dt - self.vy * dt * 1.7).clamp(-9.0, 11.0);
        self.vel = horizontal + Vec3::Y * self.vy;
        let delta = self.vel * dt;
        if let Some(normal) = self.sweep_flying(delta, world) {
            self.respond_to_normal(normal, true);
        }
        world.clamp_point(&mut self.pos);
        let ground = world.ground_height(self.pos.x, self.pos.z) + 0.42;
        if self.pos.y < ground {
            let impact = -self.vy;
            self.pos.y = ground;
            self.vy = 0.0;
            self.vel.y = 0.0;
            self.grounded = true;
            if impact > 8.0 {
                self.damage((impact - 8.0) * 2.5);
            }
        } else {
            self.grounded = false;
        }
        if self.pos.y > 95.0 {
            self.pos.y = 95.0;
            self.vy = self.vy.min(0.0);
        }
        let target_pitch = (-self.vy / self.vel.length().max(1.0)).clamp(-0.4, 0.4);
        self.pitch += (target_pitch - self.pitch) * (dt * 3.0).min(1.0);
        self.roll += (-self.steer * 0.28 - self.roll) * (dt * 3.0).min(1.0);
    }

    /// Multi-ray OBB-aware flight sweep. Center and corner rays prevent a fast
    /// flying car from clipping through a building between frame samples.
    fn sweep_flying(&mut self, delta: Vec3, world: &mut World) -> Option<Vec3> {
        let distance = delta.length();
        let half_length = self.spec().len * 0.5;
        let half_width = self.spec().width * 0.5;
        if distance < 1e-5 {
            return world
                .collide_vehicle(&mut self.pos, self.yaw, half_length, half_width)
                .map(|n| Vec3::new(n.x, 0.0, n.y));
        }
        let dir = delta / distance;
        let forward = self.forward();
        let right = self.right();
        let half_l = self.spec().len * 0.42;
        let half_w = self.spec().width * 0.42;
        let offsets = [
            Vec3::ZERO,
            forward * half_l,
            -forward * half_l,
            right * half_w,
            -right * half_w,
        ];
        let mut earliest = distance;
        let mut hit_point = self.pos;
        let mut found = false;
        for offset in offsets {
            let origin = self.pos + offset + Vec3::Y * 0.65;
            if let Some(t) = world.raycast_solid(origin, dir, distance) {
                if t < earliest {
                    earliest = t.max(0.0);
                    hit_point = origin + dir * earliest;
                    found = true;
                }
            }
        }
        if found {
            let travel = (earliest - 0.08).max(0.0);
            self.pos += dir * travel;
            let normal = ray_hit_normal(world, hit_point, dir);
            if let Some(n) = world.collide_vehicle(&mut self.pos, self.yaw, half_length, half_width)
            {
                return Some(Vec3::new(n.x, 0.0, n.y));
            }
            return Some(normal);
        }
        self.pos += delta;
        world
            .collide_vehicle(&mut self.pos, self.yaw, half_length, half_width)
            .map(|n| Vec3::new(n.x, 0.0, n.y))
    }

    /// throttle: -1..1, steer: -1..1, handbrake. Physics is substepped and
    /// horizontal motion is swept by World::move_vehicle.
    pub fn drive(
        &mut self,
        dt: f32,
        throttle: f32,
        steer_in: f32,
        handbrake: bool,
        world: &mut World,
    ) {
        self.update_doors(dt);
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if self.wrecked {
            self.wrecked_step(dt, world);
            self.resolve_world_collisions(world);
            return;
        }
        let steps = ((self.vel.length() * dt / 0.9).ceil() as usize).clamp(1, 16);
        let step = dt / steps as f32;
        for _ in 0..steps {
            self.drive_step(step, throttle, steer_in, handbrake, world);
        }
        self.resolve_world_collisions(world);
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        if self.health <= 0.0 {
            self.health = 0.0;
            self.wrecked = true;
        }
    }

    fn drive_step(
        &mut self,
        dt: f32,
        throttle: f32,
        steer_in: f32,
        handbrake: bool,
        world: &mut World,
    ) {
        if world.in_water(self.pos) {
            self.brake = true;
            self.steer += (steer_in - self.steer) * (dt * 4.0).min(1.0);
            let mut horizontal = Vec3::new(self.vel.x, 0.0, self.vel.z) * (1.0 - 3.5 * dt).max(0.0);
            if let Some(normal) = self.sweep_ground(horizontal * dt, world) {
                self.respond_to_normal(normal, false);
                horizontal = Vec3::new(self.vel.x, 0.0, self.vel.z);
            }
            self.vy = (self.vy - 3.0 * dt).min(0.0);
            self.vel = horizontal + Vec3::Y * self.vy;
            let floor = world.ground_height(self.pos.x, self.pos.z) + 0.42;
            self.pos.y = self.pos.y.max(floor);
            self.grounded = self.pos.y <= floor + 0.01;
            self.pitch += (0.08 - self.pitch) * (dt * 2.0).min(1.0);
            self.roll *= (1.0 - dt * 2.0).max(0.0);
            world.clamp_point(&mut self.pos);
            return;
        }
        let s = self.spec();
        let fwd = self.forward();
        let fwd_speed = self.vel.dot(fwd);
        self.steer += (steer_in - self.steer) * (dt * 8.0).min(1.0);

        let mut acceleration = 0.0;
        if throttle > 0.01 {
            let ratio = (fwd_speed / s.max_speed).clamp(0.0, 1.0);
            acceleration += s.accel * throttle * (1.0 - ratio * 0.85);
        } else if throttle < -0.01 {
            if fwd_speed > 0.6 {
                acceleration += s.brake * throttle;
            } else {
                acceleration += 6.0 * throttle;
            }
        }
        self.brake = (throttle < -0.01 && fwd_speed > 0.6) || handbrake;
        let mut horizontal = Vec3::new(self.vel.x, 0.0, self.vel.z);
        horizontal += fwd * acceleration * dt;
        let drag = 0.55 + 0.012 * horizontal.length();
        horizontal *= (1.0 - drag * dt).max(0.0);

        let f2 = self.forward();
        let forward_speed = horizontal.dot(f2);
        let lateral = horizontal - f2 * forward_speed;
        let grip = if handbrake {
            2.2
        } else if self.grounded {
            s.grip
        } else {
            0.7
        };
        horizontal -= lateral * (grip * dt).min(1.0);

        let speed = horizontal.length();
        let cap = s.max_speed * if handbrake { 1.0 } else { 1.02 };
        if speed > cap {
            horizontal *= cap / speed;
        }

        let speed_f = (forward_speed.abs() / 7.0).clamp(0.0, 1.0);
        let high_f = 1.0 - 0.45 * (speed / s.max_speed).clamp(0.0, 1.0);
        let air_control = if self.grounded { 1.0 } else { 0.35 };
        let turn = self.steer * s.steer * speed_f * high_f * forward_speed.signum() * air_control;
        self.yaw += turn * dt;
        if handbrake && speed > 6.0 {
            self.yaw += self.steer * 0.55 * dt;
        }

        let old_pos = self.pos;
        let old_support = world.ground_height(old_pos.x, old_pos.z);
        let old_on_ramp = world.ramp_at(old_pos.xz()).is_some();
        let old_slope = ramp_slope(world, old_pos, self.forward(), s.len);
        self.vel = horizontal + Vec3::Y * self.vy;
        if let Some(normal) = self.sweep_ground(horizontal * dt, world) {
            let into = self.vel.dot(-normal).max(0.0);
            self.respond_to_normal(normal, false);
            if into > 3.0 {
                self.damage((into - 3.0) * 1.7);
            }
        }
        let new_support = world.ground_height(self.pos.x, self.pos.z);
        let new_slope = ramp_slope(world, self.pos, self.forward(), s.len);
        let vertical = step_vertical(
            self.pos.y,
            old_support,
            new_support,
            self.vy,
            self.grounded,
            dt,
            old_slope,
            horizontal.length(),
            old_on_ramp,
        );
        self.pos.y = vertical.y;
        self.vy = vertical.vy;
        self.grounded = vertical.grounded;
        self.vel.y = self.vy;
        if vertical.landing_impact > 0.0 {
            let impact = vertical.landing_impact;
            self.damage((impact - 7.0).max(0.0) * 3.8);
            let retain = (1.0 - (impact - 7.0).max(0.0) * 0.009).clamp(0.62, 1.0);
            self.vel.x *= retain;
            self.vel.z *= retain;
            if impact > 23.0 {
                self.damage(30.0);
            }
        }
        let target_pitch = if self.grounded {
            -new_slope
        } else {
            (-self.vy / horizontal.length().max(1.0)).clamp(-0.45, 0.45)
        };
        self.pitch += (target_pitch - self.pitch) * (dt * 9.0).min(1.0);
        self.roll += (-self.steer * horizontal.length() / s.max_speed * 0.06 - self.roll)
            * (dt * 6.0).min(1.0);
        world.clamp_point(&mut self.pos);
    }

    fn wrecked_step(&mut self, dt: f32, world: &mut World) {
        let mut horizontal = Vec3::new(self.vel.x, 0.0, self.vel.z) * (1.0 - 2.0 * dt).max(0.0);
        let old_support = world.ground_height(self.pos.x, self.pos.z);
        self.vel = horizontal + Vec3::Y * self.vy;
        if let Some(normal) = self.sweep_ground(horizontal * dt, world) {
            self.respond_to_normal(normal, false);
            horizontal = Vec3::new(self.vel.x, 0.0, self.vel.z);
        }
        let support = world.ground_height(self.pos.x, self.pos.z);
        let vertical = step_vertical(
            self.pos.y,
            old_support,
            support,
            self.vy,
            self.grounded,
            dt,
            0.0,
            horizontal.length(),
            false,
        );
        self.pos.y = vertical.y;
        self.vy = vertical.vy;
        self.grounded = vertical.grounded;
        self.vel.x = horizontal.x;
        self.vel.z = horizontal.z;
        self.vel.y = self.vy;
        self.hit_flash = (self.hit_flash - dt).max(0.0);
    }

    fn sweep_ground(&mut self, delta: Vec3, world: &mut World) -> Option<Vec3> {
        let s = self.spec();
        let mut normal = None;
        // Long vehicles also get front/rear circle probes. The OBB sweep remains
        // authoritative and removes residual corner penetration.
        if s.len > 6.0 {
            let radius = s.width * 0.5;
            for along in [-s.len * 0.32, s.len * 0.32] {
                let offset = self.forward() * along;
                let expected = self.pos + offset;
                let mut probe = expected;
                if let Some(n) = world.move_circle(&mut probe, Vec3::ZERO, radius) {
                    self.pos += (probe - expected) * 0.35;
                    normal = Some(Vec3::new(n.x, 0.0, n.y));
                }
            }
        }
        if let Some(n) =
            world.move_vehicle(&mut self.pos, delta, self.yaw, s.len * 0.5, s.width * 0.5)
        {
            normal = Some(Vec3::new(n.x, 0.0, n.y));
        }
        normal
    }

    /// Re-resolve static collisions after car/car impulses, explosions or any
    /// other external position change. Main should call this after pair resolution.
    pub fn resolve_world_collisions(&mut self, world: &mut World) {
        let half_length = self.spec().len * 0.5;
        let half_width = self.spec().width * 0.5;
        for _ in 0..4 {
            let mut normal = world
                .collide_vehicle(&mut self.pos, self.yaw, half_length, half_width)
                .map(|n| Vec3::new(n.x, 0.0, n.y));
            if normal.is_none()
                && self.flying
                && world
                    .raycast_solid(self.pos + Vec3::Y * 0.65, Vec3::Y, 0.1)
                    .is_some()
            {
                normal = Some(ray_hit_normal(world, self.pos, Vec3::Y));
            }
            let Some(normal) = normal else { break };
            if normal.length_squared() < 0.001 {
                break;
            }
            self.respond_to_normal(normal, self.flying);
        }
        world.clamp_point(&mut self.pos);
    }

    fn respond_to_normal(&mut self, normal: Vec3, flying: bool) {
        if normal.length_squared() < 0.001 {
            return;
        }
        let normal = normal.normalize();
        let into = self.vel.dot(-normal).max(0.0);
        if into <= 0.001 {
            return;
        }
        // Remove inward velocity, then add a small restitution bounce.
        self.vel += normal * into * 1.12;
        let tangent = self.vel - normal * self.vel.dot(normal);
        self.vel -= tangent * if flying { 0.16 } else { 0.1 };
        if into > (if flying { 10.0 } else { 14.0 }) {
            self.damage((into - if flying { 10.0 } else { 14.0 }) * 1.4);
        }
    }

    /// Road-bound autopilot retained for callers without pedestrian/time context.
    /// New game code should call `update_ai_cars` so all sensors are available.
    pub fn ai_drive(&mut self, dt: f32, world: &mut World, target: Option<Vec3>) {
        self.ai_drive_internal(dt, world, target, 0.0, &[], &[], true, usize::MAX);
    }

    fn ai_drive_internal(
        &mut self,
        dt: f32,
        world: &mut World,
        target: Option<Vec3>,
        time: f32,
        peds: &[Ped],
        snapshots: &[AiSnapshot],
        allow_signals: bool,
        self_index: usize,
    ) {
        let mut ai = self.ai;
        let target_pos = if let Some(t) = target {
            t
        } else {
            let (k, l) = ai.node;
            let base = Vec3::new(road_center(k.clamp(0, N)), 0.0, road_center(l.clamp(0, N)));
            let right = road_right(ai.dir);
            base + right * LANE_OFFSET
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
        let forward = self.forward();
        let speed = Vec3::new(self.vel.x, 0.0, self.vel.z).length();
        let lookahead = (8.0 + speed * 1.35).clamp(8.0, 34.0);
        let sensor_origin = self.pos + Vec3::Y * 0.55;
        let blocked = world.seg_blocked(
            sensor_origin,
            sensor_origin + forward * (self.spec().len * 0.5 + lookahead),
        );
        let (sensor_limit, sensor_brake) = self.ai_sensor_limit(
            world,
            time,
            target.is_some(),
            allow_signals,
            peds,
            snapshots,
            lookahead,
            self_index,
        );
        let mut desired_speed = self.ai.cruise.min(sensor_limit).max(0.0);
        let close = target.is_some() && dist < 6.0;
        let mut steer = (diff * if target.is_some() { 2.2 } else { 1.7 }).clamp(-1.0, 1.0);
        let mut throttle = if speed > desired_speed + 0.4 {
            -((speed - desired_speed) / 5.0).clamp(0.15, 1.0)
        } else {
            ((desired_speed - speed) / 4.0).clamp(0.15, 1.0)
        };
        if diff.abs() > 1.25 && !blocked && !sensor_brake {
            throttle = 0.28;
        }
        if blocked || self.ai.brake_for > 0.0 || sensor_brake || close {
            throttle = -0.85;
        }
        if target.is_some() && !blocked && !sensor_brake {
            throttle = if diff.abs() > 1.1 { 0.45 } else { 1.0 };
            desired_speed = self.spec().max_speed * 0.82;
        }
        if speed > desired_speed + 5.0 {
            throttle = -0.35;
        }

        if speed < 0.7 && throttle > 0.0 {
            self.ai.stuck += dt;
        } else {
            self.ai.stuck = (self.ai.stuck - dt * 1.5).max(0.0);
        }
        if self.ai.stuck > 2.2 {
            self.ai.reverse = 1.35;
            self.ai.stuck = 0.0;
        }
        if self.ai.reverse > 0.0 {
            self.ai.reverse -= dt;
            throttle = -0.75;
            steer = -steer * 0.65;
        }
        self.ai.brake_for = (self.ai.brake_for - dt).max(0.0);
        self.drive(dt, throttle, steer, false, world);
    }

    fn ai_sensor_limit(
        &self,
        world: &mut World,
        time: f32,
        pursuing: bool,
        allow_signals: bool,
        peds: &[Ped],
        snapshots: &[AiSnapshot],
        lookahead: f32,
        self_index: usize,
    ) -> (f32, bool) {
        let forward = self.forward();
        let right = self.right();
        let speed = self.vel.dot(forward).max(0.0);
        let mut limit = self.spec().max_speed;
        let mut brake = false;

        for (index, other) in snapshots.iter().enumerate() {
            if index == self_index
                || !other.alive
                || (other.pos - self.pos).length_squared() < 0.0025
                || (other.pos.y - self.pos.y).abs() > 2.4
            {
                continue;
            }
            let relative = other.pos - self.pos;
            let longitudinal = relative.dot(forward);
            let lateral = relative.dot(right).abs();
            let combined_width = self.spec().width * 0.5 + other.width * 0.5 + 0.45;
            if longitudinal > -1.5 && longitudinal < lookahead && lateral < combined_width {
                let projected_other_half = other.forward.dot(forward).abs() * other.half_length
                    + other.right.dot(forward).abs() * other.half_width;
                let gap = longitudinal - self.spec().len * 0.5 - projected_other_half;
                let other_speed = other.vel.dot(forward).max(0.0);
                let allowed = following_speed_limit(gap, other_speed, speed);
                limit = limit.min(allowed);
                if gap < 3.2 || (speed - other_speed > 4.0 && gap < 7.0) {
                    brake = true;
                }
            }
        }

        for ped in peds {
            if ped.dead {
                continue;
            }
            let relative = ped.pos - self.pos;
            let longitudinal = relative.dot(forward);
            let lateral = relative.dot(right).abs();
            if longitudinal > -1.0
                && longitudinal < lookahead
                && lateral < self.spec().width * 0.5 + 0.75
            {
                let allowed = ((longitudinal - 2.0) * 1.25).max(0.0);
                limit = limit.min(allowed);
                if longitudinal < 6.0 {
                    brake = true;
                }
            }
        }

        if allow_signals && !pursuing {
            let signal_pos = self.pos + forward * lookahead.min(18.0);
            if let Some(SignalState::Stop) = world.traffic_signal(signal_pos.xz(), time) {
                limit = limit.min((lookahead * 0.35).max(0.0));
                brake = true;
            }
            if !pursuing {
                let (k, l) = self.ai.node;
                let node = Vec3::new(road_center(k.clamp(0, N)), 0.0, road_center(l.clamp(0, N)));
                let along = (node - self.pos).dot(forward);
                if along > 0.0 && along < 22.0 {
                    if let Some(SignalState::Stop) = world.traffic_signal(node.xz(), time) {
                        limit =
                            limit.min((2.0 * self.spec().brake * (along - 7.0).max(0.0)).sqrt());
                        if along < 9.0 {
                            brake = true;
                        }
                    }
                }
            }
        }
        (limit, brake)
    }

    pub fn damage(&mut self, d: f32) {
        if !d.is_finite() {
            return;
        }
        self.health -= d.max(0.0);
        self.hit_flash = 0.25;
        if self.health <= 0.0 {
            self.health = 0.0;
            self.wrecked = true;
        }
    }
}

const LANE_OFFSET: f32 = 3.8;

#[derive(Clone, Copy)]
struct AiSnapshot {
    pos: Vec3,
    forward: Vec3,
    right: Vec3,
    vel: Vec3,
    half_length: f32,
    half_width: f32,
    width: f32,
    alive: bool,
}

/// Update all traffic/cop cars with a coherent snapshot of other vehicles.
/// Taking the snapshot first avoids aliasing `&mut cars` while sensing traffic.
pub fn update_ai_cars(
    cars: &mut [Car],
    dt: f32,
    world: &mut World,
    time: f32,
    peds: &[Ped],
    target: Option<Vec3>,
) {
    let snapshots: Vec<AiSnapshot> = cars
        .iter()
        .map(|car| AiSnapshot {
            pos: car.pos,
            forward: car.forward(),
            right: car.right(),
            vel: car.vel,
            half_length: car.spec().len * 0.5,
            half_width: car.spec().width * 0.5,
            width: car.spec().width,
            alive: car.alive,
        })
        .collect();
    for (index, car) in cars.iter_mut().enumerate() {
        if !car.alive {
            continue;
        }
        match car.driver {
            Driver::Traffic => {
                car.ai_drive_internal(dt, world, None, time, peds, &snapshots, true, index);
            }
            Driver::Cop if !car.cops_out => {
                car.ai_drive_internal(dt, world, target, time, peds, &snapshots, false, index);
            }
            _ => {}
        }
    }
}

fn following_speed_limit(gap: f32, other_speed: f32, own_speed: f32) -> f32 {
    if gap < 0.0 {
        return 0.0;
    }
    let comfortable = (gap - 1.8).max(0.0) * 0.9;
    let closing = (own_speed - other_speed).max(0.0);
    (other_speed + comfortable - closing * 0.35).clamp(0.0, 60.0)
}

fn road_right(dir: Vec3) -> Vec3 {
    Vec3::new(dir.z, 0.0, -dir.x)
}

fn ramp_slope(world: &World, pos: Vec3, forward: Vec3, length: f32) -> f32 {
    let wheelbase = (length * 0.62).max(1.0);
    let front = world.ramp_height((pos + forward * wheelbase * 0.5).xz());
    let rear = world.ramp_height((pos - forward * wheelbase * 0.5).xz());
    match (front, rear) {
        (Some(front), Some(rear)) => ((front - rear) / wheelbase).clamp(-0.65, 0.65),
        (Some(height), None) => {
            ((height - world.ground_height(pos.x, pos.z)) / (wheelbase * 0.5)).clamp(0.0, 0.65)
        }
        (None, Some(height)) => {
            ((world.ground_height(pos.x, pos.z) - height) / (wheelbase * 0.5)).clamp(-0.65, 0.0)
        }
        (None, None) => 0.0,
    }
}

#[derive(Clone, Copy, Debug)]
struct VerticalStep {
    y: f32,
    vy: f32,
    grounded: bool,
    landing_impact: f32,
}

/// Pure vertical/ramp transition used by normal cars and covered by tests.
fn step_vertical(
    y: f32,
    old_support: f32,
    new_support: f32,
    vy: f32,
    grounded: bool,
    dt: f32,
    ramp_slope: f32,
    horizontal_speed: f32,
    old_on_ramp: bool,
) -> VerticalStep {
    if grounded {
        let dropping_off = old_on_ramp
            && ramp_slope > 0.015
            && old_support - new_support > 0.035
            && horizontal_speed > 3.0;
        if dropping_off {
            let launch_speed = (horizontal_speed * ramp_slope.max(0.06)).clamp(0.0, 15.0);
            return VerticalStep {
                y: old_support + 0.02,
                vy: launch_speed,
                grounded: false,
                landing_impact: 0.0,
            };
        }
        return VerticalStep {
            y: new_support,
            vy: 0.0,
            grounded: true,
            landing_impact: 0.0,
        };
    }

    let next_vy = vy - 18.0 * dt;
    let next_y = y + next_vy * dt;
    if next_y <= new_support && next_vy <= 0.0 {
        VerticalStep {
            y: new_support,
            vy: 0.0,
            grounded: true,
            landing_impact: -next_vy,
        }
    } else {
        VerticalStep {
            y: next_y,
            vy: next_vy,
            grounded: false,
            landing_impact: 0.0,
        }
    }
}

fn ray_hit_normal(world: &World, point: Vec3, direction: Vec3) -> Vec3 {
    let mut best = f32::INFINITY;
    let mut normal = Vec3::new(-direction.x, 0.0, -direction.z).normalize_or_zero();
    for (index, building) in world.buildings.iter().enumerate() {
        if world.building_is_destroyed(index) {
            continue;
        }
        let bb = building.bb;
        if point.x < bb.min.x - 0.3
            || point.x > bb.max.x + 0.3
            || point.z < bb.min.y - 0.3
            || point.z > bb.max.y + 0.3
            || point.y > bb.height + 0.5
        {
            continue;
        }
        let candidates = [
            ((point.x - bb.min.x).abs(), Vec3::NEG_X),
            ((point.x - bb.max.x).abs(), Vec3::X),
            ((point.z - bb.min.y).abs(), Vec3::NEG_Z),
            ((point.z - bb.max.y).abs(), Vec3::Z),
            ((point.y - bb.height).abs(), Vec3::Y),
        ];
        for (distance, candidate) in candidates {
            if distance < best {
                best = distance;
                normal = candidate;
            }
        }
    }
    if normal.length_squared() < 0.001 {
        Vec3::Y
    } else {
        normal
    }
}

#[derive(Clone, Copy)]
struct Obb {
    center: Vec2,
    forward: Vec2,
    right: Vec2,
    half_length: f32,
    half_width: f32,
}

impl Obb {
    fn from_car(car: &Car) -> Obb {
        let forward = car.forward();
        Obb {
            center: car.pos.xz(),
            forward: Vec2::new(forward.x, forward.z),
            right: Vec2::new(forward.z, -forward.x),
            half_length: car.spec().len * 0.5,
            half_width: car.spec().width * 0.5,
        }
    }

    fn radius(self, axis: Vec2) -> f32 {
        self.half_length * self.forward.dot(axis).abs()
            + self.half_width * self.right.dot(axis).abs()
    }
}

fn obb_collision(a: Obb, b: Obb) -> Option<(Vec2, f32)> {
    let mut minimum = f32::INFINITY;
    let mut normal = Vec2::ZERO;
    for axis in [a.forward, a.right, b.forward, b.right] {
        let axis = axis.normalize_or_zero();
        if axis.length_squared() < 0.001 {
            continue;
        }
        let delta = b.center - a.center;
        let along = delta.dot(axis);
        let overlap = a.radius(axis) + b.radius(axis) - along.abs();
        if overlap <= 0.0 {
            return None;
        }
        if overlap < minimum {
            minimum = overlap;
            normal = if along >= 0.0 { axis } else { -axis };
        }
    }
    (minimum.is_finite() && normal.length_squared() > 0.001).then_some((normal, minimum))
}

/// Resolve one car/car pair with OBB SAT, mass-weighted separation and a normal
/// impulse. Returns closing speed for effects; main should re-resolve both cars
/// against the world afterwards.
pub fn resolve_car_pair(a: &mut Car, b: &mut Car) -> Option<f32> {
    if !a.alive || !b.alive || (a.pos.y - b.pos.y).abs() > 2.2 {
        return None;
    }
    let (normal, penetration) = obb_collision(Obb::from_car(a), Obb::from_car(b))?;
    let mass_a = (a.spec().len * a.spec().width).max(1.0);
    let mass_b = (b.spec().len * b.spec().width).max(1.0);
    let inverse_a = 1.0 / mass_a;
    let inverse_b = 1.0 / mass_b;
    let inverse_sum = inverse_a + inverse_b;
    let normal3 = Vec3::new(normal.x, 0.0, normal.y);
    let correction = penetration + 0.002;
    a.pos -= normal3 * correction * (inverse_a / inverse_sum);
    b.pos += normal3 * correction * (inverse_b / inverse_sum);

    let closing = (a.vel - b.vel).dot(normal3).max(0.0);
    if closing > 0.0 {
        let impulse = closing * 1.16 / inverse_sum;
        a.vel -= normal3 * impulse * inverse_a;
        b.vel += normal3 * impulse * inverse_b;
        if closing > 4.0 {
            let damage = (closing - 4.0) * 1.35;
            a.damage(damage);
            b.damage(damage);
        }
    }
    Some(closing)
}

pub fn wrap_angle(mut a: f32) -> f32 {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

fn traffic_kind(rng: &mut Rng) -> usize {
    let total: f32 = TRAFFIC_WEIGHTS.iter().sum();
    let mut roll = rng.f() * total;
    for (kind, weight) in TRAFFIC_WEIGHTS.iter().enumerate() {
        if *weight <= 0.0 {
            continue;
        }
        roll -= *weight;
        if roll <= 0.0 {
            return kind;
        }
    }
    KIND_SEDAN
}

/// Spawn only on a clear piece of the correct-side lane. `occupied` should be
/// the current car list; `avoid` is normally the player position.
pub fn spawn_traffic_car(
    rng: &mut Rng,
    world: &mut World,
    occupied: &[Car],
    avoid: Vec3,
) -> Option<Car> {
    for _ in 0..96 {
        let k = rng.irange(1, N - 1);
        let l = rng.irange(1, N - 1);
        let horizontal = rng.chance(0.5);
        let dir = if horizontal {
            if rng.chance(0.5) {
                Vec3::X
            } else {
                Vec3::NEG_X
            }
        } else if rng.chance(0.5) {
            Vec3::Z
        } else {
            Vec3::NEG_Z
        };
        let along = rng.range(-19.0, 19.0);
        let base = if horizontal {
            Vec3::new(road_center(k), 0.0, road_center(l))
        } else {
            Vec3::new(road_center(k), 0.0, road_center(l))
        };
        let movement = if horizontal { Vec3::X } else { Vec3::Z };
        let mut pos = base + movement * along + road_right(dir) * LANE_OFFSET;
        pos.y = world.ground_height(pos.x, pos.z);
        if pos.distance(avoid) < 55.0 {
            continue;
        }
        let yaw = dir.x.atan2(dir.z);
        let kind = traffic_kind(rng);
        let candidate = Car::new(kind, pos, yaw, palette_color(rng, kind));
        let before = pos;
        world.collide_vehicle(
            &mut pos,
            yaw,
            candidate.spec().len * 0.5,
            candidate.spec().width * 0.5,
        );
        if before.distance(pos) > 0.15 {
            continue;
        }
        let candidate_obb = Obb::from_car(&candidate);
        if occupied.iter().any(|other| {
            other.alive && obb_collision(candidate_obb, Obb::from_car(other)).is_some()
        }) {
            continue;
        }
        let mut car = candidate;
        car.pos = pos;
        car.driver = Driver::Traffic;
        car.ai.dir = dir;
        car.ai.node = (k, l);
        car.ai.cruise = rng.range(8.5, 14.5);
        return Some(car);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_classes_are_appended_and_have_distinct_performance() {
        assert_eq!(KIND_LUXURY, 6);
        assert_eq!(KIND_CLASSIC, 7);
        assert_eq!(KINDS, SPECS.len());
        assert_eq!(KINDS, TRAFFIC_WEIGHTS.len());
        assert_eq!(SPECS[KIND_LUXURY].name, "Ламборгини");
        assert_eq!(SPECS[KIND_CLASSIC].name, "Жигули");
        assert!(SPECS[KIND_LUXURY].max_speed > SPECS[KIND_SPORT].max_speed);
        assert!(SPECS[KIND_CLASSIC].max_speed < SPECS[KIND_SEDAN].max_speed);
        assert!(TRAFFIC_WEIGHTS[KIND_LUXURY] > 0.0);
        assert!(TRAFFIC_WEIGHTS[KIND_CLASSIC] > 0.0);
    }

    #[test]
    fn weighted_spawn_can_select_every_traffic_class() {
        let mut rng = Rng::new(12345);
        let mut seen = [false; KINDS];
        for _ in 0..2000 {
            seen[traffic_kind(&mut rng)] = true;
        }
        for kind in 0..KINDS {
            assert_eq!(seen[kind], TRAFFIC_WEIGHTS[kind] > 0.0, "kind {kind}");
        }
    }

    #[test]
    fn doors_choose_side_and_animate() {
        let mut car = Car::new(KIND_SEDAN, Vec3::ZERO, 0.0, [1.0; 4]);
        assert_eq!(car.door_side(Vec3::new(3.0, 0.0, 0.0)), DoorSide::Right);
        assert_eq!(car.door_side(Vec3::new(-3.0, 0.0, 0.0)), DoorSide::Left);
        car.open_door(DoorSide::Right, true);
        car.update_doors(0.5);
        assert!(car.door_open(DoorSide::Right));
        assert!(!car.door_open(DoorSide::Left));
        assert_ne!(car.door_transform(DoorSide::Right), car.render_transform());
        car.yaw = PI * 0.5;
        let expected_hinge = car.pos
            + Vec3::Y * 0.02
            + car.right() * (car.spec().width * 0.5 + 0.025)
            + car.forward() * (door_length(car.kind) * 0.5 - 0.05);
        assert!(
            (car.door_transform(DoorSide::Right)
                .transform_point3(Vec3::ZERO)
                - expected_hinge)
                .length()
                < 0.001
        );
        car.open_door(DoorSide::Right, false);
        for _ in 0..20 {
            car.update_doors(0.1);
        }
        assert!(!car.door_open(DoorSide::Right));
    }

    #[test]
    fn obb_detects_bus_length_and_pair_impulse_removes_closing_speed() {
        let mut bus = Car::new(KIND_BUS, Vec3::new(0.0, 0.0, -3.0), 0.0, [1.0; 4]);
        let mut sedan = Car::new(KIND_SEDAN, Vec3::new(0.0, 0.0, 3.0), 0.0, [1.0; 4]);
        bus.vel = Vec3::Z * 10.0;
        assert!(obb_collision(Obb::from_car(&bus), Obb::from_car(&sedan)).is_some());
        let impact = resolve_car_pair(&mut bus, &mut sedan).unwrap();
        assert!(impact > 9.0, "closing speed was {impact}");
        assert!(bus.vel.dot(Vec3::Z) < sedan.vel.dot(Vec3::Z));
        assert!(bus.health < bus.max_health);
        assert!(sedan.health < sedan.max_health);
    }

    #[test]
    fn normal_response_removes_inward_speed_and_adds_small_bounce() {
        let mut car = Car::new(KIND_SEDAN, Vec3::ZERO, 0.0, [1.0; 4]);
        car.vel = Vec3::Z * 12.0;
        car.respond_to_normal(Vec3::NEG_Z, false);
        assert!(car.vel.z < 0.0, "inward speed must be removed");
        assert!(car.vel.z > -2.0, "bounce should be small");
    }

    #[test]
    fn separated_boxes_do_not_collide() {
        let a = Car::new(KIND_BUS, Vec3::ZERO, 0.0, [1.0; 4]);
        let b = Car::new(KIND_SEDAN, Vec3::new(12.0, 0.0, 0.0), 0.0, [1.0; 4]);
        assert!(obb_collision(Obb::from_car(&a), Obb::from_car(&b)).is_none());
    }

    #[test]
    fn ramp_lip_launches_and_airborne_car_lands_with_impact() {
        let launch = step_vertical(2.0, 2.0, 0.0, 0.0, true, 1.0 / 60.0, 0.35, 12.0, true);
        assert!(!launch.grounded);
        assert!(launch.vy > 3.0);
        assert_eq!(launch.landing_impact, 0.0);

        let landing = step_vertical(0.2, 0.0, 0.0, -10.0, false, 1.0 / 30.0, 0.0, 0.0, false);
        assert!(landing.grounded);
        assert_eq!(landing.y, 0.0);
        assert_eq!(landing.vy, 0.0);
        assert!(landing.landing_impact > 10.0);
    }

    #[test]
    fn climbing_ramp_follows_surface_without_false_launch() {
        let step = step_vertical(0.5, 0.5, 0.8, 0.0, true, 1.0 / 60.0, 0.3, 10.0, true);
        assert!(step.grounded);
        assert_eq!(step.y, 0.8);
        assert_eq!(step.vy, 0.0);
    }

    #[test]
    fn following_sensor_stops_for_closed_gap() {
        assert_eq!(following_speed_limit(-0.5, 0.0, 12.0), 0.0);
        assert!(following_speed_limit(2.0, 0.0, 12.0) < following_speed_limit(15.0, 8.0, 12.0));
    }
}
