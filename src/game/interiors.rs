use std::collections::BTreeMap;

use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::assets as A;
use crate::game::peds::Appearance;
use crate::game::places::{Place, PlaceKind};
use crate::gfx::mesh::MeshBuilder;
use crate::gfx::renderer::{DrawData, Instance, MeshId, Renderer};

#[derive(Clone, Copy, Debug)]
pub struct Collider {
    pub min: Vec3,
    pub max: Vec3,
}

impl Collider {
    fn new(x: f32, z: f32, w: f32, d: f32, h: f32) -> Self {
        Self { min: Vec3::new(x - w * 0.5, 0.0, z - d * 0.5), max: Vec3::new(x + w * 0.5, h, z + d * 0.5) }
    }

    pub fn push_circle(&self, p: &mut Vec3, radius: f32) -> Option<Vec2> {
        let closest = Vec2::new(p.x.clamp(self.min.x, self.max.x), p.z.clamp(self.min.z, self.max.z));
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
            if dx < dz { Vec2::new(if p.x < (self.min.x + self.max.x) * 0.5 { -dx } else { dx }, 0.0) }
            else { Vec2::new(0.0, if p.z < (self.min.z + self.max.z) * 0.5 { -dz } else { dz }) }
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
                if o < mn || o > mx { return None; }
            } else {
                let mut a = (mn - o) / d;
                let mut b = (mx - o) / d;
                if a > b { std::mem::swap(&mut a, &mut b); }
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
}

#[derive(Clone)]
pub struct InteriorTemplate {
    pub items: Vec<InteriorItem>,
    pub colliders: Vec<Collider>,
    pub npcs: Vec<NpcSpawn>,
    pub counter: Option<Vec3>,
    pub secret: Vec3,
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
}

impl InteriorNpc {
    pub fn state(&self) -> InteriorNpcState {
        InteriorNpcState { health: self.health, dead: self.dead, robbed: self.robbed, death_time: self.death_time }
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
    pub exit: Vec3,
}

impl Interior {
    pub fn from_template(place: Place, template: InteriorTemplate, secret_collected: bool, states: &[InteriorNpcState]) -> Self {
        let npcs = template.npcs.iter().enumerate().map(|(index, npc)| {
            let state = states.get(index);
            let health = state.map(|state| state.health).filter(|health| health.is_finite()).unwrap_or(80.0).clamp(0.0, 80.0);
            InteriorNpc {
                pos: npc.pos,
                yaw: npc.yaw,
                appearance: npc.appearance,
                dead: state.map(|state| state.dead).unwrap_or(false) || health <= 0.0,
                robbed: state.map(|state| state.robbed).unwrap_or(false),
                death_time: state.map(|state| state.death_time).filter(|time| time.is_finite()).unwrap_or(0.0).max(0.0),
                health,
            }
        }).collect();
        Self { place, template, npcs, secret_collected, secret_available: place.has_secret(), exit: Vec3::new(0.0, 0.0, 8.0) }
    }

    pub fn npc_states(&self) -> Vec<InteriorNpcState> {
        self.npcs.iter().map(InteriorNpc::state).collect()
    }

