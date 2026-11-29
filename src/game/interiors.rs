use std::collections::BTreeMap;

use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::assets as A;
use crate::game::peds::Appearance;
use crate::game::places::{Place, PlaceKind};
use crate::gfx::mesh::MeshBuilder;
use crate::gfx::renderer::{DrawData, Instance, MeshId, Renderer};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InteriorBounds {
    pub min: Vec2,
    pub max: Vec2,
}

impl InteriorBounds {
    pub fn clamp_point(&self, p: &mut Vec3, radius: f32) {
        let radius = radius.max(0.0);
        if self.max.x - self.min.x <= radius * 2.0 {
            p.x = (self.min.x + self.max.x) * 0.5;
        } else {
            p.x = p.x.clamp(self.min.x + radius, self.max.x - radius);
        }
        if self.max.y - self.min.y <= radius * 2.0 {
            p.z = (self.min.y + self.max.y) * 0.5;
        } else {
            p.z = p.z.clamp(self.min.y + radius, self.max.y - radius);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Collider {
    pub min: Vec3,
    pub max: Vec3,
}

impl Collider {
    fn new(x: f32, z: f32, w: f32, d: f32, h: f32) -> Self {
        Self {
            min: Vec3::new(x - w * 0.5, 0.0, z - d * 0.5),
            max: Vec3::new(x + w * 0.5, h, z + d * 0.5),
        }
    }

    pub fn push_circle(&self, p: &mut Vec3, radius: f32) -> Option<Vec2> {
        if p.y + radius * 2.0 <= self.min.y || p.y - radius >= self.max.y {
            return None;
        }
        let closest = Vec2::new(
            p.x.clamp(self.min.x, self.max.x),
            p.z.clamp(self.min.z, self.max.z),
        );
        let delta = Vec2::new(p.x, p.z) - closest;
        let distance = delta.length();
        if distance >= radius {
            return None;
        }
        let push = if distance > 1e-4 {
            delta / distance * (radius - distance)
        } else {
            let dx = (self.max.x + radius - p.x).min(p.x - self.min.x + radius);
            let dz = (self.max.z + radius - p.z).min(p.z - self.min.z + radius);
            if dx < dz {
                Vec2::new(
                    if p.x < (self.min.x + self.max.x) * 0.5 {
                        -dx
                    } else {
                        dx
                    },
                    0.0,
                )
            } else {
                Vec2::new(
                    0.0,
                    if p.z < (self.min.z + self.max.z) * 0.5 {
                        -dz
                    } else {
                        dz
                    },
                )
            }
        };
        p.x += push.x;
        p.z += push.y;
        Some(push.normalize_or_zero())
    }

    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<f32> {
        let mut near: f32 = -1e9;
        let mut far: f32 = 1e9;
        for (o, d, mn, mx) in [
            (origin.x, dir.x, self.min.x, self.max.x),
            (origin.y, dir.y, self.min.y, self.max.y),
            (origin.z, dir.z, self.min.z, self.max.z),
        ] {
            if d.abs() < 1e-6 {
                if o < mn || o > mx {
                    return None;
                }
            } else {
                let mut a = (mn - o) / d;
                let mut b = (mx - o) / d;
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
                near = near.max(a);
                far = far.min(b);
            }
        }
        (far >= near.max(0.0) && near < max_t).then_some(near.max(0.0))
    }
}

#[derive(Clone, Copy)]
pub struct InteriorItem {
    pub mesh: MeshId,
    pub matrix: Mat4,
    pub tint: [f32; 4],
    pub emissive: f32,
}

#[derive(Clone, Copy)]
pub struct NpcSpawn {
    pub pos: Vec3,
    pub yaw: f32,
    pub appearance: Appearance,
    pub stalker: bool,
}

#[derive(Clone)]
pub struct InteriorTemplate {
    pub items: Vec<InteriorItem>,
    pub colliders: Vec<Collider>,
    pub npcs: Vec<NpcSpawn>,
    pub counter: Option<Vec3>,
    pub secret: Vec3,
    pub bounds: InteriorBounds,
    pub spawn: Vec3,
    pub exit: Vec3,
    pub horror: bool,
    pub reward: u32,
}

pub struct InteriorCatalog {
    templates: BTreeMap<u8, InteriorTemplate>,
}

#[derive(Clone, Copy)]
pub struct InteriorNpc {
    pub pos: Vec3,
    pub yaw: f32,
    pub appearance: Appearance,
    pub health: f32,
    pub dead: bool,
    pub robbed: bool,
    pub death_time: f32,
    pub stalker: bool,
}

impl InteriorNpc {
    pub fn state(&self) -> InteriorNpcState {
        InteriorNpcState {
            health: self.health,
            dead: self.dead,
            robbed: self.robbed,
            death_time: self.death_time,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct InteriorNpcState {
    pub health: f32,
    pub dead: bool,
    pub robbed: bool,
    pub death_time: f32,
}

pub struct Interior {
    pub place: Place,
    pub template: InteriorTemplate,
    pub npcs: Vec<InteriorNpc>,
    pub secret_collected: bool,
    pub secret_available: bool,
    pub reward_claimed: bool,
    pub stalker: Option<usize>,
    pub exit: Vec3,
    stalker_side: f32,
    stalker_stuck: f32,
}

impl Interior {
    pub fn from_template(
        place: Place,
        template: InteriorTemplate,
        secret_collected: bool,
        states: &[InteriorNpcState],
    ) -> Self {
        let npcs: Vec<InteriorNpc> = template
            .npcs
            .iter()
            .enumerate()
            .map(|(index, npc)| {
                let state = states.get(index);
                let health = state
                    .map(|state| state.health)
                    .filter(|health| health.is_finite())
                    .unwrap_or(80.0)
                    .clamp(0.0, 80.0);
                InteriorNpc {
                    pos: npc.pos,
                    yaw: npc.yaw,
                    appearance: npc.appearance,
                    dead: state.map(|state| state.dead).unwrap_or(false) || health <= 0.0,
                    robbed: state.map(|state| state.robbed).unwrap_or(false),
                    death_time: state
                        .map(|state| state.death_time)
                        .filter(|time| time.is_finite())
                        .unwrap_or(0.0)
                        .max(0.0),
                    health,
                    stalker: npc.stalker,
                }
            })
            .collect();
        let stalker = npcs.iter().position(|npc| npc.stalker && !npc.dead);
        let reward_claimed = place.kind == PlaceKind::HorrorHouse && secret_collected;
        let exit = template.exit;
        Self {
            place,
            template,
            npcs,
            secret_collected,
            secret_available: place.has_secret(),
            reward_claimed,
            stalker,
            exit,
            stalker_side: 1.0,
            stalker_stuck: 0.0,
        }
    }

    pub fn spawn_position(&self) -> Vec3 {
        self.template.spawn
    }

    pub fn is_horror_house(&self) -> bool {
        self.place.kind == PlaceKind::HorrorHouse && self.template.horror
    }

    /// The HorrorHouse reward can only be claimed once per saved place id. The caller
    /// persists `secret_collected`, which is also restored by `from_template`.
    pub fn claim_reward(&mut self) -> Option<u32> {
        if !self.is_horror_house() || self.reward_claimed {
            return None;
        }
        self.reward_claimed = true;
        self.secret_collected = true;
        self.secret_available = false;
        Some(self.template.reward)
    }

    /// Advances the black silhouette only while this interior instance exists. Bounds and
    /// furniture collision keep it inside the abandoned mansion.
    pub fn update_horror(&mut self, dt: f32, target: Vec3) -> bool {
        if !self.is_horror_house() || !dt.is_finite() || dt <= 0.0 || !target.is_finite() {
            return false;
        }
        let Some(index) = self.stalker else {
            return false;
        };
        let Some(npc) = self.npcs.get(index) else {
            return false;
        };
        if npc.dead {
            return false;
        }
        let mut goal = target;
        self.template.bounds.clamp_point(&mut goal, 0.42);
        let delta = Vec3::new(goal.x - npc.pos.x, 0.0, goal.z - npc.pos.z);
        if delta.length() <= 0.75 {
            return false;
        }
        let desired = delta.normalize();
        let side = self.stalker_side;
        let mut direction = desired;
        let mut best_score = f32::NEG_INFINITY;
        for offset in [0.0, side * 0.7, -side * 0.7, side * 1.35, -side * 1.35, std::f32::consts::PI] {
            let candidate = Vec3::new(
                desired.x * offset.cos() + desired.z * offset.sin(),
                0.0,
                desired.z * offset.cos() - desired.x * offset.sin(),
            );
            let blocked = self.raycast(npc.pos + Vec3::Y * 0.7, candidate, 1.4).is_some();
            let score = candidate.dot(desired) - if blocked { 2.5 } else { 0.0 } - offset.abs() * 0.05;
            if score > best_score {
                best_score = score;
                direction = candidate;
            }
        }
        let step = direction * (2.65 * dt.min(0.1));
        let before = match self.npcs.get(index) {
            Some(npc) => npc.pos,
            None => return false,
        };
        {
            let Some(current) = self.npcs.get_mut(index) else {
                return false;
            };
            current.pos += step;
            current.yaw = direction.x.atan2(direction.z);
        }
        let mut resolved = match self.npcs.get(index) {
            Some(npc) => npc.pos,
            None => return false,
        };
        let _ = self.collide(&mut resolved, 0.42);
        if let Some(current) = self.npcs.get_mut(index) {
            current.pos = resolved;
        }
        let after = match self.npcs.get(index) {
            Some(npc) => npc.pos,
            None => return false,
        };
        let moved = Vec3::new(after.x - before.x, 0.0, after.z - before.z).length_squared() > 1e-8;
        if moved {
            self.stalker_stuck = 0.0;
        } else {
            self.stalker_stuck += dt;
            if self.stalker_stuck >= 0.3 {
                self.stalker_side = -self.stalker_side;
                self.stalker_stuck = 0.0;
            }
        }
        moved
    }

    pub fn npc_states(&self) -> Vec<InteriorNpcState> {
        self.npcs.iter().map(InteriorNpc::state).collect()
    }

    pub fn collide(&self, p: &mut Vec3, radius: f32) -> Option<Vec2> {
        if !p.is_finite() || !radius.is_finite() || radius < 0.0 {
            return None;
        }
        self.template.bounds.clamp_point(p, radius);
        let mut normal = None;
        for _ in 0..3 {
            let mut changed = false;
            for collider in &self.template.colliders {
                if let Some(n) = collider.push_circle(p, radius) {
                    normal = Some(n);
                    changed = true;
                }
            }
            self.template.bounds.clamp_point(p, radius);
            if !changed {
                break;
            }
        }
        normal
    }

    pub fn move_circle(&mut self, p: &mut Vec3, delta: Vec3, radius: f32) -> Option<Vec2> {
        if !p.is_finite() || !delta.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        let length = delta.length();
        let mut normal = self.collide(p, radius);
        if length <= 1e-5 {
            return normal;
        }
        let steps = (length / 0.22).ceil().max(1.0).min(256.0) as usize;
        let step = delta / steps as f32;
        for _ in 0..steps {
            *p += step;
            if let Some(n) = self.collide(p, radius) {
                normal = Some(n);
            }
        }
        normal
    }

    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<f32> {
        let mut best = max_t;
        for collider in &self.template.colliders {
            if let Some(t) = collider.raycast(origin, dir, best) {
                best = t;
            }
        }
        (best < max_t).then_some(best)
    }

    pub fn draw(&self, draw: &mut DrawData) {
        for item in &self.template.items {
            let instance = Instance::new(item.matrix, item.tint).emissive(item.emissive);
            draw.push_opaque(item.mesh, vec![instance]);
        }
    }
}

impl InteriorCatalog {
    pub fn new(renderer: &mut Renderer, device: &wgpu::Device) -> Self {
        let mut templates = BTreeMap::new();
        for kind in [2u8, 3, 4, 7, 8, 9, 10, 17, 18, 19, 20] {
            templates.insert(kind, build_template(kind, renderer, device));
        }
        Self { templates }
    }

    pub fn enter(
        &self,
        place: Place,
        collected: &BTreeMap<usize, bool>,
        states: &[InteriorNpcState],
    ) -> Option<Interior> {
        let template_kind = match place.kind {
            PlaceKind::House => 2,
            PlaceKind::Apartment => 3,
            PlaceKind::Secret => 4,
            PlaceKind::WeaponShop => 7,
            PlaceKind::ClothingShop => 8,
            PlaceKind::GroceryShop => 9,
            PlaceKind::Abandoned => 10,
            PlaceKind::Restaurant => 17,
            PlaceKind::CarDealership => 18,
            PlaceKind::NuclearSite => 19,
            PlaceKind::HorrorHouse => 20,
            _ => return None,
        };
        let template = self.templates.get(&template_kind)?.clone();
        let secret_collected = collected.get(&place.id).copied().unwrap_or(false);
        Some(Interior::from_template(
            place,
            template,
            secret_collected,
            states,
        ))
    }
}

fn build_template(kind: u8, renderer: &mut Renderer, device: &wgpu::Device) -> InteriorTemplate {
    let mut structure = MeshBuilder::new();
    let mut lights = MeshBuilder::new();
    let mut colliders = Vec::new();
    let white = [0.78, 0.8, 0.82, 0.0];
    let wood = [0.34, 0.22, 0.13, 0.0];
    let dark = [0.1, 0.12, 0.15, 0.0];

    let (width, depth, wall_height) = match kind {
        20 => (44.0, 34.0, 7.0),
        18 => (28.0, 22.0, 5.5),
        17 | 19 => (24.0, 20.0, 5.0),
        _ => (18.0, 18.0, 4.5),
    };
    let half_w = width * 0.5;
    let half_d = depth * 0.5;
    let wall = if kind == 20 {
        [0.16, 0.12, 0.17, 0.0]
    } else if kind == 10 {
        [0.42, 0.43, 0.4, 0.0]
    } else {
        white
    };
    let floor_color = if kind == 20 {
        [0.12, 0.1, 0.13, 0.0]
    } else if kind == 17 {
        [0.5, 0.3, 0.18, 0.0]
    } else if kind == 19 {
        [0.32, 0.36, 0.3, 0.0]
    } else {
        [0.52, 0.46, 0.39, 0.0]
    };
    structure.box3(
        Vec3::new(0.0, -0.12, 0.0),
        Vec3::new(width, 0.24, depth),
        A::TEX_CABIN,
        0.3,
        floor_color,
    );
    structure.box3(
        Vec3::new(0.0, wall_height, 0.0),
        Vec3::new(width, 0.2, depth),
        A::TEX_SIDEWALK,
        0.4,
        wall,
    );
    for (x, z, w, d) in [
        (-half_w + 0.15, 0.0, 0.3, depth),
        (half_w - 0.15, 0.0, 0.3, depth),
        (0.0, -half_d + 0.15, width, 0.3),
    ] {
        structure.box3(
            Vec3::new(x, wall_height * 0.5, z),
            Vec3::new(w, wall_height, d),
            A::TEX_BRICK,
            0.28,
            wall,
        );
    }
    let door_width = if kind == 20 { 6.0 } else { 4.0 };
    let front_width = (width - door_width) * 0.5;
    for side in [-1.0f32, 1.0] {
        structure.box3(
            Vec3::new(
                side * (door_width * 0.5 + front_width * 0.5),
                wall_height * 0.5,
                half_d - 0.15,
            ),
            Vec3::new(front_width, wall_height, 0.3),
            A::TEX_BRICK,
            0.28,
            wall,
        );
        structure.box3(
            Vec3::new(side * door_width * 0.5, wall_height * 0.5, half_d - 0.1),
            Vec3::new(0.25, wall_height, 0.4),
            A::TEX_METAL,
            1.0,
            dark,
        );
    }
    structure.box3(
        Vec3::new(0.0, wall_height - 0.25, half_d - 0.1),
        Vec3::new(door_width, 0.3, 0.4),
        A::TEX_METAL,
        1.0,
        dark,
    );
    let light_count = if kind == 20 { 5 } else { 2 };
    for i in 0..light_count {
        let x = if light_count == 1 {
            0.0
        } else {
            -half_w * 0.55 + i as f32 * (half_w * 1.1 / (light_count - 1) as f32)
        };
        structure.box3(
            Vec3::new(x, wall_height - 0.22, 0.0),
            Vec3::new(2.6, 0.12, 1.2),
            A::TEX_METAL,
            1.0,
            dark,
        );
        lights.box3(
            Vec3::new(x, wall_height - 0.3, 0.0),
            Vec3::new(2.2, 0.06, 0.8),
            A::TEX_WHITE,
            1.0,
            if kind == 20 {
                [0.48, 0.04, 0.06, 0.0]
            } else {
                [1.0, 0.84, 0.58, 0.0]
            },
        );
    }

    let mut npcs = Vec::new();
    let mut counter = None;
    let mut secret = Vec3::new(-6.5, 0.0, 6.0);
    let furniture = |x: f32,
                     z: f32,
                     w: f32,
                     d: f32,
                     h: f32,
                     color: [f32; 4],
                     mb: &mut MeshBuilder,
                     cols: &mut Vec<Collider>| {
        mb.box3(
            Vec3::new(x, h * 0.5, z),
            Vec3::new(w, h, d),
            A::TEX_CABIN,
            0.5,
            color,
        );
        cols.push(Collider::new(x, z, w, d, h));
    };

    match kind {
        20 => {
            // A large, decaying hall. The stalker is interior-only and cannot leave these bounds.
            for x in [-14.0, -7.0, 0.0, 7.0, 14.0] {
                for z in [-10.0, 10.0] {
                    structure.box3(
                        Vec3::new(x, 3.0, z),
                        Vec3::new(0.65, 6.0, 0.65),
                        A::TEX_METAL,
                        0.7,
                        [0.23, 0.19, 0.22, 0.0],
                    );
                    colliders.push(Collider::new(x, z, 0.65, 0.65, 6.0));
                }
            }
            for x in [-14.0, 14.0] {
                structure.box3(
                    Vec3::new(x, 1.0, 0.0),
                    Vec3::new(1.2, 2.0, 17.0),
                    A::TEX_BRICK,
                    0.3,
                    [0.18, 0.12, 0.14, 0.0],
                );
                colliders.push(Collider::new(x, 0.0, 1.2, 17.0, 2.0));
            }
            structure.box3(
                Vec3::new(0.0, 0.2, -7.0),
                Vec3::new(13.0, 0.4, 5.0),
                A::TEX_BRICK,
                0.45,
                [0.22, 0.06, 0.08, 0.0],
            );
            structure.box3(
                Vec3::new(0.0, 0.65, -8.4),
                Vec3::new(5.0, 1.0, 1.3),
                A::TEX_METAL,
                0.8,
                dark,
            );
            colliders.push(Collider::new(0.0, -8.4, 5.0, 1.3, 1.0));
            for (x, z) in [(-9.0, 3.0), (9.0, 3.0), (-9.0, -2.0), (9.0, -2.0)] {
                structure.box3(
                    Vec3::new(x, 0.7, z),
                    Vec3::new(3.0, 1.4, 1.4),
                    A::TEX_BRICK,
                    0.5,
                    [0.24, 0.16, 0.18, 0.0],
                );
                colliders.push(Collider::new(x, z, 3.0, 1.4, 1.4));
            }
            for i in 0..8 {
                let x = -18.0 + i as f32 * 5.1;
                structure.box3(
                    Vec3::new(x, 3.1, -half_d + 0.6),
                    Vec3::new(1.3, 4.8, 0.22),
                    A::TEX_METAL,
                    0.4,
                    [0.26, 0.1, 0.13, 0.0],
                );
            }
            for x in [-10.0, 10.0] {
                lights.box3(
                    Vec3::new(x, 5.5, 0.0),
                    Vec3::new(0.35, 2.5, 0.35),
                    A::TEX_WHITE,
                    1.0,
                    [0.75, 0.05, 0.02, 0.0],
                );
            }
            npcs.push(NpcSpawn {
                pos: Vec3::new(0.0, 0.0, -half_d + 5.0),
                yaw: 0.0,
                appearance: Appearance::horror(),
                stalker: true,
            });
            secret = Vec3::new(0.0, 0.0, -half_d + 3.0);
        }
        17 => {
            for x in [-6.0, 0.0, 6.0] {
                for z in [-4.0, 0.0, 4.0] {
                    furniture(
                        x,
                        z,
                        2.2,
                        1.6,
                        0.85,
                        [0.46, 0.2, 0.12, 0.0],
                        &mut structure,
                        &mut colliders,
                    );
                    structure.box3(
                        Vec3::new(x, 0.87, z),
                        Vec3::new(2.25, 0.06, 1.65),
                        A::TEX_WHITE,
                        1.0,
                        [0.8, 0.72, 0.58, 0.0],
                    );
                }
            }
            furniture(
                0.0,
                -7.5,
                13.0,
                1.4,
                1.2,
                [0.18, 0.08, 0.06, 0.0],
                &mut structure,
                &mut colliders,
            );
            counter = Some(Vec3::new(0.0, 0.0, -6.2));
            npcs.push(npc(Vec3::new(-4.0, 0.0, -6.0), 0.0, 0));
            npcs.push(npc(Vec3::new(4.0, 0.0, 2.0), -2.0, 1));
        }
        18 => {
            for x in [-8.0, 0.0, 8.0] {
                structure.box3(
                    Vec3::new(x, 1.0, -3.0),
                    Vec3::new(4.8, 2.0, 7.5),
                    A::TEX_METAL,
                    0.3,
                    if x == 0.0 {
                        [0.62, 0.08, 0.1, 0.0]
                    } else {
                        [0.12, 0.25, 0.55, 0.0]
                    },
                );
                colliders.push(Collider::new(x, -3.0, 4.8, 7.5, 2.0));
                for side in [-1.8, 1.8] {
                    structure.cylinder(
                        Vec3::new(x + side, 0.45, 1.3),
                        0.42,
                        0.16,
                        10,
                        A::TEX_METAL,
                        A::TEX_METAL,
                        dark,
                        dark,
                    );
                }
            }
            furniture(
                0.0,
                -8.0,
                11.0,
                1.2,
                1.1,
                dark,
                &mut structure,
                &mut colliders,
            );
            counter = Some(Vec3::new(0.0, 0.0, -6.8));
            npcs.push(npc(Vec3::new(0.0, 0.0, -6.0), 0.0, 2));
        }
        19 => {
            for x in [-7.0, 7.0] {
                furniture(
                    x,
                    -4.0,
                    3.0,
                    5.0,
                    1.3,
                    [0.22, 0.3, 0.25, 0.0],
                    &mut structure,
                    &mut colliders,
                );
                structure.cylinder(
                    Vec3::new(x, 1.8, -4.0),
                    1.1,
                    1.0,
                    12,
                    A::TEX_METAL,
                    A::TEX_METAL,
                    dark,
                    dark,
                );
                colliders.push(Collider::new(x, -4.0, 2.2, 2.2, 2.8));
            }
            structure.box3(
                Vec3::new(0.0, 1.5, -7.0),
                Vec3::new(3.0, 3.0, 3.0),
                A::TEX_METAL,
                0.5,
                [0.44, 0.46, 0.12, 0.0],
            );
            colliders.push(Collider::new(0.0, -7.0, 3.0, 3.0, 3.0));
            secret = Vec3::new(0.0, 0.0, -4.5);
            counter = Some(Vec3::new(0.0, 0.0, -4.5));
            npcs.push(npc(Vec3::new(0.0, 0.0, 3.0), std::f32::consts::PI, 2));
        }
        2 | 3 | 10 => {
            furniture(
                -4.8,
                -5.8,
                4.2,
                1.6,
                0.75,
                [0.22, 0.34, 0.42, 0.0],
                &mut structure,
                &mut colliders,
            );
            furniture(
                -4.8,
                -6.5,
                4.2,
                0.35,
                1.15,
                [0.22, 0.34, 0.42, 0.0],
                &mut structure,
                &mut colliders,
            );
            furniture(
                0.0,
                -2.0,
                3.0,
                1.8,
                0.55,
                wood,
                &mut structure,
                &mut colliders,
            );
            furniture(
                4.8,
                -5.6,
                3.4,
                4.6,
                0.65,
                [0.58, 0.57, 0.52, 0.0],
                &mut structure,
                &mut colliders,
            );
            furniture(
                4.8,
                -7.9,
                3.6,
                0.25,
                1.4,
                wood,
                &mut structure,
                &mut colliders,
            );
            furniture(
                -6.8,
                -1.0,
                1.0,
                4.0,
                1.0,
                [0.56, 0.58, 0.6, 0.0],
                &mut structure,
                &mut colliders,
            );
            furniture(
                6.8,
                3.0,
                1.1,
                4.5,
                1.0,
                [0.56, 0.58, 0.6, 0.0],
                &mut structure,
                &mut colliders,
            );
            npcs.push(npc(Vec3::new(1.5, 0.0, -4.5), std::f32::consts::PI, 0));
            if kind != 10 {
                npcs.push(npc(Vec3::new(-1.5, 0.0, 2.0), 0.0, 1));
            }
            if kind == 3 {
                npcs.push(npc(Vec3::new(4.5, 0.0, 3.5), -1.4, 2));
            }
        }
        7 | 8 | 9 => {
            furniture(
                0.0,
                -6.3,
                12.0,
                1.2,
                1.1,
                if kind == 7 {
                    [0.36, 0.16, 0.12, 0.0]
                } else if kind == 8 {
                    [0.4, 0.16, 0.34, 0.0]
                } else {
                    [0.18, 0.4, 0.24, 0.0]
                },
                &mut structure,
                &mut colliders,
            );
            counter = Some(Vec3::new(0.0, 0.0, -4.9));
            for x in [-5.5, 5.5] {
                furniture(x, -0.5, 1.0, 8.0, 2.6, dark, &mut structure, &mut colliders);
                for z in [-3.0, -0.5, 2.0] {
                    structure.box3(
                        Vec3::new(x, 1.2, z),
                        Vec3::new(1.08, 0.18, 2.2),
                        A::TEX_WHITE,
                        1.0,
                        if kind == 7 {
                            [0.7, 0.24, 0.16, 0.0]
                        } else if kind == 8 {
                            [0.62, 0.3, 0.66, 0.0]
                        } else {
                            [0.32, 0.68, 0.36, 0.0]
                        },
                    );
                    structure.box3(
                        Vec3::new(x, 1.75, z),
                        Vec3::new(0.7, 0.65, 1.5),
                        A::TEX_WHITE,
                        1.0,
                        [0.62, 0.62, 0.58, 0.0],
                    );
                }
            }
            if kind == 8 {
                for z in [1.0, 4.0] {
                    structure.cylinder(
                        Vec3::new(0.0, 1.1, z),
                        0.07,
                        2.2,
                        6,
                        A::TEX_METAL,
                        A::TEX_WHITE,
                        dark,
                        dark,
                    );
                    structure.box3(
                        Vec3::new(0.0, 1.9, z),
                        Vec3::new(4.0, 0.08, 0.15),
                        A::TEX_METAL,
                        1.0,
                        dark,
                    );
                    colliders.push(Collider::new(0.0, z, 4.2, 0.4, 2.0));
                }
            }
            npcs.push(npc(Vec3::new(-2.5, 0.0, -7.3), 0.0, 3));
            if kind == 9 {
                npcs.push(npc(Vec3::new(3.0, 0.0, 2.5), -2.0, 4));
            }
        }
        4 => {
            furniture(
                -4.0,
                -4.0,
                3.0,
                2.0,
                0.8,
                wood,
                &mut structure,
                &mut colliders,
            );
            furniture(
                4.0,
                -4.0,
                3.0,
                2.0,
                0.8,
                wood,
                &mut structure,
                &mut colliders,
            );
            for i in 0..5 {
                let x = -6.0 + i as f32 * 2.7;
                furniture(
                    x,
                    2.0 + (i % 2) as f32,
                    1.4,
                    1.4,
                    0.55 + (i % 3) as f32 * 0.2,
                    dark,
                    &mut structure,
                    &mut colliders,
                );
            }
        }
        _ => {}
    }

    let structure_id = renderer.add_mesh(device, &structure);
    let light_id = renderer.add_mesh(device, &lights);
    let items = vec![
        InteriorItem {
            mesh: structure_id,
            matrix: Mat4::IDENTITY,
            tint: [1.0; 4],
            emissive: 0.0,
        },
        InteriorItem {
            mesh: light_id,
            matrix: Mat4::IDENTITY,
            tint: [1.0; 4],
            emissive: 1.2,
        },
    ];
    InteriorTemplate {
        items,
        colliders,
        npcs,
        counter,
        secret,
        bounds: InteriorBounds {
            min: Vec2::new(-half_w + 0.4, -half_d + 0.4),
            max: Vec2::new(half_w - 0.4, half_d - 0.4),
        },
        spawn: Vec3::new(0.0, 0.0, half_d - 2.0),
        exit: Vec3::new(0.0, 0.0, half_d - 0.8),
        horror: kind == 20,
        reward: if kind == 20 { 1000 } else { 0 },
    }
}

fn npc(pos: Vec3, yaw: f32, variant: usize) -> NpcSpawn {
    let colors = [
        [0.18, 0.38, 0.68, 1.0],
        [0.62, 0.24, 0.18, 1.0],
        [0.26, 0.48, 0.3, 1.0],
        [0.12, 0.14, 0.18, 1.0],
        [0.52, 0.42, 0.2, 1.0],
    ];
    NpcSpawn {
        pos,
        yaw,
        appearance: Appearance {
            top: colors[variant],
            bottom: [0.08, 0.1, 0.14, 1.0],
            skin: [0.76, 0.52, 0.36, 1.0],
            ..Appearance::default()
        },
        stalker: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(npcs: Vec<NpcSpawn>) -> InteriorTemplate {
        InteriorTemplate {
            items: Vec::new(),
            colliders: Vec::new(),
            npcs,
            counter: None,
            secret: Vec3::new(0.0, 0.0, -6.0),
            bounds: InteriorBounds {
                min: Vec2::new(-7.0, -7.0),
                max: Vec2::new(7.0, 7.0),
            },
            spawn: Vec3::new(0.0, 0.0, 5.0),
            exit: Vec3::new(0.0, 0.0, 6.2),
            horror: true,
            reward: 1000,
        }
    }

    fn inside(bounds: InteriorBounds, p: Vec2) -> bool {
        p.x >= bounds.min.x && p.x <= bounds.max.x && p.y >= bounds.min.y && p.y <= bounds.max.y
    }

    #[test]
    fn interior_npc_state_survives_reentry() {
        let place = Place {
            id: 5,
            kind: PlaceKind::House,
            pos: Vec2::ZERO,
            door: Vec2::ZERO,
            name: "test",
            building: None,
            road: (0, 0),
        };
        let template = template(vec![NpcSpawn {
            pos: Vec3::ZERO,
            yaw: 0.0,
            appearance: Appearance::default(),
            stalker: false,
        }]);
        let state = InteriorNpcState {
            health: 23.0,
            dead: false,
            robbed: true,
            death_time: 0.0,
        };
        let interior = Interior::from_template(place, template.clone(), false, &[state]);
        assert_eq!(interior.npcs[0].health, 23.0);
        assert!(interior.npcs[0].robbed);
        assert!(!interior.npcs[0].dead);
        assert!(interior.secret_available);
        assert_eq!(interior.npc_states(), vec![state]);
    }

    #[test]
    fn invalid_saved_health_cannot_resurrect_a_corpse() {
        let place = Place {
            id: 1,
            kind: PlaceKind::Secret,
            pos: Vec2::ZERO,
            door: Vec2::ZERO,
            name: "test",
            building: None,
            road: (0, 0),
        };
        let template = template(vec![NpcSpawn {
            pos: Vec3::ZERO,
            yaw: 0.0,
            appearance: Appearance::default(),
            stalker: false,
        }]);
        let state = InteriorNpcState {
            health: f32::NAN,
            dead: true,
            robbed: false,
            death_time: 4.0,
        };
        let interior = Interior::from_template(place, template, false, &[state]);
        assert!(interior.npcs[0].dead);
        assert_eq!(interior.npcs[0].health, 80.0);
        assert_eq!(interior.npcs[0].death_time, 4.0);
    }

    #[test]
    fn horror_stalker_stays_inside_and_reward_is_one_time() {
        let place = Place {
            id: 20,
            kind: PlaceKind::HorrorHouse,
            pos: Vec2::ZERO,
            door: Vec2::ZERO,
            name: "mansion",
            building: None,
            road: (0, 0),
        };
        let npcs = vec![NpcSpawn {
            pos: Vec3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            appearance: Appearance::default(),
            stalker: true,
        }];
        let mut interior = Interior::from_template(place.clone(), template(npcs), false, &[]);
        assert_eq!(interior.stalker, Some(0));
        assert!(interior.update_horror(0.1, Vec3::new(1000.0, 0.0, -1000.0)));
        assert!(inside(
            interior.template.bounds,
            Vec2::new(interior.npcs[0].pos.x, interior.npcs[0].pos.z)
        ));
        assert_eq!(interior.claim_reward(), Some(1000));
        assert_eq!(interior.claim_reward(), None);

        let mut restored = Interior::from_template(
            place,
            template(vec![NpcSpawn {
                pos: Vec3::ZERO,
                yaw: 0.0,
                appearance: Appearance::default(),
                stalker: true,
            }]),
            true,
            &[],
        );
        assert!(restored.reward_claimed);
        assert_eq!(restored.claim_reward(), None);
    }

    #[test]
    fn horror_stalker_steers_around_furniture() {
        let place = Place {
            id: 21,
            kind: PlaceKind::HorrorHouse,
            pos: Vec2::ZERO,
            door: Vec2::ZERO,
            name: "mansion",
            building: None,
            road: (0, 0),
        };
        let npcs = vec![NpcSpawn {
            pos: Vec3::new(-3.0, 0.0, 0.0),
            yaw: 0.0,
            appearance: Appearance::default(),
            stalker: true,
        }];
        let mut layout = template(npcs);
        layout.colliders.push(Collider::new(0.0, 0.0, 2.0, 2.0, 2.0));
        let mut interior = Interior::from_template(place, layout, false, &[]);
        for _ in 0..60 {
            interior.update_horror(0.025, Vec3::new(5.0, 0.0, 0.0));
        }
        let stalker = &interior.npcs[0];
        assert!(stalker.pos.x > -1.5);
        assert!(stalker.pos.z.abs() > 0.75);
        assert!(inside(
            interior.template.bounds,
            Vec2::new(stalker.pos.x, stalker.pos.z)
        ));
    }

    #[test]
    fn interior_movement_cannot_cross_outer_bounds() {
        let place = Place {
            id: 2,
            kind: PlaceKind::House,
            pos: Vec2::ZERO,
            door: Vec2::ZERO,
            name: "home",
            building: None,
            road: (0, 0),
        };
        let mut interior = Interior::from_template(place, template(Vec::new()), false, &[]);
        let mut p = interior.spawn_position();
        interior.move_circle(&mut p, Vec3::new(0.0, 0.0, 100.0), 0.4);
        assert!(inside(interior.template.bounds, Vec2::new(p.x, p.z)));
        assert!(p.z <= interior.template.bounds.max.y - 0.4 + 1e-4);
    }
}