    pub fn collide(&self, p: &mut Vec3, radius: f32) -> Option<Vec2> {
        p.x = p.x.clamp(-8.45 + radius, 8.45 - radius);
        p.z = p.z.clamp(-8.45 + radius, 8.65 - radius);
        let mut normal = None;
        for collider in &self.template.colliders {
            if let Some(n) = collider.push_circle(p, radius) {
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
        for kind in [2u8, 3, 4, 7, 8, 9, 10] {
            templates.insert(kind, build_template(kind, renderer, device));
        }
        Self { templates }
    }

    pub fn enter(&self, place: Place, collected: &BTreeMap<usize, bool>, states: &[InteriorNpcState]) -> Option<Interior> {
        let template_kind = match place.kind {
            PlaceKind::House => 2,
            PlaceKind::Apartment => 3,
            PlaceKind::Secret => 4,
            PlaceKind::WeaponShop => 7,
            PlaceKind::ClothingShop => 8,
            PlaceKind::GroceryShop => 9,
            PlaceKind::Abandoned => 10,
            _ => return None,
        };
        let template = self.templates.get(&template_kind)?.clone();
        let secret_collected = collected.get(&place.id).copied().unwrap_or(false);
        Some(Interior::from_template(place, template, secret_collected, states))
    }
}

fn build_template(kind: u8, renderer: &mut Renderer, device: &wgpu::Device) -> InteriorTemplate {
    let mut structure = MeshBuilder::new();
    let mut lights = MeshBuilder::new();
    let mut colliders = Vec::new();
    let white = [0.78, 0.8, 0.82, 0.0];
    let wood = [0.34, 0.22, 0.13, 0.0];
    let dark = [0.1, 0.12, 0.15, 0.0];

    structure.box3(Vec3::new(0.0, -0.12, 0.0), Vec3::new(18.0, 0.24, 18.0), A::TEX_CABIN, 0.3, [0.52, 0.46, 0.39, 0.0]);
    structure.box3(Vec3::new(0.0, 4.5, 0.0), Vec3::new(18.0, 0.2, 18.0), A::TEX_SIDEWALK, 0.4, white);
    for (x, z, w, d) in [(-8.85, 0.0, 0.3, 18.0), (8.85, 0.0, 0.3, 18.0), (0.0, -8.85, 18.0, 0.3), (-5.3, 8.85, 7.4, 0.3), (5.3, 8.85, 7.4, 0.3)] {
        structure.box3(Vec3::new(x, 2.25, z), Vec3::new(w, 4.5, d), A::TEX_BRICK, 0.28, if kind == 10 { [0.42, 0.43, 0.4, 0.0] } else { white });
    }
    for x in [-5.5, 5.5] {
        structure.box3(Vec3::new(x, 2.25, 8.72), Vec3::new(0.25, 4.5, 0.35), A::TEX_METAL, 1.0, dark);
    }
    structure.box3(Vec3::new(0.0, 4.25, 8.72), Vec3::new(11.25, 0.25, 0.35), A::TEX_METAL, 1.0, dark);
    for x in [-5.0, 5.0] {
        structure.box3(Vec3::new(x, 4.28, 0.0), Vec3::new(2.6, 0.12, 1.2), A::TEX_METAL, 1.0, dark);
        lights.box3(Vec3::new(x, 4.18, 0.0), Vec3::new(2.2, 0.06, 0.8), A::TEX_WHITE, 1.0, [1.0, 0.84, 0.58, 0.0]);
    }

    let mut npcs = Vec::new();
    let mut counter = None;
    let furniture = |x: f32, z: f32, w: f32, d: f32, h: f32, color: [f32; 4], mb: &mut MeshBuilder, cols: &mut Vec<Collider>| {
        mb.box3(Vec3::new(x, h * 0.5, z), Vec3::new(w, h, d), A::TEX_CABIN, 0.5, color);
        cols.push(Collider::new(x, z, w, d, h));
    };

    match kind {
        2 | 3 | 10 => {
            furniture(-4.8, -5.8, 4.2, 1.6, 0.75, [0.22, 0.34, 0.42, 0.0], &mut structure, &mut colliders);
            furniture(-4.8, -6.5, 4.2, 0.35, 1.15, [0.22, 0.34, 0.42, 0.0], &mut structure, &mut colliders);
            furniture(0.0, -2.0, 3.0, 1.8, 0.55, wood, &mut structure, &mut colliders);
            furniture(4.8, -5.6, 3.4, 4.6, 0.65, [0.58, 0.57, 0.52, 0.0], &mut structure, &mut colliders);
            furniture(4.8, -7.9, 3.6, 0.25, 1.4, wood, &mut structure, &mut colliders);
            furniture(-6.8, -1.0, 1.0, 4.0, 1.0, [0.56, 0.58, 0.6, 0.0], &mut structure, &mut colliders);
            furniture(6.8, 3.0, 1.1, 4.5, 1.0, [0.56, 0.58, 0.6, 0.0], &mut structure, &mut colliders);
            npcs.push(npc(Vec3::new(1.5, 0.0, -4.5), std::f32::consts::PI, 0));
            if kind != 10 { npcs.push(npc(Vec3::new(-1.5, 0.0, 2.0), 0.0, 1)); }
            if kind == 3 { npcs.push(npc(Vec3::new(4.5, 0.0, 3.5), -1.4, 2)); }
        }
        7 | 8 | 9 => {
            furniture(0.0, -6.3, 12.0, 1.2, 1.1, if kind == 7 { [0.36, 0.16, 0.12, 0.0] } else if kind == 8 { [0.4, 0.16, 0.34, 0.0] } else { [0.18, 0.4, 0.24, 0.0] }, &mut structure, &mut colliders);
            counter = Some(Vec3::new(0.0, 0.0, -4.9));
            for x in [-5.5, 5.5] {
                furniture(x, -0.5, 1.0, 8.0, 2.6, dark, &mut structure, &mut colliders);
                for z in [-3.0, -0.5, 2.0] {
                    structure.box3(Vec3::new(x, 1.2, z), Vec3::new(1.08, 0.18, 2.2), A::TEX_WHITE, 1.0, if kind == 7 { [0.7, 0.24, 0.16, 0.0] } else if kind == 8 { [0.62, 0.3, 0.66, 0.0] } else { [0.32, 0.68, 0.36, 0.0] });
                    structure.box3(Vec3::new(x, 1.75, z), Vec3::new(0.7, 0.65, 1.5), A::TEX_WHITE, 1.0, [0.62, 0.62, 0.58, 0.0]);
                }
            }
            if kind == 8 {
                for z in [1.0, 4.0] {
                    structure.cylinder(Vec3::new(0.0, 1.1, z), 0.07, 2.2, 6, A::TEX_METAL, A::TEX_WHITE, dark, dark);
                    structure.box3(Vec3::new(0.0, 1.9, z), Vec3::new(4.0, 0.08, 0.15), A::TEX_METAL, 1.0, dark);
                    colliders.push(Collider::new(0.0, z, 4.2, 0.4, 2.0));
                }
            }
            npcs.push(npc(Vec3::new(-2.5, 0.0, -7.3), 0.0, 3));
            if kind == 9 { npcs.push(npc(Vec3::new(3.0, 0.0, 2.5), -2.0, 4)); }
        }
        4 => {
            furniture(-4.0, -4.0, 3.0, 2.0, 0.8, wood, &mut structure, &mut colliders);
            furniture(4.0, -4.0, 3.0, 2.0, 0.8, wood, &mut structure, &mut colliders);
            for i in 0..5 {
                let x = -6.0 + i as f32 * 2.7;
                furniture(x, 2.0 + (i % 2) as f32, 1.4, 1.4, 0.55 + (i % 3) as f32 * 0.2, dark, &mut structure, &mut colliders);
            }
        }
        _ => {}
    }

    let structure_id = renderer.add_mesh(device, &structure);
    let light_id = renderer.add_mesh(device, &lights);
    let items = vec![
        InteriorItem { mesh: structure_id, matrix: Mat4::IDENTITY, tint: [1.0; 4], emissive: 0.0 },
        InteriorItem { mesh: light_id, matrix: Mat4::IDENTITY, tint: [1.0; 4], emissive: 1.2 },
    ];
    InteriorTemplate { items, colliders, npcs, counter, secret: Vec3::new(-6.5, 0.0, 6.0) }
}

fn npc(pos: Vec3, yaw: f32, variant: usize) -> NpcSpawn {
    let colors = [
        [0.18, 0.38, 0.68, 1.0], [0.62, 0.24, 0.18, 1.0], [0.26, 0.48, 0.3, 1.0],
        [0.12, 0.14, 0.18, 1.0], [0.52, 0.42, 0.2, 1.0],
    ];
    NpcSpawn {
        pos, yaw,
        appearance: Appearance { top: colors[variant], bottom: [0.08, 0.1, 0.14, 1.0], skin: [0.76, 0.52, 0.36, 1.0], hat: None, top_style: (variant % 3) as u8, bottom_style: 0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interior_npc_state_survives_reentry() {
        let place = Place { id: 5, kind: PlaceKind::House, pos: Vec2::ZERO, door: Vec2::ZERO, name: "test", building: None, road: (0, 0) };
        let template = InteriorTemplate {
            items: Vec::new(),
            colliders: Vec::new(),
            npcs: vec![NpcSpawn { pos: Vec3::ZERO, yaw: 0.0, appearance: Appearance::default() }],
            counter: None,
            secret: Vec3::ZERO,
        };
        let state = InteriorNpcState { health: 23.0, dead: false, robbed: true, death_time: 0.0 };
        let interior = Interior::from_template(place, template.clone(), false, &[state]);
        assert_eq!(interior.npcs[0].health, 23.0);
        assert!(interior.npcs[0].robbed);
        assert!(!interior.npcs[0].dead);
        assert!(interior.secret_available);
        assert_eq!(interior.npc_states(), vec![state]);
    }

    #[test]
    fn invalid_saved_health_cannot_resurrect_a_corpse() {
        let place = Place { id: 1, kind: PlaceKind::Secret, pos: Vec2::ZERO, door: Vec2::ZERO, name: "test", building: None, road: (0, 0) };
        let template = InteriorTemplate {
            items: Vec::new(),
            colliders: Vec::new(),
            npcs: vec![NpcSpawn { pos: Vec3::ZERO, yaw: 0.0, appearance: Appearance::default() }],
            counter: None,
            secret: Vec3::ZERO,
        };
        let state = InteriorNpcState { health: f32::NAN, dead: true, robbed: false, death_time: 4.0 };
        let interior = Interior::from_template(place, template, false, &[state]);
        assert!(interior.npcs[0].dead);
        assert_eq!(interior.npcs[0].health, 80.0);
        assert_eq!(interior.npcs[0].death_time, 4.0);
    }
}
