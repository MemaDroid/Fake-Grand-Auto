// Procedural city with distinct districts, enterable buildings, landmarks and a baked map.

use std::collections::{HashMap, HashSet};

use glam::{Mat4, Vec2, Vec3, Vec3Swizzles};

use crate::assets as A;
use crate::gfx::mesh::MeshBuilder;
use crate::gfx::renderer::{MeshId, Renderer};

pub const PITCH: f32 = 80.0;
pub const ROAD_W: f32 = 16.0;
pub const BLOCK_W: f32 = 64.0;
pub const N: i32 = 11;
pub const HALF: f32 = (N as f32 * PITCH + ROAD_W) * 0.5; // 448
pub const SIDEWALK_H: f32 = 0.12;
const CHUNK_SIDE: i32 = 6;
const CITY_EDGE: f32 = HALF + 30.0;
const BEACH_WIDTH: f32 = 100.0;
const OCEAN_EDGE: f32 = CITY_EDGE + BEACH_WIDTH;

pub struct Rng(pub u32);

impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng(seed.max(1))
    }
    pub fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    pub fn f(&mut self) -> f32 {
        (self.next() & 0xffffff) as f32 / 0xffffff as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    pub fn irange(&mut self, a: i32, b: i32) -> i32 {
        a + (self.next() % ((b - a + 1).max(1) as u32)) as i32
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }
    pub fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[(self.next() as usize) % list.len()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec2,
    pub max: Vec2,
    pub height: f32,
}

impl Aabb {
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }

    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    pub fn expanded(&self, radius: f32) -> Aabb {
        Aabb {
            min: self.min - Vec2::splat(radius.max(0.0)),
            max: self.max + Vec2::splat(radius.max(0.0)),
            height: self.height,
        }
    }

    pub fn overlaps_segment(&self, a: Vec2, b: Vec2, radius: f32) -> bool {
        let bounds = self.expanded(radius);
        let delta = b - a;
        let mut near: f32 = 0.0;
        let mut far: f32 = 1.0;
        for (origin, direction, min, max) in [
            (a.x, delta.x, bounds.min.x, bounds.max.x),
            (a.y, delta.y, bounds.min.y, bounds.max.y),
        ] {
            if direction.abs() < 1e-6 {
                if origin < min || origin > max {
                    return false;
                }
            } else {
                let mut entry = (min - origin) / direction;
                let mut exit = (max - origin) / direction;
                if entry > exit {
                    std::mem::swap(&mut entry, &mut exit);
                }
                near = near.max(entry);
                far = far.min(exit);
                if near > far {
                    return false;
                }
            }
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterKind {
    Pool,
    Ocean,
}

#[derive(Clone, Copy, Debug)]
pub struct WaterZone {
    pub kind: WaterKind,
    pub bb: Aabb,
    pub surface: f32,
    pub depth: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    pub pos: Vec2,
    pub yaw: f32,
    pub length: f32,
    pub width: f32,
    pub height: f32,
}

impl Ramp {
    pub fn local(&self, p: Vec2) -> Vec2 {
        let forward = Vec2::new(self.yaw.sin(), self.yaw.cos());
        let right = Vec2::new(forward.y, -forward.x);
        let delta = p - self.pos;
        Vec2::new(delta.dot(right), delta.dot(forward))
    }

    pub fn contains(&self, p: Vec2) -> bool {
        if self.length <= 0.0 || self.width <= 0.0 {
            return false;
        }
        let local = self.local(p);
        local.x.abs() <= self.width * 0.5 && local.y.abs() <= self.length * 0.5
    }

    pub fn height_at(&self, p: Vec2, base: f32) -> Option<f32> {
        self.contains(p).then(|| {
            let t = (self.local(p).y / self.length + 0.5).clamp(0.0, 1.0);
            base + self.height.max(0.0) * t
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalState {
    Stop,
    Go,
}

#[derive(Clone, Copy, Debug)]
pub struct TrafficSignal {
    pub pos: Vec2,
    pub yaw: f32,
    pub offset: f32,
}

impl TrafficSignal {
    pub fn state(&self, time: f32) -> SignalState {
        let phase = (time.max(0.0) + self.offset).rem_euclid(14.0);
        if phase < 7.0 {
            SignalState::Stop
        } else {
            SignalState::Go
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WorldSign {
    pub pos: Vec3,
    pub yaw: f32,
    pub width: f32,
    pub height: f32,
    pub color: [f32; 4],
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct RubbleOverlay {
    pub center: Vec3,
    pub half: Vec2,
    pub height: f32,
    pub seed: u32,
}

#[derive(Clone, Copy)]
pub struct Building {
    pub bb: Aabb,
    pub kind: u8,
    pub lit: bool,
    pub door: Vec2,
    pub place_name: &'static str,
}

impl Building {
    pub fn center(&self) -> Vec2 {
        (self.bb.min + self.bb.max) * 0.5
    }

    pub fn contains_xz(&self, p: Vec2) -> bool {
        self.bb.contains(p)
    }
}

pub struct CityBlock {
    pub cx: f32,
    pub cz: f32,
    pub style: u8,
}

pub struct World {
    pub buildings: Vec<Building>,
    grid: HashMap<(i32, i32), Vec<u32>>,
    pub blocks: Vec<CityBlock>,
    pub map: Vec<u8>,
    pub map_dim: u32,
    pub map_extent: f32,
    pub lamps: Vec<Vec3>,
    pub trees: Vec<Vec3>,
    pub parked: Vec<(Vec3, f32)>,
    pub mission_points: Vec<Vec3>,
    pub micro_spots: Vec<Vec3>,
    pub npc_anchors: Vec<Vec3>,
    pub water: Vec<WaterZone>,
    pub ramps: Vec<Ramp>,
    pub signals: Vec<TrafficSignal>,
    pub barriers: Vec<Aabb>,
    pub danger_zone: Aabb,
    pub destroyed: HashSet<usize>,
    pub rubble: Vec<RubbleOverlay>,
    pub rubble_mesh: Option<MeshId>,
    pub signs: Vec<WorldSign>,
    pub home: Vec3,
    pub home_building: Option<usize>,
    pub hospital: Vec3,
    pub police_station: Vec3,
    pub garage: Vec3,
    pub start: Vec3,
    pub chunks: Vec<MeshId>,
    pub identity_items: Vec<(MeshId, u32)>,
}

pub fn road_center(k: i32) -> f32 {
    -HALF + ROAD_W * 0.5 + k as f32 * PITCH
}

pub fn block_center(k: i32) -> f32 {
    road_center(k) + ROAD_W * 0.5 + BLOCK_W * 0.5
}

impl World {
    pub fn building_center(&self, index: usize) -> Vec2 {
        self.buildings
            .get(index)
            .map(|building| building.center())
            .unwrap_or(self.start.xz())
    }

    pub fn door_position(&self, index: usize) -> Vec2 {
        self.buildings
            .get(index)
            .map(|building| building.door)
            .unwrap_or(self.start.xz())
    }

    pub fn building_at(&self, p: Vec2) -> Option<usize> {
        self.buildings
            .iter()
            .enumerate()
            .find(|(index, building)| !self.destroyed.contains(index) && building.contains_xz(p))
            .map(|(index, _)| index)
    }

    pub fn traffic_signal(&self, pos: Vec2, time: f32) -> Option<SignalState> {
        if !pos.is_finite() || !time.is_finite() {
            return None;
        }
        let mut nearest: Option<(f32, &TrafficSignal)> = None;
        for signal in &self.signals {
            let forward = Vec2::new(signal.yaw.sin(), signal.yaw.cos());
            let right = Vec2::new(forward.y, -forward.x);
            let delta = pos - signal.pos;
            let along = delta.dot(forward);
            let lateral = delta.dot(right).abs();
            if along >= -3.0 && along <= 14.0 && lateral <= ROAD_W * 0.5 {
                let distance = delta.length_squared();
                if nearest.map(|(best, _)| distance < best).unwrap_or(true) {
                    nearest = Some((distance, signal));
                }
            }
        }
        nearest.map(|(_, signal)| signal.state(time))
    }

    pub fn district_name(&self, p: Vec2) -> &'static str {
        let gx = ((p.x + HALF) / PITCH).floor() as i32;
        let gz = ((p.y + HALF) / PITCH).floor() as i32;
        if gx <= 1 && gz <= 1 {
            "Лес и заброшенные дома"
        } else if gx <= 1 || gz >= 9 {
            "Промышленный район"
        } else if gx >= 9 || gz <= 1 {
            "Северный лес"
        } else if gx <= 4 && gz <= 4 {
            "Старый город"
        } else if gx >= 6 && gz <= 5 {
            "Парковый район"
        } else if gx >= 6 && gz >= 6 {
            "Южный спальный"
        } else {
            "Центр"
        }
    }

    fn base_ground_height(&self, x: f32, z: f32) -> f32 {
        if let Some(water) = self.water_zone_at(Vec2::new(x, z)) {
            return match water.kind {
                WaterKind::Pool => water.surface - water.depth.max(0.5),
                WaterKind::Ocean => -water.depth.max(0.5),
            };
        }
        for b in &self.blocks {
            if (x - b.cx).abs() <= BLOCK_W * 0.5 && (z - b.cz).abs() <= BLOCK_W * 0.5 {
                return SIDEWALK_H;
            }
        }
        0.0
    }

    pub fn ground_height(&self, x: f32, z: f32) -> f32 {
        let p = Vec2::new(x, z);
        let mut height = self.base_ground_height(x, z);
        for ramp in &self.ramps {
            if let Some(ramp_height) = ramp.height_at(p, self.base_ground_height(x, z)) {
                height = height.max(ramp_height);
            }
        }
        height
    }

    pub fn water_at(&self, p: Vec2) -> Option<WaterKind> {
        if !p.is_finite() {
            return None;
        }
        self.water
            .iter()
            .find(|zone| zone.bb.contains(p))
            .map(|zone| zone.kind)
    }

    pub fn water_zone_at(&self, p: Vec2) -> Option<&WaterZone> {
        self.water.iter().find(|zone| zone.bb.contains(p))
    }

    pub fn in_water(&self, p: Vec3) -> bool {
        if !p.is_finite() {
            return false;
        }
        self.water_zone_at(Vec2::new(p.x, p.z))
            .map(|zone| p.y < zone.surface)
            .unwrap_or(false)
    }

    pub fn ramp_at(&self, p: Vec2) -> Option<&Ramp> {
        self.ramps.iter().find(|ramp| ramp.contains(p))
    }

    pub fn ramp_height(&self, p: Vec2) -> Option<f32> {
        self.ramp_at(p)
            .and_then(|ramp| ramp.height_at(p, self.base_ground_height(p.x, p.y)))
    }

    pub fn home_door(&self) -> Vec3 {
        self.home_building
            .and_then(|index| self.buildings.get(index))
            .map(|building| {
                Vec3::new(
                    building.door.x,
                    self.base_ground_height(building.door.x, building.door.y),
                    building.door.y,
                )
            })
            .unwrap_or(self.home)
    }

    pub fn in_danger_zone(&self, p: Vec2) -> bool {
        p.is_finite() && self.danger_zone.contains(p)
    }

    pub fn building_is_destroyed(&self, index: usize) -> bool {
        self.destroyed.contains(&index)
    }

    pub fn destroyed_buildings(&self) -> impl Iterator<Item = usize> + '_ {
        self.destroyed.iter().copied()
    }

    pub fn reset_destroyed_buildings(&mut self) {
        self.destroyed.clear();
        self.rubble.clear();
    }

    pub fn restore_destroyed_buildings(&mut self, indices: &[usize]) {
        for &index in indices {
            if let Some(building) = self.buildings.get(index) {
                let center = building.center();
                self.destroy_buildings(center, 0.01);
            }
        }
    }

    pub fn clamp_point(&self, p: &mut Vec3) {
        if !p.is_finite() {
            return;
        }
        let lim = self.map_extent.max(HALF);
        p.x = p.x.clamp(-lim, lim);
        p.z = p.z.clamp(-lim, lim);
    }

    fn grid_cell(p: Vec2) -> (i32, i32) {
        ((p.x / 24.0).floor() as i32, (p.y / 24.0).floor() as i32)
    }

    pub fn colliders_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = &Building> {
        let reach = r.max(0.0) + 1.0;
        let min = Self::grid_cell(p - Vec2::splat(reach));
        let max = Self::grid_cell(p + Vec2::splat(reach));
        let cells = (max.0 as i64 - min.0 as i64 + 1).max(1);
        let rows = (max.1 as i64 - min.1 as i64 + 1).max(1);
        let mut keys = Vec::new();
        // Very large queries scan the building list rather than allocating an unbounded grid.
        if cells <= 64 && rows <= 64 {
            keys.reserve((cells * rows) as usize);
            for x in min.0..=max.0 {
                for z in min.1..=max.1 {
                    keys.push((x, z));
                }
            }
        }
        let buildings = if self.grid.is_empty() || keys.is_empty() {
            Box::new(self.buildings.iter().enumerate())
                as Box<dyn Iterator<Item = (usize, &Building)> + '_>
        } else {
            Box::new(
                self.grid
                    .iter()
                    .filter(move |(k, _)| keys.contains(k))
                    .flat_map(|(_, v)| v.iter())
                    .map(|i| (*i as usize, &self.buildings[*i as usize])),
            )
        };
        buildings
            .filter(move |(index, _)| !self.destroyed.contains(index))
            .map(|(_, building)| building)
    }

    fn solid_boxes_near(&self, p: Vec2, radius: f32) -> Vec<Aabb> {
        let mut boxes: Vec<Aabb> = self
            .colliders_near(p, radius)
            .map(|building| building.bb)
            .collect();
        for barrier in &self.barriers {
            if barrier.overlaps_segment(p, p, radius) {
                boxes.push(*barrier);
            }
        }
        boxes
    }

    fn vertical_overlap(feet: f32, body_height: f32, bb: Aabb) -> bool {
        feet.is_finite() && feet + body_height > 0.0 && feet < bb.height.max(0.5)
    }

    fn push_circle_from_box(p: &mut Vec3, bb: Aabb, radius: f32) -> Option<Vec2> {
        let pc = Vec2::new(p.x, p.z);
        let closest = Vec2::new(
            pc.x.clamp(bb.min.x, bb.max.x),
            pc.y.clamp(bb.min.y, bb.max.y),
        );
        let delta = pc - closest;
        let distance2 = delta.length_squared();
        if distance2 >= radius * radius {
            return None;
        }
        let distance = distance2.sqrt();
        let push = if distance > 1e-5 {
            delta / distance * (radius - distance)
        } else {
            let left = p.x - bb.min.x + radius;
            let right = bb.max.x + radius - p.x;
            let back = p.z - bb.min.y + radius;
            let front = bb.max.y + radius - p.z;
            let (amount, normal) = if left.min(right) < back.min(front) {
                (
                    left.min(right),
                    if left < right { Vec2::NEG_X } else { Vec2::X },
                )
            } else {
                (
                    back.min(front),
                    if back < front { Vec2::NEG_Y } else { Vec2::Y },
                )
            };
            normal * amount
        };
        p.x += push.x;
        p.z += push.y;
        Some(if push.length_squared() > 1e-8 {
            push.normalize()
        } else {
            Vec2::ZERO
        })
    }

    fn resolve_circle(&self, p: &mut Vec3, radius: f32) -> Option<Vec2> {
        let mut normal = None;
        for _ in 0..3 {
            let mut changed = false;
            for bb in self.solid_boxes_near(Vec2::new(p.x, p.z), radius + 1.0) {
                if Self::vertical_overlap(p.y, radius * 2.0, bb) {
                    if let Some(n) = Self::push_circle_from_box(p, bb, radius) {
                        normal = Some(n);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        normal
    }

    fn circle_box_sweep(start: Vec3, delta: Vec3, radius: f32, bb: Aabb) -> Option<(f32, Vec2)> {
        let bounds = bb.expanded(radius);
        let origin = Vec2::new(start.x, start.z);
        let direction = Vec2::new(delta.x, delta.z);
        let mut near: f32 = 0.0;
        let mut far: f32 = 1.0;
        let mut normal = Vec2::ZERO;
        for (o, d, min, max, axis) in [
            (origin.x, direction.x, bounds.min.x, bounds.max.x, Vec2::X),
            (origin.y, direction.y, bounds.min.y, bounds.max.y, Vec2::Y),
        ] {
            if d.abs() < 1e-7 {
                if o < min || o > max {
                    return None;
                }
                continue;
            }
            let mut entry = (min - o) / d;
            let mut exit = (max - o) / d;
            let entry_normal = if entry < exit {
                axis * -d.signum()
            } else {
                axis * d.signum()
            };
            if entry > exit {
                std::mem::swap(&mut entry, &mut exit);
            }
            if entry > near {
                near = entry;
                normal = entry_normal;
            }
            far = far.min(exit);
            if near > far {
                return None;
            }
        }
        if near < -1e-5 || near > 1.0 {
            return None;
        }
        let hit = near.max(0.0);
        let feet = start.y + delta.y * hit;
        if !Self::vertical_overlap(feet, radius * 2.0, bb) {
            return None;
        }
        if near <= 1e-5 {
            let center = bounds.center();
            let dx_left = origin.x - bounds.min.x;
            let dx_right = bounds.max.x - origin.x;
            let dy_back = origin.y - bounds.min.y;
            let dy_front = bounds.max.y - origin.y;
            normal = if dx_left.min(dx_right) < dy_back.min(dy_front) {
                if dx_left < dx_right {
                    Vec2::NEG_X
                } else {
                    Vec2::X
                }
            } else if dy_back < dy_front {
                Vec2::NEG_Y
            } else {
                Vec2::Y
            };
            if (origin - center).dot(normal) < 0.0 {
                normal = -normal;
            }
        }
        Some((hit, normal))
    }

    fn sweep_circle_step(&self, p: &mut Vec3, delta: Vec3, radius: f32) -> Option<Vec2> {
        let boxes = self.solid_boxes_near(
            Vec2::new(p.x, p.z),
            radius + delta.xz().length() + 1.0,
        );
        if boxes.is_empty() {
            *p += delta;
            return None;
        }
        let mut remaining = delta;
        let mut hit_normal = None;
        for _ in 0..boxes.len() + 4 {
            let mut earliest = 1.0;
            let mut earliest_normal = Vec2::ZERO;
            let mut found = false;
            for bb in &boxes {
                if let Some((t, normal)) = Self::circle_box_sweep(*p, remaining, radius, *bb) {
                    if t <= earliest + 1e-5 {
                        earliest = t.min(earliest);
                        earliest_normal = normal;
                        found = true;
                    }
                }
            }
            if !found {
                *p += remaining;
                break;
            }
            *p += remaining * earliest;
            if earliest_normal.length_squared() > 1e-8 {
                *p += Vec3::new(earliest_normal.x * 0.001, 0.0, earliest_normal.y * 0.001);
                remaining *= 1.0 - earliest;
                let into_surface = remaining
                    .dot(Vec3::new(earliest_normal.x, 0.0, earliest_normal.y))
                    .min(0.0);
                remaining -= Vec3::new(earliest_normal.x, 0.0, earliest_normal.y) * into_surface;
                hit_normal = Some(earliest_normal);
            } else {
                remaining = Vec3::ZERO;
            }
            if remaining.length_squared() < 1e-10 {
                break;
            }
            if let Some(normal) = self.resolve_circle(p, radius) {
                hit_normal = Some(normal);
            }
        }
        hit_normal
    }

    /// Continuous circle sweep. Substeps stabilise corners; the slab sweep in each step
    /// prevents tunnelling even when a frame delta is very large.
    pub fn move_circle(&mut self, p: &mut Vec3, delta: Vec3, radius: f32) -> Option<Vec2> {
        if !p.is_finite() || !delta.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        let length = delta.length();
        let start = *p;
        let mut normal = self.resolve_circle(p, radius);
        if length <= 1e-5 {
            return normal;
        }
        let step_length = (radius * 0.45).max(0.08);
        let steps = (length / step_length).ceil().max(1.0).min(256.0) as usize;
        let step = delta / steps as f32;
        for _ in 0..steps {
            if let Some(n) = self.sweep_circle_step(p, step, radius) {
                normal = Some(n);
            }
        }
        if normal.is_none() {
            *p = start + delta;
        }
        normal
    }

    /// Push an oriented vehicle box out of every solid it intersects at its current height.
    /// Vehicles above a roof, or below a collider, pass over/under it.
    pub fn collide_vehicle(
        &mut self,
        p: &mut Vec3,
        yaw: f32,
        half_length: f32,
        half_width: f32,
    ) -> Option<Vec2> {
        if !p.is_finite() || !yaw.is_finite() || !half_length.is_finite() || !half_width.is_finite()
        {
            return None;
        }
        let half_length = half_length.max(0.02);
        let half_width = half_width.max(0.02);
        let forward = Vec2::new(yaw.sin(), yaw.cos());
        let right = Vec2::new(forward.y, -forward.x);
        let reach = half_length.hypot(half_width) + 1.0;
        let mut normal = None;
        for _ in 0..3 {
            let mut changed = false;
            for bb in self.solid_boxes_near(Vec2::new(p.x, p.z), reach) {
                if !Self::vertical_overlap(p.y, 1.35, bb) {
                    continue;
                }
                let center = bb.center();
                let box_half = (bb.max - bb.min) * 0.5;
                let delta = Vec2::new(p.x, p.z) - center;
                let mut minimum_overlap = f32::INFINITY;
                let mut push_axis = Vec2::ZERO;
                for axis in [Vec2::X, Vec2::Y, forward, right] {
                    let vehicle_radius =
                        half_length * forward.dot(axis).abs() + half_width * right.dot(axis).abs();
                    let box_radius = box_half.x * axis.x.abs() + box_half.y * axis.y.abs();
                    let overlap = vehicle_radius + box_radius - delta.dot(axis).abs();
                    if overlap <= 1e-5 {
                        minimum_overlap = -1.0;
                        break;
                    }
                    if overlap < minimum_overlap {
                        minimum_overlap = overlap;
                        push_axis = if delta.dot(axis) >= 0.0 { axis } else { -axis };
                    }
                }
                if minimum_overlap > 0.0 {
                    p.x += push_axis.x * (minimum_overlap + 1e-4);
                    p.z += push_axis.y * (minimum_overlap + 1e-4);
                    normal = Some(push_axis);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        normal
    }

    /// Swept counterpart to `collide_vehicle` for callers with an explicit frame delta.
    pub fn move_vehicle(
        &mut self,
        p: &mut Vec3,
        delta: Vec3,
        yaw: f32,
        half_length: f32,
        half_width: f32,
    ) -> Option<Vec2> {
        if !p.is_finite()
            || !delta.is_finite()
            || !yaw.is_finite()
            || half_length <= 0.0
            || half_width <= 0.0
        {
            return None;
        }
        let length = delta.xz().length();
        let mut normal = self.collide_vehicle(p, yaw, half_length, half_width);
        if length <= 1e-5 {
            *p += delta;
            return normal;
        }
        let steps = (length / (half_length.min(half_width) * 0.4).max(0.08))
            .ceil()
            .max(1.0)
            .min(256.0) as usize;
        let step = delta / steps as f32;
        for _ in 0..steps {
            *p += step;
            if let Some(n) = self.collide_vehicle(p, yaw, half_length, half_width) {
                normal = Some(n);
            }
        }
        normal
    }

    /// Compatibility push-out API. Doors are interaction teleports, not collision holes.
    pub fn collide_circle(&self, p: &mut Vec3, r: f32) -> Option<Vec2> {
        if !p.is_finite() || !r.is_finite() || r <= 0.0 {
            return None;
        }
        let mut normal = None;
        for _ in 0..3 {
            let mut changed = false;
            for bb in self.solid_boxes_near(Vec2::new(p.x, p.z), r + 1.0) {
                if Self::vertical_overlap(p.y, r * 2.0, bb) {
                    if let Some(n) = Self::push_circle_from_box(p, bb, r) {
                        normal = Some(n);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        normal
    }

    pub fn destroy_buildings(&mut self, center: Vec2, radius: f32) -> Vec<Vec3> {
        if !center.is_finite() || !radius.is_finite() || radius < 0.0 {
            return Vec::new();
        }
        let mut destroyed = Vec::new();
        for (index, building) in self.buildings.iter().enumerate() {
            if !self.destroyed.contains(&index) && building.center().distance(center) <= radius {
                self.destroyed.insert(index);
                let half = (building.bb.max - building.bb.min) * 0.5;
                let center2 = building.center();
                let center3 = Vec3::new(
                    center2.x,
                    self.base_ground_height(center2.x, center2.y),
                    center2.y,
                );
                self.rubble.push(RubbleOverlay {
                    center: center3,
                    half,
                    height: (building.bb.height * 0.22).clamp(0.5, 3.0),
                    seed: index as u32 + 1,
                });
                destroyed.push(Vec3::new(center3.x, building.bb.height * 0.5, center3.z));
            }
        }
        destroyed
    }

    pub fn seg_blocked(&self, a: Vec3, b: Vec3) -> bool {
        let dir = b - a;
        let len = dir.length();
        if len < 1e-3 {
            return false;
        }
        let dir = dir / len;
        self.raycast_solid(a, dir, len).is_some()
    }

    /// Ray vs all standing building footprints and barriers, returns nearest distance.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<f32> {
        if !origin.is_finite() || !dir.is_finite() || !max_t.is_finite() || max_t <= 0.0 {
            return None;
        }
        let mut best: Option<f32> = None;
        let o = Vec2::new(origin.x, origin.z);
        let d = Vec2::new(dir.x, dir.z);
        for (bb, standing) in self
            .buildings
            .iter()
            .enumerate()
            .map(|(i, b)| (b.bb, !self.destroyed.contains(&i)))
            .chain(self.barriers.iter().map(|bb| (*bb, true)))
        {
            if !standing {
                continue;
            }
            let mut t0: f32 = 0.0;
            let mut t1: f32 = max_t;
            for (oo, dd, mn, mx) in [
                (o.x, d.x, bb.min.x, bb.max.x),
                (o.y, d.y, bb.min.y, bb.max.y),
            ] {
                if dd.abs() < 1e-6 {
                    if oo < mn || oo > mx {
                        t1 = -1.0;
                    }
                } else {
                    let mut ta = (mn - oo) / dd;
                    let mut tb = (mx - oo) / dd;
                    if ta > tb {
                        std::mem::swap(&mut ta, &mut tb);
                    }
                    t0 = t0.max(ta);
                    t1 = t1.min(tb);
                }
            }
            if t1 >= t0 && t0 >= 0.0 && t0 < max_t && best.map(|b| t0 < b).unwrap_or(true) {
                best = Some(t0);
            }
        }
        best
    }

    /// Ray vs standing building/barrier volumes with height limits (bullets).
    pub fn raycast_solid(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<f32> {
        if !origin.is_finite() || !dir.is_finite() || !max_t.is_finite() || max_t <= 0.0 {
            return None;
        }
        let mut best: Option<f32> = None;
        for (bb, standing) in self
            .buildings
            .iter()
            .enumerate()
            .map(|(i, b)| (b.bb, !self.destroyed.contains(&i)))
            .chain(self.barriers.iter().map(|bb| (*bb, true)))
        {
            if !standing {
                continue;
            }
            let mut t0: f32 = -1e9;
            let mut t1: f32 = 1e9;
            for (oo, dd, mn, mx) in [
                (origin.x, dir.x, bb.min.x, bb.max.x),
                (origin.z, dir.z, bb.min.y, bb.max.y),
                (origin.y, dir.y, 0.0, bb.height.max(1.0)),
            ] {
                if dd.abs() < 1e-6 {
                    if oo < mn || oo > mx {
                        t0 = 1.0;
                        t1 = -1.0;
                    }
                } else {
                    let mut ta = (mn - oo) / dd;
                    let mut tb = (mx - oo) / dd;
                    if ta > tb {
                        std::mem::swap(&mut ta, &mut tb);
                    }
                    t0 = t0.max(ta);
                    t1 = t1.min(tb);
                }
            }
            if t1 >= t0.max(0.0) && t0 < max_t {
                let t = t0.max(0.0);
                if best.map(|b| t < b).unwrap_or(true) {
                    best = Some(t);
                }
            }
        }
        best
    }

    pub fn map_uv(&self, x: f32, z: f32) -> [f32; 2] {
        [
            0.5 + x / (self.map_extent * 2.0),
            0.5 + z / (self.map_extent * 2.0),
        ]
    }

    /// Candidate sidewalk points for mission markers / collectibles.
    pub fn any_sidewalk_near(&self, rng: &mut Rng, center: Vec3, radius: f32) -> Vec3 {
        let mut best = self.any_sidewalk(rng);
        let mut best_distance = f32::INFINITY;
        for _ in 0..32 {
            let candidate = self.any_sidewalk(rng);
            let distance = Vec3::new(candidate.x - center.x, 0.0, candidate.z - center.z).length();
            if distance < best_distance {
                best_distance = distance;
                best = candidate;
            }
            if distance < radius {
                return candidate;
            }
        }
        best
    }

    pub fn any_sidewalk(&self, rng: &mut Rng) -> Vec3 {
        let k = rng.irange(0, N - 1);
        let l = rng.irange(0, N - 1);
        let cx = block_center(k);
        let cz = block_center(l);
        let edge = rng.irange(0, 3);
        let off = BLOCK_W * 0.5 - 2.2;
        let along = rng.range(-24.0, 24.0);
        match edge {
            0 => Vec3::new(cx + along, SIDEWALK_H, cz + off),
            1 => Vec3::new(cx + along, SIDEWALK_H, cz - off),
            2 => Vec3::new(cx + off, SIDEWALK_H, cz + along),
            _ => Vec3::new(cx - off, SIDEWALK_H, cz + along),
        }
    }
}

// ---------- minimap ----------

const MAP_DIM: u32 = 2048;
const MAP_EXTENT: f32 = HALF + 400.0;

fn map_px(x: f32, z: f32) -> (i32, i32) {
    (
        ((x + MAP_EXTENT) / (MAP_EXTENT * 2.0) * MAP_DIM as f32) as i32,
        ((z + MAP_EXTENT) / (MAP_EXTENT * 2.0) * MAP_DIM as f32) as i32,
    )
}

fn fill_rect(px: &mut [u8], x0: i32, z0: i32, x1: i32, z1: i32, c: [u8; 4]) {
    let d = MAP_DIM as i32;
    let (x0, x1) = (x0.max(0).min(d), x1.max(0).min(d));
    let (z0, z1) = (z0.max(0).min(d), z1.max(0).min(d));
    for z in z0..z1 {
        for x in x0..x1 {
            let o = ((z * d + x) * 4) as usize;
            px[o..o + 4].copy_from_slice(&c);
        }
    }
}

// ---------- world builder ----------

struct Ctx<'a> {
    rng: Rng,
    chunks: Vec<MeshBuilder>,
    ground: MeshBuilder,
    marks: MeshBuilder,
    buildings: Vec<Building>,
    lamps: Vec<Vec3>,
    trees: Vec<Vec3>,
    parked: Vec<(Vec3, f32)>,
    blocks: Vec<CityBlock>,
    mission_points: Vec<Vec3>,
    micro_spots: Vec<Vec3>,
    npc_anchors: Vec<Vec3>,
    water: Vec<WaterZone>,
    ramps: Vec<Ramp>,
    signals: Vec<TrafficSignal>,
    barriers: Vec<Aabb>,
    signs: Vec<WorldSign>,
    home_building: Option<usize>,
    map: Vec<u8>,
    _assets: &'a A::Assets,
}

const SIDEWALK: [f32; 4] = [1.0, 1.0, 1.0, 0.0];

pub fn build(r: &mut Renderer, device: &wgpu::Device, assets: &A::Assets) -> World {
    let mut ctx = Ctx {
        rng: Rng::new(0x5eed_1337),
        chunks: (0..(CHUNK_SIDE * CHUNK_SIDE))
            .map(|_| MeshBuilder::new())
            .collect(),
        ground: MeshBuilder::new(),
        marks: MeshBuilder::new(),
        buildings: Vec::new(),
        lamps: Vec::new(),
        trees: Vec::new(),
        parked: Vec::new(),
        blocks: Vec::new(),
        mission_points: Vec::new(),
        micro_spots: Vec::new(),
        npc_anchors: Vec::new(),
        water: Vec::new(),
        ramps: Vec::new(),
        signals: Vec::new(),
        barriers: Vec::new(),
        signs: Vec::new(),
        home_building: None,
        map: vec![0; (MAP_DIM * MAP_DIM * 4) as usize],
        _assets: assets,
    };

    // base map fill: asphalt
    for p in ctx.map.chunks_exact_mut(4) {
        p.copy_from_slice(&[36, 39, 44, 255]);
    }

    build_streets(&mut ctx);
    build_terrain(&mut ctx);

    for k in 0..N {
        for l in 0..N {
            build_block(&mut ctx, k, l);
        }
    }

    build_landmarks(&mut ctx);
    build_skyline(&mut ctx);

    // mission / collectible spots
    let mut rng = Rng::new(0xa55a);
    for _ in 0..10 {
        let p = {
            let k = rng.irange(0, N - 1);
            let l = rng.irange(0, N - 1);
            let cx = block_center(k);
            let cz = block_center(l);
            let along = rng.range(-22.0, 22.0);
            Vec3::new(cx + along, SIDEWALK_H + 0.02, cz + BLOCK_W * 0.5 - 2.4)
        };
        ctx.mission_points.push(p);
    }
    for i in 0..8 {
        let k = (i * 3 + 1) % N;
        let l = (i * 5 + 2) % N;
        let cx = block_center(k);
        let cz = block_center(l);
        let a = i as f32 * 0.9;
        ctx.micro_spots.push(Vec3::new(
            cx + a.sin() * 27.0,
            SIDEWALK_H + 0.1,
            cz + a.cos() * 27.0,
        ));
    }

    // upload chunk meshes
    let mut chunk_ids = Vec::new();
    for mb in &ctx.chunks {
        if mb.is_empty() {
            continue;
        }
        chunk_ids.push(r.add_mesh(device, mb));
    }
    let mut identity_items: Vec<(MeshId, u32)> = Vec::new();
    let ground_id = r.add_mesh(device, &ctx.ground);
    identity_items.push((ground_id, 0));
    let marks_id = r.add_mesh(device, &ctx.marks);
    identity_items.push((marks_id, 1));
    for id in &chunk_ids {
        identity_items.push((*id, 0));
    }
    let mut rubble_mesh = MeshBuilder::new();
    for i in 0..9 {
        let a = i as f32 * 2.399;
        let radius = 0.12 + (i % 4) as f32 * 0.13;
        rubble_mesh.box3(
            Vec3::new(
                a.cos() * radius,
                0.08 + (i % 3) as f32 * 0.035,
                a.sin() * radius,
            ),
            Vec3::new(
                0.22 + (i % 2) as f32 * 0.08,
                0.16 + (i % 3) as f32 * 0.06,
                0.2,
            ),
            A::TEX_BRICK,
            1.2,
            [0.36 + i as f32 * 0.015, 0.33, 0.3, 0.0],
        );
    }
    let rubble_mesh = r.add_mesh(device, &rubble_mesh);

    let mut grid: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
    for (i, b) in ctx.buildings.iter().enumerate() {
        let c = Vec2::new(
            (b.bb.min.x + b.bb.max.x) * 0.5,
            (b.bb.min.y + b.bb.max.y) * 0.5,
        );
        let (cx, cz) = World::grid_cell(c);
        for dx in -1..=1 {
            for dz in -1..=1 {
                grid.entry((cx + dx, cz + dz)).or_default().push(i as u32);
            }
        }
    }

    let home = ctx
        .home_building
        .and_then(|index| ctx.buildings.get(index))
        .map(|building| Vec3::new(building.door.x, SIDEWALK_H, building.door.y + 3.0))
        .unwrap_or(Vec3::new(
            block_center(8),
            SIDEWALK_H,
            block_center(6) + 16.0,
        ));
    let start = home + Vec3::new(0.0, 0.0, 6.0);

    World {
        buildings: ctx.buildings,
        grid,
        blocks: ctx.blocks,
        map: ctx.map,
        map_dim: MAP_DIM,
        map_extent: MAP_EXTENT,
        lamps: ctx.lamps,
        trees: ctx.trees,
        parked: ctx.parked,
        mission_points: ctx.mission_points,
        micro_spots: ctx.micro_spots,
        npc_anchors: ctx.npc_anchors,
        water: ctx.water,
        ramps: ctx.ramps,
        signals: ctx.signals,
        barriers: ctx.barriers,
        danger_zone: default_danger_zone(),
        destroyed: HashSet::new(),
        rubble: Vec::new(),
        rubble_mesh: Some(rubble_mesh),
        signs: ctx.signs,
        home,
        home_building: ctx.home_building,
        hospital: Vec3::new(block_center(1), SIDEWALK_H, block_center(3) + 16.0),
        police_station: Vec3::new(block_center(3), SIDEWALK_H, block_center(1) + 16.0),
        garage: Vec3::new(block_center(4) + 18.0, SIDEWALK_H, block_center(2) - 9.0),
        start,
        chunks: chunk_ids,
        identity_items,
    }
}

pub fn default_danger_zone() -> Aabb {
    Aabb {
        min: Vec2::new(-438.0, -438.0),
        max: Vec2::new(-334.0, -334.0),
        height: 2.8,
    }
}

fn build_terrain(ctx: &mut Ctx) {
    let forest = [0.24, 0.43, 0.25, 0.0];
    let sand = [0.92, 0.78, 0.48, 0.0];
    let ocean = [0.08, 0.42, 0.64, 0.0];
    let span = MAP_EXTENT * 2.0;

    // Forest continues beyond the northern and western city edges.
    ctx.ground.ground_quad(
        Vec3::new(0.0, -0.02, -CITY_EDGE - (MAP_EXTENT - CITY_EDGE) * 0.5),
        span,
        MAP_EXTENT - CITY_EDGE,
        0.0,
        A::TEX_GRASS,
        [span / 7.0, (MAP_EXTENT - CITY_EDGE) / 7.0],
        forest,
    );
    ctx.ground.ground_quad(
        Vec3::new(-CITY_EDGE - (MAP_EXTENT - CITY_EDGE) * 0.5, -0.02, 0.0),
        MAP_EXTENT - CITY_EDGE,
        span,
        0.0,
        A::TEX_GRASS,
        [(MAP_EXTENT - CITY_EDGE) / 7.0, span / 7.0],
        forest,
    );
    let (fx0, fz0) = map_px(-MAP_EXTENT, -MAP_EXTENT);
    let (fx1, fz1) = map_px(MAP_EXTENT, -CITY_EDGE);
    fill_rect(&mut ctx.map, fx0, fz0, fx1, fz1, [43, 88, 47, 255]);
    let (fx0, fz0) = map_px(-MAP_EXTENT, -CITY_EDGE);
    let (fx1, fz1) = map_px(-CITY_EDGE, MAP_EXTENT);
    fill_rect(&mut ctx.map, fx0, fz0, fx1, fz1, [43, 88, 47, 255]);

    // A broad sandy beach precedes the ocean to the east and south.
    let beach_center = CITY_EDGE + BEACH_WIDTH * 0.5;
    ctx.ground.ground_quad(
        Vec3::new(beach_center, -0.01, 0.0),
        BEACH_WIDTH,
        span,
        0.0,
        A::TEX_SIDEWALK,
        [BEACH_WIDTH / 5.0, span / 5.0],
        sand,
    );
    ctx.ground.ground_quad(
        Vec3::new(0.0, -0.01, beach_center),
        span,
        BEACH_WIDTH,
        0.0,
        A::TEX_SIDEWALK,
        [span / 5.0, BEACH_WIDTH / 5.0],
        sand,
    );
    let (bx0, bz0) = map_px(CITY_EDGE, -MAP_EXTENT);
    let (bx1, bz1) = map_px(OCEAN_EDGE, MAP_EXTENT);
    fill_rect(&mut ctx.map, bx0, bz0, bx1, bz1, [218, 188, 112, 255]);
    let (bx0, bz0) = map_px(-MAP_EXTENT, CITY_EDGE);
    let (bx1, bz1) = map_px(MAP_EXTENT, OCEAN_EDGE);
    fill_rect(&mut ctx.map, bx0, bz0, bx1, bz1, [218, 188, 112, 255]);

    let ocean_size = MAP_EXTENT - OCEAN_EDGE;
    let ocean_center = OCEAN_EDGE + ocean_size * 0.5;
    ctx.ground.ground_quad(
        Vec3::new(ocean_center, -0.04, 0.0),
        ocean_size,
        span,
        0.0,
        A::TEX_WINDOW2,
        [ocean_size / 9.0, span / 9.0],
        ocean,
    );
    ctx.ground.ground_quad(
        Vec3::new(0.0, -0.04, ocean_center),
        span,
        ocean_size,
        0.0,
        A::TEX_WINDOW2,
        [span / 9.0, ocean_size / 9.0],
        ocean,
    );
    let (ox0, oz0) = map_px(OCEAN_EDGE, -MAP_EXTENT);
    let (ox1, oz1) = map_px(MAP_EXTENT, MAP_EXTENT);
    fill_rect(&mut ctx.map, ox0, oz0, ox1, oz1, [26, 104, 158, 255]);
    let (ox0, oz0) = map_px(-MAP_EXTENT, OCEAN_EDGE);
    let (ox1, oz1) = map_px(MAP_EXTENT, MAP_EXTENT);
    fill_rect(&mut ctx.map, ox0, oz0, ox1, oz1, [26, 104, 158, 255]);

    ctx.water.push(WaterZone {
        kind: WaterKind::Ocean,
        bb: Aabb {
            min: Vec2::new(OCEAN_EDGE, -MAP_EXTENT),
            max: Vec2::new(MAP_EXTENT, MAP_EXTENT),
            height: 0.0,
        },
        surface: 0.02,
        depth: 4.5,
    });
    ctx.water.push(WaterZone {
        kind: WaterKind::Ocean,
        bb: Aabb {
            min: Vec2::new(-MAP_EXTENT, OCEAN_EDGE),
            max: Vec2::new(MAP_EXTENT, MAP_EXTENT),
            height: 0.0,
        },
        surface: 0.02,
        depth: 4.5,
    });

    // Shore details and dense outer forest.
    let mut rng = Rng::new(0xbeac);
    for i in 0..42 {
        let along = rng.range(-MAP_EXTENT + 30.0, MAP_EXTENT - 30.0);
        let x = if i % 2 == 0 {
            rng.range(CITY_EDGE + 10.0, OCEAN_EDGE - 12.0)
        } else {
            along
        };
        let z = if i % 2 == 0 {
            along
        } else {
            rng.range(CITY_EDGE + 10.0, OCEAN_EDGE - 12.0)
        };
        add_tree(ctx, Vec3::new(x, 0.0, z));
    }
    for _ in 0..150 {
        let x = rng.range(-MAP_EXTENT + 15.0, -CITY_EDGE - 12.0);
        let z = rng.range(-MAP_EXTENT + 15.0, MAP_EXTENT - 15.0);
        if (x + 590.0).abs() < 45.0 && (z + 120.0).abs() < 42.0 {
            continue;
        }
        add_tree(ctx, Vec3::new(x, 0.0, z));
    }
    for _ in 0..90 {
        let x = rng.range(-CITY_EDGE, MAP_EXTENT - 15.0);
        let z = rng.range(-MAP_EXTENT + 15.0, -CITY_EDGE - 12.0);
        add_tree(ctx, Vec3::new(x, 0.0, z));
    }
}

fn add_world_sign(
    ctx: &mut Ctx,
    pos: Vec3,
    yaw: f32,
    width: f32,
    height: f32,
    color: [f32; 4],
    label: &'static str,
) {
    let c = chunk_index(pos.x, pos.z);
    ctx.chunks[c].box3(
        pos,
        Vec3::new(width.max(0.2), height.max(0.2), 0.18),
        A::TEX_WHITE,
        1.0,
        color,
    );
    let bottom = (pos.y - height * 0.5).max(0.0);
    if bottom > 0.1 {
        for side in [-1.0f32, 1.0] {
            ctx.chunks[c].cylinder(
                Vec3::new(pos.x + side * width * 0.32, bottom * 0.5, pos.z),
                0.07,
                bottom,
                6,
                A::TEX_METAL,
                A::TEX_WHITE,
                [0.12, 0.14, 0.17, 0.0],
                [0.12, 0.14, 0.17, 0.0],
            );
        }
    }
    ctx.signs.push(WorldSign {
        pos,
        yaw,
        width,
        height,
        color,
        label,
    });
}

fn add_barrier_wall(ctx: &mut Ctx, a: Vec2, b: Vec2, height: f32, stripe: bool) {
    let horizontal = (a.x - b.x).abs() < 1e-3;
    let center = (a + b) * 0.5;
    let length = if horizontal {
        (a.y - b.y).abs()
    } else {
        (a.x - b.x).abs()
    };
    let half = if horizontal {
        Vec2::new(0.24, length * 0.5)
    } else {
        Vec2::new(length * 0.5, 0.24)
    };
    let bb = Aabb {
        min: center - half,
        max: center + half,
        height,
    };
    ctx.barriers.push(bb);
    let c = chunk_index(center.x, center.y);
    let size = if horizontal {
        Vec3::new(0.48, height, length)
    } else {
        Vec3::new(length, height, 0.48)
    };
    ctx.chunks[c].box3(
        Vec3::new(center.x, height * 0.5, center.y),
        size,
        A::TEX_METAL,
        0.7,
        [0.26, 0.28, 0.31, 0.0],
    );
    if stripe {
        let count = (length / 3.0).ceil() as usize;
        for i in 0..count {
            let t = -length * 0.5 + (i as f32 + 0.5) * length / count as f32;
            let p = if horizontal {
                Vec3::new(center.x, height * 0.52, center.y + t)
            } else {
                Vec3::new(center.x + t, height * 0.52, center.y)
            };
            let stripe_size = if horizontal {
                Vec3::new(0.52, 0.34, 1.15)
            } else {
                Vec3::new(1.15, 0.34, 0.52)
            };
            ctx.chunks[c].box3(
                p,
                stripe_size,
                A::TEX_WHITE,
                1.0,
                if i % 2 == 0 {
                    [1.0, 0.16, 0.12, 0.0]
                } else {
                    [0.95, 0.92, 0.78, 0.0]
                },
            );
        }
    }
}

fn add_ramp_visual(ctx: &mut Ctx, ramp: Ramp) {
    let c = chunk_index(ramp.pos.x, ramp.pos.y);
    let forward = Vec2::new(ramp.yaw.sin(), ramp.yaw.cos());
    let right = Vec2::new(forward.y, -forward.x);
    let base = ctx
        .blocks
        .iter()
        .find(|block| (Vec2::new(block.cx, block.cz) - ramp.pos).length() < 70.0)
        .map(|_| SIDEWALK_H)
        .unwrap_or(0.0);
    let low = ramp.pos - forward * (ramp.length * 0.5);
    let high = ramp.pos + forward * (ramp.length * 0.5);
    let l0 = Vec3::new(low.x, base, low.y);
    let l1 = Vec3::new(high.x, base + ramp.height, high.y);
    let r0 = l0 + Vec3::new(right.x * ramp.width * 0.5, 0.0, right.y * ramp.width * 0.5);
    let r1 = l1 + Vec3::new(right.x * ramp.width * 0.5, 0.0, right.y * ramp.width * 0.5);
    let l0b = l0 - Vec3::new(right.x * ramp.width * 0.5, 0.0, right.y * ramp.width * 0.5);
    let l1b = l1 - Vec3::new(right.x * ramp.width * 0.5, 0.0, right.y * ramp.width * 0.5);
    ctx.chunks[c].quad(
        r0,
        r1,
        l1,
        l0,
        Vec3::Y,
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        [0.96, 0.48, 0.12, 0.0],
        A::TEX_METAL,
    );
    ctx.chunks[c].quad(
        l0b,
        l1b,
        r1,
        r0,
        Vec3::new(forward.x, 0.0, forward.y).cross(Vec3::Y),
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        [0.25, 0.28, 0.32, 0.0],
        A::TEX_METAL,
    );
    for side in [-1.0f32, 1.0] {
        let a = l0
            + Vec3::new(
                right.x * ramp.width * 0.5 * side,
                0.0,
                right.y * ramp.width * 0.5 * side,
            );
        let b = l1
            + Vec3::new(
                right.x * ramp.width * 0.5 * side,
                0.0,
                right.y * ramp.width * 0.5 * side,
            );
        ctx.chunks[c].quad(
            a,
            b,
            b + Vec3::Y * 0.35,
            a + Vec3::Y * 0.35,
            Vec3::new(right.x * side, 0.0, right.y * side),
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            [1.0, 0.72, 0.12, 0.0],
            A::TEX_WHITE,
        );
    }
}

fn add_traffic_signal(ctx: &mut Ctx, pos: Vec2, yaw: f32, offset: f32) {
    let right = Vec2::new(yaw.cos(), -yaw.sin());
    let pole_pos = pos + right * (ROAD_W * 0.5 + 0.7);
    let c = chunk_index(pole_pos.x, pole_pos.y);
    ctx.chunks[c].cylinder(
        Vec3::new(pole_pos.x, 3.0, pole_pos.y),
        0.1,
        6.0,
        7,
        A::TEX_METAL,
        A::TEX_WHITE,
        [0.16, 0.18, 0.2, 0.0],
        [0.16, 0.18, 0.2, 0.0],
    );
    let arm_end = pole_pos - right * 3.2;
    let arm_size = Vec3::new(right.x.abs() * 3.2 + 0.12, 0.12, right.y.abs() * 3.2 + 0.12);
    ctx.chunks[c].box3(
        Vec3::new(
            (pole_pos.x + arm_end.x) * 0.5,
            5.8,
            (pole_pos.y + arm_end.y) * 0.5,
        ),
        arm_size,
        A::TEX_METAL,
        1.0,
        [0.16, 0.18, 0.2, 0.0],
    );
    ctx.chunks[c].box3(
        Vec3::new(arm_end.x, 5.25, arm_end.y),
        Vec3::new(0.55, 1.45, 0.45),
        A::TEX_METAL,
        1.0,
        [0.08, 0.1, 0.12, 0.0],
    );
    for (i, color) in [
        [1.0, 0.08, 0.05, 0.0],
        [1.0, 0.62, 0.05, 0.0],
        [0.08, 1.0, 0.3, 0.0],
    ]
    .into_iter()
    .enumerate()
    {
        ctx.chunks[c].cylinder(
            Vec3::new(arm_end.x, 5.65 - i as f32 * 0.4, arm_end.y + 0.25),
            0.14,
            0.08,
            10,
            A::TEX_WHITE,
            A::TEX_WHITE,
            color,
            color,
        );
    }
    ctx.signals.push(TrafficSignal { pos, yaw, offset });
}

fn build_landmarks(ctx: &mut Ctx) {
    let danger = default_danger_zone();
    let center = danger.center();
    let c = chunk_index(center.x, center.y);
    ctx.chunks[c].ground_quad(
        Vec3::new(center.x, 0.035, center.y),
        danger.max.x - danger.min.x,
        danger.max.y - danger.min.y,
        0.0,
        A::TEX_ASPHALT,
        [20.0, 20.0],
        [0.44, 0.045, 0.06, 0.0],
    );
    for i in 0..7 {
        let x = danger.min.x + 8.0 + i as f32 * 14.0;
        ctx.chunks[c].box3(
            Vec3::new(x, 0.06, center.y),
            Vec3::new(0.4, 0.04, danger.max.y - danger.min.y - 4.0),
            A::TEX_WHITE,
            1.0,
            [0.68, 0.06, 0.08, 0.0],
        );
    }
    let gap = 7.0;
    add_barrier_wall(
        ctx,
        danger.min,
        Vec2::new(danger.max.x, danger.min.y),
        danger.height,
        true,
    );
    add_barrier_wall(
        ctx,
        danger.min,
        Vec2::new(danger.min.x, danger.max.y),
        danger.height,
        true,
    );
    add_barrier_wall(
        ctx,
        Vec2::new(danger.max.x, danger.min.y),
        Vec2::new(danger.max.x, danger.max.y),
        danger.height,
        true,
    );
    add_barrier_wall(
        ctx,
        Vec2::new(danger.min.x, danger.max.y),
        Vec2::new(center.x - gap, danger.max.y),
        danger.height,
        true,
    );
    add_barrier_wall(
        ctx,
        Vec2::new(center.x + gap, danger.max.y),
        Vec2::new(danger.max.x, danger.max.y),
        danger.height,
        true,
    );
    for x in [center.x - gap, center.x + gap] {
        ctx.chunks[c].box3(
            Vec3::new(x, 1.6, danger.max.y),
            Vec3::new(0.7, 3.2, 0.7),
            A::TEX_METAL,
            1.0,
            [0.85, 0.12, 0.1, 0.0],
        );
    }
    add_world_sign(
        ctx,
        Vec3::new(center.x, 3.0, danger.max.y + 0.2),
        0.0,
        7.0,
        0.7,
        [1.0, 0.12, 0.08, 1.0],
        "ОПАСНАЯ ЗОНА",
    );
    let (mx0, mz0) = map_px(danger.min.x, danger.min.y);
    let (mx1, mz1) = map_px(danger.max.x, danger.max.y);
    fill_rect(&mut ctx.map, mx0, mz0, mx1, mz1, [116, 24, 34, 255]);

    // Industrial sheds and northern residential streets outside the regular blocks.
    for i in 0..9 {
        add_warehouse(
            ctx,
            -565.0 + (i % 2) as f32 * 34.0,
            -390.0 + i as f32 * 62.0,
            25.0,
            36.0,
        );
    }
    for i in 0..10 {
        add_house(
            ctx,
            -270.0 + i as f32 * 58.0,
            -600.0 + (i % 2) as f32 * 35.0,
            24.0,
            22.0,
            8.0 + (i % 3) as f32 * 2.0,
            i % 2 == 0,
        );
    }

    // One large horror house in a forest clearing, deliberately away from the small shacks.
    let horror_x = -590.0;
    let horror_z = -120.0;
    let horror_index = add_house(ctx, horror_x, horror_z, 42.0, 32.0, 8.5, false);
    if let Some(building) = ctx.buildings.get_mut(horror_index) {
        building.kind = 20;
        building.place_name = "Особняк «Черный лес»";
    }
    add_world_sign(
        ctx,
        Vec3::new(horror_x, 5.4, horror_z + 16.2),
        0.0,
        12.0,
        1.4,
        [0.62, 0.08, 0.16, 1.0],
        "ЧЕРНЫЙ ЛЕС",
    );
    ctx.npc_anchors
        .push(Vec3::new(horror_x, 0.0, horror_z + 23.0));

    let ramps = [
        Ramp {
            pos: Vec2::new(road_center(4) + 3.0, road_center(6) - 13.0),
            yaw: 0.0,
            length: 12.0,
            width: 5.0,
            height: 2.2,
        },
        Ramp {
            pos: Vec2::new(road_center(7) - 3.0, road_center(8) + 15.0),
            yaw: std::f32::consts::PI,
            length: 13.0,
            width: 5.5,
            height: 2.6,
        },
        Ramp {
            pos: Vec2::new(block_center(9) - 18.0, block_center(7) + 16.0),
            yaw: std::f32::consts::PI * 0.5,
            length: 11.0,
            width: 5.0,
            height: 2.0,
        },
        Ramp {
            pos: Vec2::new(road_center(2), road_center(9) - 8.0),
            yaw: std::f32::consts::PI,
            length: 10.0,
            width: 4.5,
            height: 1.7,
        },
    ];
    for ramp in ramps {
        add_ramp_visual(ctx, ramp);
        ctx.ramps.push(ramp);
    }

    for (i, (x, z)) in [(3, 3), (7, 3), (3, 7), (7, 7), (5, 5), (9, 7)]
        .into_iter()
        .enumerate()
    {
        let cx = road_center(x);
        let cz = road_center(z);
        add_traffic_signal(ctx, Vec2::new(cx, cz - 10.0), 0.0, i as f32 * 2.1);
        add_traffic_signal(
            ctx,
            Vec2::new(cx, cz + 10.0),
            std::f32::consts::PI,
            i as f32 * 2.1 + 7.0,
        );
        add_traffic_signal(
            ctx,
            Vec2::new(cx - 10.0, cz),
            std::f32::consts::PI * 0.5,
            i as f32 * 2.1 + 3.5,
        );
        add_traffic_signal(
            ctx,
            Vec2::new(cx + 10.0, cz),
            -std::f32::consts::PI * 0.5,
            i as f32 * 2.1 + 10.5,
        );
    }
}

fn chunk_index(x: f32, z: f32) -> usize {
    let cx = (((x + HALF) / (PITCH * 2.0)).floor() as i32).clamp(0, CHUNK_SIDE - 1) as usize;
    let cz = (((z + HALF) / (PITCH * 2.0)).floor() as i32).clamp(0, CHUNK_SIDE - 1) as usize;
    cz * CHUNK_SIDE as usize + cx
}

fn build_streets(ctx: &mut Ctx) {
    // ground
    let ext = HALF * 2.0 + 1200.0;
    ctx.ground.ground_quad(
        Vec3::new(0.0, 0.0, 0.0),
        ext,
        ext,
        0.0,
        A::TEX_ASPHALT,
        [ext / 8.0, ext / 8.0],
        [0.33, 0.34, 0.37, 0.0],
    );

    // lane markings
    let mark_col = [0.75, 0.73, 0.62, 0.0];
    for i in 0..=N {
        let c = road_center(i);
        for k in 0..N {
            let a = road_center(k) + ROAD_W * 0.5 + 2.0;
            let b = road_center(k + 1) - ROAD_W * 0.5 - 2.0;
            // center double line (solid)
            ctx.marks.ground_quad(
                Vec3::new(c - 0.16, 0.02, (a + b) * 0.5),
                0.12,
                b - a,
                0.0,
                A::TEX_WHITE,
                [1.0, 1.0],
                [0.8, 0.62, 0.25, 0.0],
            );
            ctx.marks.ground_quad(
                Vec3::new(c + 0.16, 0.02, (a + b) * 0.5),
                0.12,
                b - a,
                0.0,
                A::TEX_WHITE,
                [1.0, 1.0],
                [0.8, 0.62, 0.25, 0.0],
            );
            // lane dashes
            let mut t = a + 1.0;
            while t + 3.0 < b {
                for off in [-4.0f32, 4.0] {
                    ctx.marks.ground_quad(
                        Vec3::new(c + off, 0.02, t + 1.5),
                        0.12,
                        3.0,
                        0.0,
                        A::TEX_WHITE,
                        [1.0, 1.0],
                        mark_col,
                    );
                    ctx.marks.ground_quad(
                        Vec3::new(t + 1.5, 0.02, c + off),
                        3.0,
                        0.12,
                        0.0,
                        A::TEX_WHITE,
                        [1.0, 1.0],
                        mark_col,
                    );
                }
                t += 8.0;
            }
        }
    }
    // crosswalks + stop lines at intersections
    for i in 0..=N {
        for j in 0..=N {
            let cx = road_center(i);
            let cz = road_center(j);
            for side in 0..4 {
                let (nx, nz) = match side {
                    0 => (1.0, 0.0),
                    1 => (-1.0, 0.0),
                    2 => (0.0, 1.0),
                    _ => (0.0, -1.0),
                };
                let (px, pz) = if nx != 0.0 {
                    (cx + nx * (ROAD_W * 0.5 - 2.2), cz)
                } else {
                    (cx, cz + nz * (ROAD_W * 0.5 - 2.2))
                };
                for s in 0..6 {
                    let off = -3.75 + s as f32 * 1.5;
                    if nx != 0.0 {
                        ctx.marks.ground_quad(
                            Vec3::new(px, 0.02, pz + off),
                            2.6,
                            0.7,
                            0.0,
                            A::TEX_WHITE,
                            [1.0, 1.0],
                            [0.8, 0.8, 0.72, 0.0],
                        );
                    } else {
                        ctx.marks.ground_quad(
                            Vec3::new(px + off, 0.02, pz),
                            0.7,
                            2.6,
                            0.0,
                            A::TEX_WHITE,
                            [1.0, 1.0],
                            [0.8, 0.8, 0.72, 0.0],
                        );
                    }
                }
            }
        }
    }
}

fn sidewalk_slab(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32) {
    let c = chunk_index(x, z);
    ctx.chunks[c].box3(
        Vec3::new(x, SIDEWALK_H * 0.5, z),
        Vec3::new(w, SIDEWALK_H, d),
        A::TEX_SIDEWALK,
        0.5,
        SIDEWALK,
    );
}

fn build_block(ctx: &mut Ctx, k: i32, l: i32) {
    let cx = block_center(k);
    let cz = block_center(l);
    let style = match (k, l) {
        (0, 0) | (0, 1) | (1, 0) => 9,
        (3, 4) => 7,
        (7, 3) => 8,
        (2, 2) => 10,
        (3, 2) => 11,
        (5, 3) => 12,
        (1, 3) => 13,
        (3, 1) => 14,
        (4, 2) => 4,
        (5, 5) => 17,
        (9, 7) => 18,
        (0, 2) => 19,
        (8, 6) => 21,
        _ if k <= 1 || l >= 10 => 6,
        _ if k >= 10 || l <= 1 => 5,
        _ => {
            let roll = ctx.rng.f();
            if roll < 0.34 {
                0
            } else if roll < 0.66 {
                1
            } else if roll < 0.84 {
                2
            } else if roll < 0.94 {
                3
            } else {
                4
            }
        }
    };
    ctx.blocks.push(CityBlock { cx, cz, style });
    sidewalk_slab(ctx, cx, cz, BLOCK_W, BLOCK_W);

    // map: block slab under the buildings
    let (mx0, mz0) = map_px(cx - BLOCK_W * 0.5, cz - BLOCK_W * 0.5);
    let (mx1, mz1) = map_px(cx + BLOCK_W * 0.5, cz + BLOCK_W * 0.5);
    let block_col = match style {
        3 | 5 | 6 | 9 => [54, 82, 52, 255],
        4 => [62, 65, 71, 255],
        7 => [54, 112, 132, 255],
        8 => [94, 64, 112, 255],
        10 => [82, 48, 62, 255],
        11 => [62, 94, 62, 255],
        12 | 13 | 14 | 15 | 16 | 17 | 18 | 19 => [74, 78, 86, 255],
        20 => [38, 28, 39, 255],
        21 => [92, 104, 72, 255],
        _ => [86, 90, 98, 255],
    };
    fill_rect(&mut ctx.map, mx0, mz0, mx1, mz1, block_col);

    // curb ring
    let c = chunk_index(cx, cz);
    let curb = [0.42, 0.42, 0.42, 0.0];
    for (ox, oz, w, d) in [
        (0.0, BLOCK_W * 0.5, BLOCK_W, 0.35),
        (0.0, -BLOCK_W * 0.5, BLOCK_W, 0.35),
        (BLOCK_W * 0.5, 0.0, 0.35, BLOCK_W),
        (-BLOCK_W * 0.5, 0.0, 0.35, BLOCK_W),
    ] {
        ctx.chunks[c].box3(
            Vec3::new(cx + ox, SIDEWALK_H * 0.5 + 0.01, cz + oz),
            Vec3::new(w, SIDEWALK_H + 0.02, d),
            A::TEX_SIDEWALK,
            0.6,
            curb,
        );
    }

    match style {
        5 | 6 | 9 => {
            let c = chunk_index(cx, cz);
            ctx.chunks[c].box3(
                Vec3::new(cx, SIDEWALK_H + 0.03, cz),
                Vec3::new(BLOCK_W - 6.0, 0.06, BLOCK_W - 6.0),
                A::TEX_GRASS,
                0.16,
                [0.78, 0.96, 0.74, 0.0],
            );
            let count = if style == 9 { 18 } else { 28 };
            for i in 0..count {
                let a = i as f32 * 2.399;
                let radius = 4.0 + ((i * 7) % 25) as f32;
                add_tree(
                    ctx,
                    Vec3::new(cx + a.cos() * radius, SIDEWALK_H, cz + a.sin() * radius),
                );
            }
            if style == 6 {
                add_warehouse(ctx, cx - 11.0, cz + 6.0, 24.0, 30.0);
                add_warehouse(ctx, cx + 14.0, cz - 13.0, 22.0, 22.0);
            } else if style == 9 {
                for i in 0..3 {
                    let x = cx - 13.0 + i as f32 * 13.0;
                    let z = cz + 5.0 + (i % 2) as f32 * 8.0;
                    add_abandoned(ctx, x, z);
                }
            } else if ctx.rng.chance(0.65) {
                let ox = ctx.rng.range(-13.0, 13.0);
                let oz = ctx.rng.range(-13.0, 13.0);
                add_abandoned(ctx, cx + ox, cz + oz);
            } else if ctx.rng.chance(0.35) {
                add_secret(ctx, cx + 20.0, cz - 20.0);
            }
        }
        7 => {
            let c = chunk_index(cx, cz);
            ctx.chunks[c].box3(
                Vec3::new(cx, SIDEWALK_H + 0.03, cz),
                Vec3::new(BLOCK_W - 8.0, 0.06, BLOCK_W - 8.0),
                A::TEX_SIDEWALK,
                0.35,
                [0.82, 0.8, 0.72, 0.0],
            );
            add_pool(ctx, cx, cz);
            add_shop(ctx, cx, cz - 20.0, 24.0, 10.0, 3.4, 13, "Касса бассейна");
            add_world_sign(
                ctx,
                Vec3::new(cx, 3.5, cz - 14.7),
                0.0,
                12.0,
                0.8,
                [0.1, 0.65, 1.0, 1.0],
                "ГОРОДСКОЙ БАССЕЙН",
            );
            ctx.npc_anchors.extend([
                Vec3::new(cx - 15.0, SIDEWALK_H, cz + 10.0),
                Vec3::new(cx + 15.0, SIDEWALK_H, cz + 10.0),
                Vec3::new(cx - 15.0, SIDEWALK_H, cz - 8.0),
                Vec3::new(cx + 15.0, SIDEWALK_H, cz - 8.0),
            ]);
        }
        8 => {
            add_park(ctx, cx, cz);
            add_shop(
                ctx,
                cx - 17.0,
                cz - 16.0,
                20.0,
                14.0,
                4.0,
                14,
                "Билетная касса",
            );
            add_world_sign(
                ctx,
                Vec3::new(cx - 17.0, 4.1, cz - 8.7),
                0.0,
                13.0,
                0.9,
                [0.92, 0.24, 0.68, 1.0],
                "ЛУНА-ПАРК",
            );
            ctx.npc_anchors.extend([
                Vec3::new(cx - 4.0, SIDEWALK_H + 0.1, cz - 3.0),
                Vec3::new(cx + 5.0, SIDEWALK_H + 0.1, cz + 4.0),
                Vec3::new(cx - 10.0, SIDEWALK_H + 0.1, cz + 18.0),
                Vec3::new(cx + 18.0, SIDEWALK_H + 0.1, cz - 4.0),
                Vec3::new(cx - 18.0, SIDEWALK_H + 0.1, cz - 4.0),
                Vec3::new(cx + 4.0, SIDEWALK_H + 0.1, cz + 20.0),
            ]);
        }
        17 | 18 | 19 => {
            match style {
                17 => add_restaurant(ctx, cx, cz),
                18 => add_car_dealership(ctx, cx, cz),
                _ => add_nuclear_site(ctx, cx, cz),
            };
        }
        21 => {
            let c = chunk_index(cx, cz);
            ctx.chunks[c].box3(
                Vec3::new(cx, SIDEWALK_H + 0.04, cz),
                Vec3::new(BLOCK_W - 8.0, 0.08, BLOCK_W - 8.0),
                A::TEX_GRASS,
                0.2,
                [0.62, 0.82, 0.55, 0.0],
            );
            let index = add_house(ctx, cx, cz, 28.0, 24.0, 6.8, true);
            if let Some(building) = ctx.buildings.get_mut(index) {
                building.place_name = "Дом игрока";
            }
            ctx.home_building = Some(index);
            add_world_sign(
                ctx,
                Vec3::new(cx, 4.3, cz + 12.2),
                0.0,
                9.0,
                0.8,
                [0.24, 0.82, 0.62, 1.0],
                "ДОМ ИГРОКА",
            );
            for (ox, oz) in [(-23.0, -20.0), (23.0, -18.0), (-22.0, 20.0)] {
                add_tree(ctx, Vec3::new(cx + ox, SIDEWALK_H, cz + oz));
            }
            ctx.npc_anchors.push(Vec3::new(cx, SIDEWALK_H, cz + 17.0));
        }
        10 | 11 | 12 | 13 | 14 => {
            let (kind, name) = match style {
                10 => (8, "Модный дом «Неон»"),
                11 => (9, "Продукты 24"),
                12 => (7, "Амуниция"),
                13 => (6, "Больница"),
                _ => (15, "Полиция"),
            };
            add_shop(
                ctx,
                cx,
                cz,
                28.0,
                24.0,
                if style == 12 { 7.0 } else { 6.0 },
                kind,
                name,
            );
        }
        0 => {
            let count = if ctx.rng.chance(0.35) { 2 } else { 1 };
            if count == 1 {
                let w = ctx.rng.range(24.0, 34.0);
                let d = ctx.rng.range(22.0, 34.0);
                let h = ctx.rng.range(26.0, 62.0);
                add_tower(ctx, cx, cz, w, d, h);
            } else {
                let h1 = ctx.rng.range(20.0, 40.0);
                let h2 = ctx.rng.range(20.0, 40.0);
                add_tower(ctx, cx - 14.0, cz, 22.0, 26.0, h1);
                add_tower(ctx, cx + 14.0, cz, 22.0, 26.0, h2);
            }
        }
        1 => {
            // 2 or 4 brick buildings in a grid
            let four = ctx.rng.chance(0.55);
            if four {
                for (ox, oz) in [(-14.5, -14.5), (14.5, -14.5), (-14.5, 14.5), (14.5, 14.5)] {
                    let w = ctx.rng.range(18.0, 25.0);
                    let d = ctx.rng.range(18.0, 25.0);
                    let h = ctx.rng.range(8.0, 20.0);
                    add_brick(ctx, cx + ox, cz + oz, w, d, h);
                }
            } else {
                for (ox, oz, w, d) in [(-14.0, -10.0, 24.0, 28.0), (14.0, 12.0, 24.0, 30.0)] {
                    let h = ctx.rng.range(9.0, 22.0);
                    add_brick(ctx, cx + ox, cz + oz, w, d, h);
                }
            }
        }
        2 => {
            for (ox, oz) in [(-13.0, -13.0), (13.0, -13.0), (0.0, 14.0)] {
                if ctx.rng.chance(0.2) {
                    continue;
                }
                let modern = ctx.rng.chance(0.5);
                let w = ctx.rng.range(14.0, 20.0);
                let d = ctx.rng.range(11.0, 15.0);
                let h = if modern {
                    ctx.rng.range(7.5, 10.5)
                } else {
                    ctx.rng.range(4.6, 6.4)
                };
                add_house(ctx, cx + ox, cz + oz, w, d, h, modern);
            }
            // garden trees
            for _ in 0..3 {
                let t = Vec3::new(
                    cx + ctx.rng.range(-26.0, 26.0),
                    SIDEWALK_H,
                    cz + ctx.rng.range(-26.0, 26.0),
                );
                add_tree(ctx, t);
            }
        }
        3 => {
            // park
            let c = chunk_index(cx, cz);
            ctx.chunks[c].box3(
                Vec3::new(cx, SIDEWALK_H + 0.05, cz),
                Vec3::new(BLOCK_W - 8.0, 0.1, BLOCK_W - 8.0),
                A::TEX_GRASS,
                0.16,
                [0.9, 1.0, 0.85, 0.0],
            );
            for i in 0..9 {
                let a = i as f32 * 2.4;
                let rad = 8.0 + (i % 3) as f32 * 6.0;
                add_tree(
                    ctx,
                    Vec3::new(cx + a.cos() * rad, SIDEWALK_H + 0.1, cz + a.sin() * rad),
                );
            }
            // benches + fountain
            for i in 0..4 {
                let a = i as f32 * 1.57 + 0.4;
                let p = Vec3::new(cx + a.cos() * 8.5, SIDEWALK_H + 0.1, cz + a.sin() * 8.5);
                ctx.chunks[c].box3(
                    p + Vec3::Y * 0.28,
                    Vec3::new(1.8, 0.08, 0.5),
                    A::TEX_WHITE,
                    1.0,
                    [0.32, 0.24, 0.16, 0.0],
                );
                ctx.chunks[c].box3(
                    p + Vec3::Y * 0.14,
                    Vec3::new(0.12, 0.3, 0.12),
                    A::TEX_METAL,
                    1.0,
                    [0.25, 0.25, 0.25, 0.0],
                );
            }
            ctx.chunks[c].cylinder(
                Vec3::new(cx, SIDEWALK_H + 0.3, cz),
                2.6,
                0.5,
                18,
                A::TEX_METAL,
                A::TEX_WINDOW2,
                [0.55, 0.55, 0.6, 0.0],
                [0.3, 0.5, 0.7, 0.0],
            );
            if ctx.rng.chance(0.22) {
                add_secret(ctx, cx + 22.0, cz - 22.0);
            }
        }
        _ => {
            // parking lot
            let c = chunk_index(cx, cz);
            ctx.chunks[c].box3(
                Vec3::new(cx, SIDEWALK_H + 0.02, cz),
                Vec3::new(BLOCK_W - 9.0, 0.06, BLOCK_W - 9.0),
                A::TEX_ASPHALT,
                0.22,
                [0.55, 0.55, 0.6, 0.0],
            );
            for i in 0..5 {
                let z = cz - 20.0 + i as f32 * 10.0;
                ctx.marks.ground_quad(
                    Vec3::new(cx - 8.0, SIDEWALK_H + 0.07, z),
                    0.12,
                    5.0,
                    0.0,
                    A::TEX_WHITE,
                    [1.0, 1.0],
                    [0.6, 0.6, 0.6, 0.0],
                );
                ctx.marks.ground_quad(
                    Vec3::new(cx + 8.0, SIDEWALK_H + 0.07, z),
                    0.12,
                    5.0,
                    0.0,
                    A::TEX_WHITE,
                    [1.0, 1.0],
                    [0.6, 0.6, 0.6, 0.0],
                );
                ctx.parked.push((
                    Vec3::new(cx - 5.8, SIDEWALK_H, z + 2.5),
                    std::f32::consts::PI * 0.5,
                ));
                if ctx.rng.chance(0.6) {
                    ctx.parked.push((
                        Vec3::new(cx + 5.8, SIDEWALK_H, z + 2.5),
                        -std::f32::consts::PI * 0.5,
                    ));
                }
            }
            if k == 4 && l == 2 {
                add_shop(ctx, cx + 18.0, cz - 18.0, 16.0, 12.0, 4.0, 16, "Гараж");
            }
            // a microwave in the corner
            ctx.micro_spots
                .push(Vec3::new(cx + 24.0, SIDEWALK_H + 0.1, cz - 24.0));
        }
    }

    // street lamps along the block edges
    let lamp_col = [0.3, 0.31, 0.33, 0.0];
    let c = chunk_index(cx, cz);
    for i in 0..3 {
        let t = -24.0 + i as f32 * 24.0;
        for (ox, oz, nx, nz) in [
            (t, BLOCK_W * 0.5 - 1.2, 0.0, 1.0),
            (t, -BLOCK_W * 0.5 + 1.2, 0.0, -1.0),
            (BLOCK_W * 0.5 - 1.2, t, 1.0, 0.0),
            (-BLOCK_W * 0.5 + 1.2, t, -1.0, 0.0),
        ] {
            let p = Vec3::new(cx + ox, SIDEWALK_H, cz + oz);
            ctx.chunks[c].cylinder(
                p + Vec3::Y * 3.1,
                0.08,
                6.2,
                6,
                A::TEX_METAL,
                A::TEX_WHITE,
                lamp_col,
                lamp_col,
            );
            ctx.chunks[c].box3(
                p + Vec3::new(nx * 0.8, 6.2, nz * 0.8),
                Vec3::new(nx.abs() * 1.6 + 0.12, 0.12, nz.abs() * 1.6 + 0.12),
                A::TEX_METAL,
                2.0,
                lamp_col,
            );
            // warm glowing head
            ctx.chunks[c].box3(
                p + Vec3::new(nx * 1.5, 6.15, nz * 1.5),
                Vec3::new(0.5, 0.16, 0.5),
                A::TEX_WHITE,
                1.0,
                [1.4, 1.05, 0.62, 0.0],
            );
            ctx.lamps.push(p + Vec3::new(nx * 1.5, 0.0, nz * 1.5));
        }
    }

    // map drawing for roads around the block is done before the buildings are placed
}

fn push_building(
    ctx: &mut Ctx,
    x: f32,
    z: f32,
    w: f32,
    d: f32,
    h: f32,
    kind: u8,
    lit: bool,
    name: &'static str,
) -> usize {
    let bb = Aabb {
        min: Vec2::new(x - w * 0.5, z - d * 0.5),
        max: Vec2::new(x + w * 0.5, z + d * 0.5),
        height: SIDEWALK_H + h,
    };
    let index = ctx.buildings.len();
    ctx.buildings.push(Building {
        bb,
        kind,
        lit,
        door: Vec2::new(x, z + d * 0.5),
        place_name: name,
    });
    let (mx0, mz0) = map_px(bb.min.x, bb.min.y);
    let (mx1, mz1) = map_px(bb.max.x, bb.max.y);
    let color = match kind {
        2 => [66, 60, 52, 255],
        7 => [82, 52, 48, 255],
        8 => [74, 46, 66, 255],
        9 => [48, 80, 58, 255],
        10 => [45, 43, 40, 255],
        17 => [122, 58, 34, 255],
        18 => [42, 92, 126, 255],
        19 => [74, 82, 42, 255],
        20 => [32, 24, 35, 255],
        _ => [60, 54, 52, 255],
    };
    fill_rect(&mut ctx.map, mx0, mz0, mx1, mz1, color);
    index
}

fn add_door(ctx: &mut Ctx, x: f32, z: f32, _w: f32, d: f32) {
    let c = chunk_index(x, z);
    ctx.chunks[c].box3(
        Vec3::new(x, SIDEWALK_H + 1.2, z + d * 0.5 + 0.05),
        Vec3::new(2.1, 2.4, 0.12),
        A::TEX_DOOR2,
        1.0,
        [0.7, 0.74, 0.78, 0.0],
    );
    ctx.chunks[c].box3(
        Vec3::new(x, SIDEWALK_H + 2.55, z + d * 0.5 + 0.45),
        Vec3::new(3.0, 0.18, 1.1),
        A::TEX_METAL,
        1.0,
        [0.18, 0.2, 0.24, 0.0],
    );
}

fn add_shop(
    ctx: &mut Ctx,
    x: f32,
    z: f32,
    w: f32,
    d: f32,
    h: f32,
    kind: u8,
    name: &'static str,
) -> usize {
    let c = chunk_index(x, z);
    let tex = match kind {
        7 => A::TEX_BRICK,
        8 => A::TEX_MODERN,
        9 => A::TEX_CABIN,
        17 => A::TEX_BRICK,
        18 => A::TEX_MODERN,
        19 => A::TEX_METAL,
        _ => A::TEX_TOWER,
    };
    let paint = match kind {
        7 => [0.62, 0.35, 0.24, 0.0],
        8 => [0.72, 0.32, 0.58, 0.0],
        9 => [0.38, 0.66, 0.4, 0.0],
        17 => [0.82, 0.32, 0.12, 0.0],
        18 => [0.12, 0.52, 0.78, 0.0],
        19 => [0.58, 0.66, 0.18, 0.0],
        _ => [0.42, 0.68, 0.85, 0.0],
    };
    ctx.chunks[c].box3_uv(
        Vec3::new(x, SIDEWALK_H + h * 0.5, z),
        Vec3::new(w, h, d),
        tex,
        [1.0 / 4.0, 1.0 / 3.0, 1.0 / 4.0],
        paint,
    );
    ctx.chunks[c].box3(
        Vec3::new(x, SIDEWALK_H + h + 0.12, z),
        Vec3::new(w + 0.4, 0.24, d + 0.4),
        A::TEX_METAL,
        2.0,
        [0.2, 0.22, 0.25, 0.0],
    );
    for sx in [-1.0f32, 1.0] {
        ctx.chunks[c].box3(
            Vec3::new(x + sx * w * 0.32, SIDEWALK_H + 1.7, z + d * 0.5 + 0.08),
            Vec3::new(w * 0.23, 2.5, 0.12),
            A::TEX_WINDOW2,
            1.0,
            [0.38, 0.68, 0.86, 0.0],
        );
    }
    ctx.chunks[c].box3(
        Vec3::new(x, SIDEWALK_H + 3.3, z + d * 0.5 + 0.15),
        Vec3::new(w * 0.84, 0.85, 0.18),
        A::TEX_WHITE,
        1.0,
        paint,
    );
    for sx in [-1.0f32, 1.0] {
        ctx.chunks[c].cylinder(
            Vec3::new(x + sx * w * 0.42, SIDEWALK_H + 2.0, z + d * 0.5 + 0.75),
            0.06,
            4.0,
            6,
            A::TEX_METAL,
            A::TEX_WHITE,
            [0.18, 0.2, 0.22, 0.0],
            [0.18, 0.2, 0.22, 0.0],
        );
    }
    add_door(ctx, x, z, w, d);
    push_building(ctx, x, z, w, d, h, kind, true, name)
}

fn add_warehouse(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32) {
    let c = chunk_index(x, z);
    ctx.chunks[c].box3_uv(
        Vec3::new(x, SIDEWALK_H + 4.0, z),
        Vec3::new(w, 8.0, d),
        A::TEX_METAL,
        [1.0 / 5.0, 1.0 / 5.0, 1.0 / 5.0],
        [0.52, 0.56, 0.58, 0.0],
    );
    ctx.chunks[c].box3(
        Vec3::new(x, SIDEWALK_H + 8.2, z),
        Vec3::new(w + 0.4, 0.4, d + 0.4),
        A::TEX_METAL,
        1.0,
        [0.24, 0.26, 0.28, 0.0],
    );
    ctx.chunks[c].box3(
        Vec3::new(x, SIDEWALK_H + 3.0, z + d * 0.5 + 0.08),
        Vec3::new(w * 0.55, 6.0, 0.14),
        A::TEX_DOOR,
        1.0,
        [0.34, 0.38, 0.4, 0.0],
    );
    push_building(ctx, x, z, w, d, 8.0, 1, false, "Промышленный склад");
}

fn add_abandoned(ctx: &mut Ctx, x: f32, z: f32) {
    add_house(ctx, x, z, 13.0, 11.0, 4.2, false);
    let c = chunk_index(x, z);
    for side in [-3.6f32, 3.6] {
        ctx.chunks[c].box3(
            Vec3::new(x + side, SIDEWALK_H + 1.8, z + 5.58),
            Vec3::new(2.1, 1.9, 0.12),
            A::TEX_METAL,
            1.0,
            [0.17, 0.13, 0.1, 0.0],
        );
        ctx.chunks[c].box3(
            Vec3::new(x + side, SIDEWALK_H + 1.8, z + 5.66),
            Vec3::new(2.3, 0.16, 0.08),
            A::TEX_CABIN,
            1.0,
            [0.31, 0.23, 0.16, 0.0],
        );
    }
    for i in 0..5 {
        let ox = -5.0 + i as f32 * 2.3;
        ctx.chunks[c].box3(
            Vec3::new(x + ox, SIDEWALK_H + 0.22, z + 7.0 + (i % 2) as f32),
            Vec3::new(1.3, 0.44, 0.8),
            A::TEX_BRICK,
            1.0,
            [0.32, 0.3, 0.27, 0.0],
        );
    }
    if let Some(building) = ctx.buildings.last_mut() {
        building.kind = 10;
        building.place_name = "Заброшенный дом";
    }
}

fn add_secret(ctx: &mut Ctx, x: f32, z: f32) {
    add_house(ctx, x, z, 8.0, 8.0, 3.0, true);
    if let Some(building) = ctx.buildings.last_mut() {
        building.kind = 4;
        building.place_name = "Секретный тайник";
    }
}

fn add_tower(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32, h: f32) {
    let c = chunk_index(x, z);
    let lit = ctx.rng.chance(0.6);
    let tint = if lit {
        [1.06, 1.0, 0.94, 0.0]
    } else {
        [0.92, 0.95, 1.0, 0.0]
    };
    ctx.chunks[c].box3_uv(
        Vec3::new(x, SIDEWALK_H + h * 0.5, z),
        Vec3::new(w, h, d),
        A::TEX_TOWER,
        [1.0 / 13.0, 1.0 / 11.5, 1.0 / 13.0],
        tint,
    );
    // roof slab + parapet
    let parapet = [0.52, 0.52, 0.55, 0.0];
    ctx.chunks[c].box3(
        Vec3::new(x, SIDEWALK_H + h + 0.25, z),
        Vec3::new(w + 0.3, 0.5, d + 0.3),
        A::TEX_METAL,
        3.0,
        parapet,
    );
    // rooftop boxes
    let n = ctx.rng.irange(1, 3);
    for i in 0..n {
        let bw = ctx.rng.range(2.0, 4.5);
        let bh = ctx.rng.range(0.8, 2.4);
        let ox = ctx.rng.range(-w * 0.25, w * 0.25);
        let oz = ctx.rng.range(-d * 0.25, d * 0.25);
        let _ = i;
        ctx.chunks[c].box3(
            Vec3::new(x + ox, SIDEWALK_H + h + 0.5 + bh * 0.5, z + oz),
            Vec3::new(bw, bh, bw * 0.8),
            A::TEX_METAL,
            2.0,
            [0.42, 0.43, 0.45, 0.0],
        );
    }
    if ctx.rng.chance(0.5) {
        // antenna
        ctx.chunks[c].cylinder(
            Vec3::new(x, SIDEWALK_H + h + 3.0, z),
            0.06,
            5.0,
            5,
            A::TEX_METAL,
            A::TEX_WHITE,
            [0.3, 0.3, 0.3, 0.0],
            [0.3, 0.3, 0.3, 0.0],
        );
    }
    add_door(ctx, x, z, w, d);
    push_building(ctx, x, z, w, d, h, 3, lit, "ЖК «Высота»");
}

fn building_wall_decor(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32, h: f32) {
    let c = chunk_index(x, z);
    let floors = (h / 3.3).floor() as i32;
    let win_cols = |len: f32| (len / 3.4).floor().max(1.0) as i32;
    for side in 0..4i32 {
        let len = if side < 2 { w } else { d };
        let (base, tan) = match side {
            0 => (Vec3::new(x, 0.0, z + d * 0.5 + 0.03), Vec3::X),
            1 => (Vec3::new(x, 0.0, z - d * 0.5 - 0.03), Vec3::NEG_X),
            2 => (Vec3::new(x + w * 0.5 + 0.03, 0.0, z), Vec3::NEG_Z),
            _ => (Vec3::new(x - w * 0.5 - 0.03, 0.0, z), Vec3::Z),
        };
        let nrm = tan.cross(Vec3::Y);
        let cols = win_cols(len);
        for f in 0..floors {
            let y = SIDEWALK_H + 1.6 + f as f32 * 3.3;
            for i in 0..cols {
                let t = (i as f32 + 0.5) / cols as f32 * len - len * 0.5;
                let lit = ctx.rng.chance(0.18);
                let tint = if lit {
                    [1.45, 1.2, 0.8, 0.0]
                } else {
                    [0.72, 0.76, 0.82, 0.0]
                };
                let tex = if ctx.rng.chance(0.5) {
                    A::TEX_WINDOW
                } else {
                    A::TEX_WINDOW2
                };
                let p0 = base + tan * (t - 0.72) + Vec3::Y * y;
                let p1 = base + tan * (t + 0.72) + Vec3::Y * y;
                let p2 = p1 + Vec3::Y * 1.85;
                let p3 = p0 + Vec3::Y * 1.85;
                ctx.chunks[c].quad(
                    p0,
                    p1,
                    p2,
                    p3,
                    nrm,
                    [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                    tint,
                    tex,
                );
            }
        }
    }
}

fn add_brick(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32, h: f32) {
    let c = chunk_index(x, z);
    let tint = [0.95, 0.93, 0.92, 0.0];
    ctx.chunks[c].box3_uv(
        Vec3::new(x, SIDEWALK_H + h * 0.5, z),
        Vec3::new(w, h, d),
        A::TEX_BRICK,
        [1.0 / 3.2, 1.0 / 2.2, 1.0 / 3.2],
        tint,
    );
    // parapet
    ctx.chunks[c].box3(
        Vec3::new(x, SIDEWALK_H + h + 0.2, z),
        Vec3::new(w + 0.24, 0.4, d + 0.24),
        A::TEX_METAL,
        3.0,
        [0.46, 0.44, 0.43, 0.0],
    );
    building_wall_decor(ctx, x, z, w, d, h);
    // awning shop on front
    if ctx.rng.chance(0.6) {
        let awn = *ctx.rng.pick(&[
            [0.55, 0.12, 0.12, 0.0],
            [0.12, 0.32, 0.18, 0.0],
            [0.16, 0.2, 0.45, 0.0],
        ]);
        let ww = w * 0.5;
        let ox = ctx.rng.range(-w * 0.15, w * 0.15);
        ctx.chunks[c].box3(
            Vec3::new(x + ox, SIDEWALK_H + 2.75, z + d * 0.5 + 0.5),
            Vec3::new(ww, 0.1, 1.0),
            A::TEX_WHITE,
            1.0,
            awn,
        );
    }
    add_door(ctx, x, z, w, d);
    push_building(ctx, x, z, w, d, h, 3, false, "ЖК «Кирпичный»");
}

fn add_house(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32, h: f32, modern: bool) -> usize {
    let c = chunk_index(x, z);
    if modern {
        ctx.chunks[c].box3(
            Vec3::new(x, SIDEWALK_H + h * 0.5, z),
            Vec3::new(w, h, d),
            A::TEX_MODERN,
            1.0 / w.max(d),
            [0.86, 0.84, 0.82, 0.0],
        );
        ctx.chunks[c].box3(
            Vec3::new(x, SIDEWALK_H + h + 0.15, z),
            Vec3::new(w + 0.5, 0.3, d + 0.5),
            A::TEX_METAL,
            2.0,
            [0.35, 0.35, 0.36, 0.0],
        );
        // terrace glass
        ctx.chunks[c].quad(
            Vec3::new(x - w * 0.3, SIDEWALK_H + h - 1.6, z + d * 0.5 + 0.06),
            Vec3::new(x + w * 0.3, SIDEWALK_H + h - 1.6, z + d * 0.5 + 0.06),
            Vec3::new(x + w * 0.3, SIDEWALK_H + h - 0.2, z + d * 0.5 + 0.06),
            Vec3::new(x - w * 0.3, SIDEWALK_H + h - 0.2, z + d * 0.5 + 0.06),
            Vec3::Z,
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            [0.7, 0.8, 0.95, 0.0],
            A::TEX_WINDOW2,
        );
    } else {
        // wooden cabin with gable roof
        ctx.chunks[c].box3(
            Vec3::new(x, SIDEWALK_H + h * 0.5, z),
            Vec3::new(w, h, d),
            A::TEX_CABIN,
            1.0 / w.max(d),
            [0.95, 0.9, 0.82, 0.0],
        );
        // roof slabs
        let rh = 2.0;
        let m = Mat4::from_translation(Vec3::new(x, SIDEWALK_H + h + 0.6, z));
        let slope = Mat4::from_rotation_x(0.62);
        let left = m * Mat4::from_translation(Vec3::new(0.0, 0.0, -d * 0.24)) * slope;
        let right = m
            * Mat4::from_translation(Vec3::new(0.0, 0.0, d * 0.24))
            * Mat4::from_rotation_x(-0.62);
        let mut roof = MeshBuilder::new();
        roof.box3(
            Vec3::ZERO,
            Vec3::new(w + 0.8, 0.18, d * 0.62),
            A::TEX_BRICK,
            1.0,
            [0.35, 0.22, 0.18, 0.0],
        );
        ctx.chunks[c].append_transformed(&roof, left);
        ctx.chunks[c].append_transformed(&roof, right);
        // porch posts
        for i in 0..3 {
            let px = x - w * 0.4 + i as f32 * w * 0.4;
            ctx.chunks[c].cylinder(
                Vec3::new(px, SIDEWALK_H + 1.2, z + d * 0.5 + 0.7),
                0.09,
                2.4,
                5,
                A::TEX_METAL,
                A::TEX_WHITE,
                [0.6, 0.5, 0.4, 0.0],
                [0.6, 0.5, 0.4, 0.0],
            );
        }
        let _ = rh;
    }
    add_door(ctx, x, z, w, d);
    push_building(ctx, x, z, w, d, h, 2, false, "Частный дом")
}

fn add_pool(ctx: &mut Ctx, cx: f32, cz: f32) {
    let c = chunk_index(cx, cz);
    let center_z = cz + 2.0;
    let surface = 0.16;
    let depth = 2.5;
    // The visible basin drops below the deck; WaterZone supplies the matching walkable floor.
    ctx.chunks[c].box3(
        Vec3::new(cx, -depth + 0.1, center_z),
        Vec3::new(38.0, 0.2, 32.0),
        A::TEX_WINDOW2,
        0.2,
        [0.08, 0.36, 0.62, 0.0],
    );
    ctx.chunks[c].box3(
        Vec3::new(cx, surface - 0.05, center_z),
        Vec3::new(37.6, 0.1, 31.6),
        A::TEX_WINDOW2,
        0.16,
        [0.08, 0.68, 0.94, 0.0],
    );
    for (x, z, w, d) in [
        (cx, center_z - 16.0, 38.8, 0.5),
        (cx, center_z + 16.0, 38.8, 0.5),
        (cx - 19.0, center_z, 0.5, 32.0),
        (cx + 19.0, center_z, 0.5, 32.0),
    ] {
        ctx.chunks[c].box3(
            Vec3::new(x, SIDEWALK_H + 0.12, z),
            Vec3::new(w, 0.24, d),
            A::TEX_WHITE,
            0.8,
            [0.9, 0.94, 0.96, 0.0],
        );
    }
    for x in [-12.0, 0.0, 12.0] {
        ctx.chunks[c].box3(
            Vec3::new(cx + x, surface + 0.01, center_z),
            Vec3::new(0.12, 0.02, 29.0),
            A::TEX_WHITE,
            1.0,
            [0.78, 0.94, 1.0, 0.0],
        );
    }
    for z in [-8.0, 2.0, 12.0] {
        ctx.chunks[c].box3(
            Vec3::new(cx, surface + 0.012, center_z + z),
            Vec3::new(35.0, 0.02, 0.12),
            A::TEX_WHITE,
            1.0,
            [0.78, 0.94, 1.0, 0.0],
        );
    }
    ctx.water.push(WaterZone {
        kind: WaterKind::Pool,
        bb: Aabb {
            min: Vec2::new(cx - 18.8, center_z - 15.8),
            max: Vec2::new(cx + 18.8, center_z + 15.8),
            height: 0.3,
        },
        surface,
        depth,
    });

    // Two elevated waterslides with bright enclosed tubes.
    for (index, x) in [cx - 12.0, cx + 12.0].into_iter().enumerate() {
        let tower_z = center_z - 12.0;
        ctx.chunks[c].box3(
            Vec3::new(x, 2.9, tower_z),
            Vec3::new(3.2, 5.8, 3.2),
            A::TEX_WHITE,
            0.5,
            if index == 0 {
                [0.94, 0.24, 0.54, 0.0]
            } else {
                [0.96, 0.62, 0.12, 0.0]
            },
        );
        let mut tube = MeshBuilder::new();
        tube.cylinder(
            Vec3::ZERO,
            0.72,
            13.0,
            12,
            A::TEX_WHITE,
            A::TEX_WHITE,
            if index == 0 {
                [0.98, 0.22, 0.58, 0.0]
            } else {
                [1.0, 0.68, 0.1, 0.0]
            },
            if index == 0 {
                [0.98, 0.22, 0.58, 0.0]
            } else {
                [1.0, 0.68, 0.1, 0.0]
            },
        );
        let slide = Mat4::from_translation(Vec3::new(x, 2.55, tower_z + 5.8))
            * Mat4::from_rotation_x(std::f32::consts::PI * 0.36);
        ctx.chunks[c].append_transformed(&tube, slide);
        for step in 0..12 {
            ctx.chunks[c].box3(
                Vec3::new(
                    x + (if index == 0 { -1.8 } else { 1.8 }),
                    0.2 + step as f32 * 0.45,
                    tower_z + 1.0,
                ),
                Vec3::new(1.0, 0.12, 0.55),
                A::TEX_METAL,
                1.0,
                [0.74, 0.78, 0.82, 0.0],
            );
        }
    }
    // Ladders at the shallow-looking visual edge and starting blocks.
    for x in [cx - 18.4, cx + 18.4] {
        for z in [center_z - 4.0, center_z + 8.0] {
            for side in [-0.45, 0.45] {
                ctx.chunks[c].cylinder(
                    Vec3::new(x + side, 1.0, z),
                    0.05,
                    2.0,
                    6,
                    A::TEX_METAL,
                    A::TEX_WHITE,
                    [0.78, 0.82, 0.86, 0.0],
                    [0.78, 0.82, 0.86, 0.0],
                );
            }
            for y in [0.35, 0.85, 1.35, 1.85] {
                ctx.chunks[c].box3(
                    Vec3::new(x, y, z),
                    Vec3::new(1.0, 0.06, 0.08),
                    A::TEX_METAL,
                    1.0,
                    [0.8, 0.84, 0.88, 0.0],
                );
            }
        }
    }
    for i in 0..5 {
        let x = cx - 16.0 + i as f32 * 8.0;
        ctx.chunks[c].box3(
            Vec3::new(x, surface + 0.22, center_z + 13.5),
            Vec3::new(1.2, 0.44, 1.0),
            A::TEX_WHITE,
            1.0,
            [0.16, 0.48, 0.82, 0.0],
        );
    }
    // Paid entry remains outside the basin, on the south deck.
    for x in [cx - 8.0, cx + 8.0] {
        ctx.chunks[c].box3(
            Vec3::new(x, 0.55, cz - 18.0),
            Vec3::new(0.16, 1.1, 2.4),
            A::TEX_METAL,
            1.0,
            [0.16, 0.52, 0.74, 0.0],
        );
    }
}

fn add_park(ctx: &mut Ctx, cx: f32, cz: f32) {
    let c = chunk_index(cx, cz);
    ctx.chunks[c].box3(
        Vec3::new(cx, SIDEWALK_H + 0.05, cz),
        Vec3::new(BLOCK_W - 8.0, 0.1, BLOCK_W - 8.0),
        A::TEX_GRASS,
        0.16,
        [0.72, 0.96, 0.58, 0.0],
    );
    ctx.chunks[c].box3(
        Vec3::new(cx, SIDEWALK_H + 0.115, cz),
        Vec3::new(6.0, 0.03, 54.0),
        A::TEX_SIDEWALK,
        0.4,
        [0.94, 0.84, 0.62, 0.0],
    );
    ctx.chunks[c].box3(
        Vec3::new(cx, SIDEWALK_H + 0.116, cz),
        Vec3::new(54.0, 0.03, 6.0),
        A::TEX_SIDEWALK,
        0.4,
        [0.94, 0.84, 0.62, 0.0],
    );
    for i in 0..9 {
        let a = i as f32 * 2.4;
        let rad = 8.0 + (i % 3) as f32 * 6.0;
        add_tree(
            ctx,
            Vec3::new(cx + a.cos() * rad, SIDEWALK_H + 0.1, cz + a.sin() * rad),
        );
    }
    // Bright perimeter fencing with openings at the middle of each side.
    for (a, b) in [
        (
            Vec2::new(cx - 27.0, cz - 27.0),
            Vec2::new(cx - 5.0, cz - 27.0),
        ),
        (
            Vec2::new(cx + 5.0, cz - 27.0),
            Vec2::new(cx + 27.0, cz - 27.0),
        ),
        (
            Vec2::new(cx - 27.0, cz + 27.0),
            Vec2::new(cx - 5.0, cz + 27.0),
        ),
        (
            Vec2::new(cx + 5.0, cz + 27.0),
            Vec2::new(cx + 27.0, cz + 27.0),
        ),
        (
            Vec2::new(cx - 27.0, cz - 27.0),
            Vec2::new(cx - 27.0, cz + 27.0),
        ),
        (
            Vec2::new(cx + 27.0, cz - 27.0),
            Vec2::new(cx + 27.0, cz + 27.0),
        ),
    ] {
        let length = (b - a).length();
        let horizontal = (a.y - b.y).abs() < 0.01;
        let center = (a + b) * 0.5;
        ctx.chunks[c].box3(
            Vec3::new(center.x, 0.6, center.y),
            if horizontal {
                Vec3::new(length, 0.12, 0.12)
            } else {
                Vec3::new(0.12, 0.12, length)
            },
            A::TEX_WHITE,
            1.0,
            [0.96, 0.3, 0.62, 0.0],
        );
        ctx.chunks[c].box3(
            Vec3::new(center.x, 0.3, center.y),
            if horizontal {
                Vec3::new(length, 0.1, 0.12)
            } else {
                Vec3::new(0.12, 0.1, length)
            },
            A::TEX_WHITE,
            1.0,
            [0.22, 0.62, 0.96, 0.0],
        );
        let posts = (length / 4.0).ceil() as usize;
        for i in 0..=posts {
            let t = i as f32 / posts as f32;
            let p = a.lerp(b, t);
            ctx.chunks[c].cylinder(
                Vec3::new(p.x, 0.6, p.y),
                0.08,
                1.2,
                6,
                A::TEX_METAL,
                A::TEX_WHITE,
                [0.9, 0.82, 0.2, 0.0],
                [0.9, 0.82, 0.2, 0.0],
            );
        }
    }

    // Ferris wheel with individual coloured gondolas.
    let wheel = Vec3::new(cx + 8.0, SIDEWALK_H + 13.0, cz + 9.0);
    for i in 0..24 {
        let a = i as f32 / 24.0 * std::f32::consts::TAU;
        let rim = wheel + Vec3::new(a.cos() * 12.0, a.sin() * 12.0, 0.0);
        ctx.chunks[c].cylinder(
            rim,
            0.12,
            2.2,
            6,
            A::TEX_METAL,
            A::TEX_WHITE,
            [0.98, 0.3, 0.24, 0.0],
            [0.98, 0.3, 0.24, 0.0],
        );
        let mut spoke = MeshBuilder::new();
        spoke.box3(
            Vec3::ZERO,
            Vec3::new(0.09, 24.0, 0.09),
            A::TEX_METAL,
            1.0,
            [0.96, 0.76, 0.18, 0.0],
        );
        ctx.chunks[c].append_transformed(
            &spoke,
            Mat4::from_translation(wheel) * Mat4::from_rotation_z(a),
        );
    }
    for x in [-9.0, 9.0] {
        let mut support = MeshBuilder::new();
        support.box3(
            Vec3::ZERO,
            Vec3::new(0.4, 14.0, 0.4),
            A::TEX_METAL,
            1.0,
            [0.2, 0.55, 0.82, 0.0],
        );
        ctx.chunks[c].append_transformed(
            &support,
            Mat4::from_translation(wheel + Vec3::new(x, -6.0, 0.0))
                * Mat4::from_rotation_z(if x < 0.0 { -0.5 } else { 0.5 }),
        );
    }
    for i in 0..12 {
        let a = i as f32 / 12.0 * std::f32::consts::TAU;
        let p = wheel + Vec3::new(a.cos() * 11.3, a.sin() * 11.3 - 1.0, 0.0);
        let color = match i % 4 {
            0 => [0.98, 0.2, 0.3, 0.0],
            1 => [0.2, 0.72, 0.98, 0.0],
            2 => [1.0, 0.72, 0.12, 0.0],
            _ => [0.66, 0.28, 0.92, 0.0],
        };
        ctx.chunks[c].box3(p, Vec3::new(1.7, 1.2, 1.5), A::TEX_WHITE, 1.0, color);
        ctx.chunks[c].box3(
            p + Vec3::Y * 0.72,
            Vec3::new(1.9, 0.18, 1.7),
            A::TEX_WHITE,
            1.0,
            [0.94, 0.94, 0.82, 0.0],
        );
    }

    // Carousel: striped canopy, brass poles and bright horses.
    let carousel = Vec3::new(cx - 15.0, SIDEWALK_H, cz + 12.0);
    ctx.chunks[c].cylinder(
        carousel + Vec3::Y * 0.22,
        5.2,
        0.44,
        24,
        A::TEX_WHITE,
        A::TEX_WHITE,
        [0.9, 0.18, 0.42, 0.0],
        [0.9, 0.18, 0.42, 0.0],
    );
    for (radius, y, color) in [
        (5.0, 3.3, [0.98, 0.32, 0.56, 0.0]),
        (4.1, 4.0, [0.96, 0.84, 0.24, 0.0]),
        (2.7, 4.65, [0.24, 0.68, 0.94, 0.0]),
        (0.7, 5.1, [0.94, 0.94, 0.84, 0.0]),
    ] {
        ctx.chunks[c].cylinder(
            carousel + Vec3::Y * y,
            radius,
            0.8,
            20,
            A::TEX_WHITE,
            A::TEX_WHITE,
            color,
            color,
        );
    }
    for i in 0..10 {
        let a = i as f32 / 10.0 * std::f32::consts::TAU;
        let p = carousel + Vec3::new(a.cos() * 3.6, 0.0, a.sin() * 3.6);
        ctx.chunks[c].cylinder(
            p + Vec3::Y * 2.2,
            0.055,
            4.4,
            6,
            A::TEX_METAL,
            A::TEX_WHITE,
            [0.92, 0.72, 0.24, 0.0],
            [0.92, 0.72, 0.24, 0.0],
        );
        ctx.chunks[c].box3(
            p + Vec3::Y * 1.35,
            Vec3::new(1.2, 0.55, 0.5),
            A::TEX_WHITE,
            1.0,
            if i % 2 == 0 {
                [0.92, 0.88, 0.8, 0.0]
            } else {
                [0.42, 0.24, 0.16, 0.0]
            },
        );
    }

    // Compact roller coaster with twin rails, supports and a bright train.
    let points = [
        Vec3::new(cx - 20.0, 1.2, cz - 20.0),
        Vec3::new(cx - 7.0, 6.5, cz - 20.0),
        Vec3::new(cx + 5.0, 9.0, cz - 17.0),
        Vec3::new(cx + 18.0, 4.0, cz - 9.0),
        Vec3::new(cx + 13.0, 1.2, cz + 1.0),
        Vec3::new(cx + 2.0, 5.5, cz + 3.0),
        Vec3::new(cx - 8.0, 1.2, cz + 1.0),
        Vec3::new(cx - 20.0, 1.2, cz - 20.0),
    ];
    for pair in points.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let delta = b - a;
        let length = delta.length();
        let yaw = delta.x.atan2(delta.z);
        let slope = (-delta.y / length).atan2(1.0);
        let matrix = Mat4::from_translation((a + b) * 0.5)
            * Mat4::from_rotation_y(yaw)
            * Mat4::from_rotation_x(slope);
        for side in [-0.42f32, 0.42] {
            let mut rail = MeshBuilder::new();
            rail.box3(
                Vec3::new(side, 0.0, 0.0),
                Vec3::new(0.12, 0.14, length + 0.2),
                A::TEX_METAL,
                1.0,
                if side < 0.0 {
                    [1.0, 0.26, 0.18, 0.0]
                } else {
                    [1.0, 0.76, 0.12, 0.0]
                },
            );
            ctx.chunks[c].append_transformed(&rail, matrix);
        }
        let support_x = b.x;
        let support_z = b.z;
        ctx.chunks[c].box3(
            Vec3::new(support_x, b.y * 0.5, support_z),
            Vec3::new(0.18, b.y, 0.18),
            A::TEX_METAL,
            1.0,
            [0.24, 0.5, 0.72, 0.0],
        );
    }
    for i in 0..3 {
        ctx.chunks[c].box3(
            Vec3::new(cx + 2.0 - i as f32 * 2.2, 1.75, cz + 3.0),
            Vec3::new(1.8, 0.9, 1.2),
            A::TEX_WHITE,
            1.0,
            [0.98, 0.36, 0.14, 0.0],
        );
    }

    // Kiosks, benches, fountain and balloon clusters.
    for (i, (x, z)) in [
        (cx - 22.0, cz - 5.0),
        (cx + 22.0, cz + 18.0),
        (cx + 2.0, cz - 23.0),
    ]
    .into_iter()
    .enumerate()
    {
        let color = match i {
            0 => [0.96, 0.24, 0.38, 0.0],
            1 => [0.18, 0.62, 0.94, 0.0],
            _ => [0.96, 0.68, 0.12, 0.0],
        };
        ctx.chunks[c].box3(
            Vec3::new(x, 1.25, z),
            Vec3::new(4.0, 2.5, 3.0),
            A::TEX_CABIN,
            0.5,
            color,
        );
        ctx.chunks[c].box3(
            Vec3::new(x, 2.65, z),
            Vec3::new(4.6, 0.25, 3.6),
            A::TEX_WHITE,
            1.0,
            [0.94, 0.92, 0.7, 0.0],
        );
        ctx.chunks[c].box3(
            Vec3::new(x, 1.4, z + 1.53),
            Vec3::new(2.8, 0.9, 0.08),
            A::TEX_WHITE,
            1.0,
            [0.96, 0.9, 0.66, 0.0],
        );
    }
    for i in 0..4 {
        let a = i as f32 * 1.57 + 0.4;
        let p = Vec3::new(cx + a.cos() * 8.5, SIDEWALK_H + 0.1, cz + a.sin() * 8.5);
        ctx.chunks[c].box3(
            p + Vec3::Y * 0.28,
            Vec3::new(1.8, 0.08, 0.5),
            A::TEX_WHITE,
            1.0,
            [0.42, 0.24, 0.14, 0.0],
        );
        ctx.chunks[c].box3(
            p + Vec3::Y * 0.14,
            Vec3::new(0.12, 0.3, 0.12),
            A::TEX_METAL,
            1.0,
            [0.22, 0.48, 0.74, 0.0],
        );
    }
    ctx.chunks[c].cylinder(
        Vec3::new(cx, SIDEWALK_H + 0.3, cz),
        2.6,
        0.5,
        18,
        A::TEX_METAL,
        A::TEX_WINDOW2,
        [0.26, 0.62, 0.82, 0.0],
        [0.28, 0.68, 0.94, 0.0],
    );
    for i in 0..5 {
        let a = i as f32 * 1.3;
        ctx.chunks[c].blob(
            Vec3::new(
                cx - 22.0 + a.cos() * 2.0,
                4.2 + (i % 2) as f32,
                cz - 20.0 + a.sin() * 2.0,
            ),
            Vec3::splat(0.55),
            i as u32 + 91,
            A::TEX_WHITE,
            match i % 3 {
                0 => [0.96, 0.16, 0.32, 0.0],
                1 => [0.2, 0.62, 0.96, 0.0],
                _ => [0.96, 0.72, 0.12, 0.0],
            },
        );
    }
}

fn add_restaurant(ctx: &mut Ctx, cx: f32, cz: f32) {
    let c = chunk_index(cx, cz);
    let index = add_shop(ctx, cx, cz, 32.0, 26.0, 6.5, 17, "Ресторан «Уголёк»");
    add_world_sign(
        ctx,
        Vec3::new(cx, 4.4, cz + 13.2),
        0.0,
        16.0,
        1.2,
        [1.0, 0.34, 0.1, 1.0],
        "РЕСТОРАН «УГОЛЁК»",
    );
    ctx.chunks[c].box3(
        Vec3::new(cx, 3.0, cz + 14.2),
        Vec3::new(26.0, 0.18, 3.2),
        A::TEX_WHITE,
        1.0,
        [0.9, 0.16, 0.1, 0.0],
    );
    for x in [cx - 20.0, cx + 20.0] {
        for z in [cz + 15.0, cz + 21.0] {
            ctx.chunks[c].cylinder(
                Vec3::new(x, 0.75, z),
                1.15,
                0.12,
                14,
                A::TEX_CABIN,
                A::TEX_CABIN,
                [0.78, 0.52, 0.28, 0.0],
                [0.78, 0.52, 0.28, 0.0],
            );
            ctx.chunks[c].cylinder(
                Vec3::new(x, 0.4, z),
                0.1,
                0.8,
                6,
                A::TEX_METAL,
                A::TEX_WHITE,
                [0.24, 0.26, 0.28, 0.0],
                [0.24, 0.26, 0.28, 0.0],
            );
        }
    }
    ctx.npc_anchors.extend([
        Vec3::new(cx - 20.0, SIDEWALK_H, cz + 18.0),
        Vec3::new(cx + 20.0, SIDEWALK_H, cz + 18.0),
    ]);
    let _ = index;
}

fn add_car_dealership(ctx: &mut Ctx, cx: f32, cz: f32) {
    let c = chunk_index(cx, cz);
    ctx.chunks[c].box3(
        Vec3::new(cx, SIDEWALK_H + 0.04, cz),
        Vec3::new(56.0, 0.08, 56.0),
        A::TEX_ASPHALT,
        0.25,
        [0.38, 0.42, 0.48, 0.0],
    );
    add_shop(ctx, cx, cz - 15.0, 38.0, 20.0, 6.0, 18, "Автосалон «Пик»");
    ctx.chunks[c].box3(
        Vec3::new(cx, SIDEWALK_H + 3.2, cz - 4.8),
        Vec3::new(30.0, 4.5, 0.12),
        A::TEX_WINDOW2,
        0.4,
        [0.22, 0.68, 0.92, 0.0],
    );
    add_world_sign(
        ctx,
        Vec3::new(cx, 4.4, cz - 4.7),
        0.0,
        18.0,
        1.3,
        [0.12, 0.72, 1.0, 1.0],
        "АВТОСАЛОН «ПИК»",
    );
    for i in 0..6 {
        let x = cx - 20.0 + (i % 3) as f32 * 20.0;
        let z = cz + 4.0 + (i / 3) as f32 * 10.0;
        ctx.parked
            .push((Vec3::new(x, SIDEWALK_H, z), std::f32::consts::PI * 0.5));
        ctx.marks.ground_quad(
            Vec3::new(x - 2.4, SIDEWALK_H + 0.09, z),
            0.12,
            6.0,
            0.0,
            A::TEX_WHITE,
            [1.0, 1.0],
            [0.88, 0.86, 0.62, 0.0],
        );
    }
    ctx.npc_anchors.extend([
        Vec3::new(cx - 12.0, SIDEWALK_H, cz + 12.0),
        Vec3::new(cx + 12.0, SIDEWALK_H, cz + 12.0),
    ]);
}

fn add_nuclear_site(ctx: &mut Ctx, cx: f32, cz: f32) {
    let c = chunk_index(cx, cz);
    ctx.chunks[c].box3(
        Vec3::new(cx, SIDEWALK_H + 0.03, cz),
        Vec3::new(56.0, 0.06, 56.0),
        A::TEX_ASPHALT,
        0.2,
        [0.36, 0.4, 0.3, 0.0],
    );
    add_shop(
        ctx,
        cx + 12.0,
        cz + 12.0,
        24.0,
        20.0,
        6.0,
        19,
        "Секретная ядерная площадка",
    );
    for x in [cx - 14.0, cx + 2.0] {
        ctx.chunks[c].cylinder(
            Vec3::new(x, 6.0, cz - 10.0),
            3.2,
            12.0,
            20,
            A::TEX_SIDEWALK,
            A::TEX_SIDEWALK,
            [0.62, 0.66, 0.58, 0.0],
            [0.7, 0.72, 0.62, 0.0],
        );
        ctx.chunks[c].cylinder(
            Vec3::new(x, 12.2, cz - 10.0),
            2.4,
            0.5,
            20,
            A::TEX_METAL,
            A::TEX_METAL,
            [0.28, 0.32, 0.3, 0.0],
            [0.28, 0.32, 0.3, 0.0],
        );
        for i in 0..8 {
            let a = i as f32 / 8.0 * std::f32::consts::TAU;
            ctx.chunks[c].box3(
                Vec3::new(x + a.cos() * 4.3, 0.55, cz - 10.0 + a.sin() * 4.3),
                Vec3::new(0.18, 1.1, 0.18),
                A::TEX_METAL,
                1.0,
                [0.82, 0.68, 0.16, 0.0],
            );
        }
    }
    add_world_sign(
        ctx,
        Vec3::new(cx + 12.0, 4.3, cz + 22.2),
        0.0,
        14.0,
        1.0,
        [0.76, 0.9, 0.12, 1.0],
        "ЯДЕРНЫЙ ОБЪЕКТ · СЕКРЕТНО",
    );
    ctx.npc_anchors
        .push(Vec3::new(cx + 12.0, SIDEWALK_H, cz + 25.0));
    for i in 0..8 {
        let a = i as f32 * 2.399;
        add_tree(
            ctx,
            Vec3::new(cx + a.cos() * 34.0, 0.0, cz + a.sin() * 34.0),
        );
    }
}

fn add_tree(ctx: &mut Ctx, p: Vec3) {
    let c = chunk_index(p.x, p.z);
    let h = ctx.rng.range(2.4, 3.6);
    ctx.chunks[c].cylinder(
        p + Vec3::Y * (h * 0.5),
        0.2,
        h,
        6,
        A::TEX_METAL,
        A::TEX_WHITE,
        [0.28, 0.2, 0.14, 0.0],
        [0.28, 0.2, 0.14, 0.0],
    );
    let r = ctx.rng.range(1.9, 2.9);
    let tint = [
        ctx.rng.range(0.75, 1.1),
        ctx.rng.range(0.85, 1.15),
        ctx.rng.range(0.7, 0.95),
        0.0,
    ];
    ctx.chunks[c].blob(
        p + Vec3::Y * (h + r * 0.55),
        Vec3::new(r, r * 0.95, r),
        ctx.rng.next(),
        A::TEX_FOLIAGE,
        tint,
    );
    ctx.trees.push(p);
}

fn build_skyline(ctx: &mut Ctx) {
    // decorative far towers silhouettes on the horizon
    let mut rng = Rng::new(0xbeef);
    for i in 0..44 {
        let a = i as f32 / 44.0 * std::f32::consts::TAU;
        let rad = rng.range(430.0, 620.0);
        let x = a.cos() * rad;
        let z = a.sin() * rad;
        let w = rng.range(20.0, 46.0);
        let d = rng.range(20.0, 46.0);
        let h = rng.range(25.0, 90.0);
        let tint = [0.42, 0.44, 0.52, 0.0];
        ctx.ground.box3_uv(
            Vec3::new(x, h * 0.5, z),
            Vec3::new(w, h, d),
            A::TEX_TOWER,
            [1.0 / 16.0, 1.0 / 14.0, 1.0 / 16.0],
            tint,
        );
    }
    // two big billboards in town
    let spots = [
        (block_center(2) + 26.0, block_center(4) + 26.0, 0.0),
        (
            block_center(5) - 26.0,
            block_center(2) + 26.0,
            std::f32::consts::PI,
        ),
    ];
    for (i, (x, z, yaw)) in spots.iter().enumerate() {
        let c = chunk_index(*x, *z);
        let rot =
            Mat4::from_translation(Vec3::new(*x, SIDEWALK_H, *z)) * Mat4::from_rotation_y(*yaw);
        let mut frame = MeshBuilder::new();
        frame.box3(
            Vec3::new(0.0, 3.4, 0.0),
            Vec3::new(6.4, 4.2, 0.25),
            A::TEX_METAL,
            1.0,
            [0.2, 0.22, 0.26, 0.0],
        );
        for ox in [-2.6f32, 2.6] {
            frame.box3(
                Vec3::new(ox, 1.3, -0.2),
                Vec3::new(0.22, 2.6, 0.22),
                A::TEX_METAL,
                1.0,
                [0.2, 0.2, 0.22, 0.0],
            );
        }
        // poster face (photo)
        let tex = if i == 0 { A::TEX_SPORTS } else { A::TEX_SUV };
        frame.quad(
            Vec3::new(-2.95, 1.55, 0.14),
            Vec3::new(2.95, 1.55, 0.14),
            Vec3::new(2.95, 5.25, 0.14),
            Vec3::new(-2.95, 5.25, 0.14),
            Vec3::Z,
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            [1.25, 1.25, 1.25, 0.0],
            tex,
        );
        ctx.chunks[c].append_transformed(&frame, rot);
        ctx.trees.push(Vec3::new(*x + 1.0, SIDEWALK_H, *z + 1.0));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn test_world() -> World {
        World {
            buildings: vec![Building {
                bb: Aabb {
                    min: Vec2::new(0.0, 0.0),
                    max: Vec2::new(2.0, 2.0),
                    height: 3.0,
                },
                kind: 2,
                lit: false,
                door: Vec2::new(1.0, 2.0),
                place_name: "test",
            }],
            grid: HashMap::new(),
            blocks: Vec::new(),
            map: Vec::new(),
            map_dim: 1,
            map_extent: 1.0,
            lamps: Vec::new(),
            trees: Vec::new(),
            parked: Vec::new(),
            mission_points: Vec::new(),
            micro_spots: Vec::new(),
            npc_anchors: Vec::new(),
            water: Vec::new(),
            ramps: Vec::new(),
            signals: Vec::new(),
            barriers: Vec::new(),
            danger_zone: default_danger_zone(),
            destroyed: HashSet::new(),
            rubble: Vec::new(),
            rubble_mesh: None,
            signs: Vec::new(),
            home: Vec3::ZERO,
            home_building: None,
            hospital: Vec3::ZERO,
            police_station: Vec3::ZERO,
            garage: Vec3::ZERO,
            start: Vec3::ZERO,
            chunks: Vec::new(),
            identity_items: Vec::new(),
        }
    }

    #[test]
    fn solid_raycast_respects_building_height() {
        let world = test_world();
        assert_eq!(
            world.raycast(Vec3::new(-5.0, 5.0, 1.0), Vec3::X, 10.0),
            Some(5.0)
        );
        assert_eq!(
            world.raycast_solid(Vec3::new(-5.0, 5.0, 1.0), Vec3::X, 10.0),
            None
        );
        assert_eq!(
            world.raycast_solid(Vec3::new(-5.0, 1.0, 1.0), Vec3::X, 10.0),
            Some(5.0)
        );
        assert_eq!(
            world.raycast_solid(Vec3::new(1.0, 6.0, 1.0), Vec3::NEG_Y, 10.0),
            Some(3.0)
        );
    }

    #[test]
    fn sight_is_blocked_at_eye_height_but_not_above_roof() {
        let world = test_world();
        assert!(world.seg_blocked(Vec3::new(-5.0, 1.0, 1.0), Vec3::new(5.0, 1.0, 1.0)));
        assert!(!world.seg_blocked(Vec3::new(-5.0, 5.0, 1.0), Vec3::new(5.0, 5.0, 1.0)));
    }

    #[test]
    fn swept_circle_does_not_tunnel_through_walls_or_doors() {
        let mut world = test_world();
        let mut p = Vec3::new(-5.0, 0.0, 1.0);
        assert!(world
            .move_circle(&mut p, Vec3::new(30.0, 0.0, 0.0), 0.5)
            .is_some());
        assert!(p.x < 0.0 && p.x > -1.0, "circle crossed the wall: {p:?}");

        let mut door = Vec3::new(1.0, 0.0, -5.0);
        assert!(world
            .move_circle(&mut door, Vec3::new(0.0, 0.0, 30.0), 0.5)
            .is_some());
        assert!(door.z < 0.0, "door bypass still allows crossing: {door:?}");

        let mut compatibility = Vec3::new(1.0, 0.0, 1.6);
        assert!(world.collide_circle(&mut compatibility, 0.5).is_some());
        assert!(compatibility.z >= 2.0);
    }

    #[test]
    fn swept_collision_respects_height() {
        let mut world = test_world();
        let mut above = Vec3::new(-5.0, 5.0, 1.0);
        assert!(world
            .move_circle(&mut above, Vec3::new(20.0, 0.0, 0.0), 0.5)
            .is_none());
        assert_eq!(above, Vec3::new(15.0, 5.0, 1.0));
        let mut landing = Vec3::new(-5.0, 1.0, 1.0);
        world.move_circle(&mut landing, Vec3::new(20.0, -1.0, 0.0), 0.5);
        assert!(landing.x < 0.0, "landing position was {landing:?}");
    }

    #[test]
    fn vehicle_box_uses_its_width_and_ignores_destroyed_buildings() {
        let mut world = test_world();
        let mut p = Vec3::new(0.0, 0.0, 1.0);
        assert!(world.collide_vehicle(&mut p, 0.0, 1.8, 0.8).is_some());
        assert!(p.x < 0.0 && p.x > -1.0);
        world.destroy_buildings(Vec2::new(1.0, 1.0), 1.0);
        let mut through = Vec3::new(-5.0, 0.0, 1.0);
        assert!(world.collide_vehicle(&mut through, 0.0, 1.8, 0.8).is_none());
    }

    #[test]
    fn water_ramp_and_signal_queries_are_height_aware() {
        let mut world = test_world();
        world.water.push(WaterZone {
            kind: WaterKind::Pool,
            bb: Aabb {
                min: Vec2::new(10.0, 10.0),
                max: Vec2::new(20.0, 20.0),
                height: 0.2,
            },
            surface: 0.2,
            depth: 2.5,
        });
        assert_eq!(world.water_at(Vec2::new(15.0, 15.0)), Some(WaterKind::Pool));
        assert!(world.in_water(Vec3::new(15.0, 0.0, 15.0)));
        assert!(!world.in_water(Vec3::new(15.0, 0.5, 15.0)));
        assert!((world.ground_height(15.0, 15.0) + 2.3).abs() < 1e-4);

        world.ramps.push(Ramp {
            pos: Vec2::new(30.0, 30.0),
            yaw: 0.0,
            length: 8.0,
            width: 4.0,
            height: 2.0,
        });
        assert_eq!(
            world.ramp_at(Vec2::new(30.0, 30.0)).map(|r| r.height),
            Some(2.0)
        );
        assert_eq!(world.ramp_height(Vec2::new(30.0, 34.0)), Some(2.0));
        assert_eq!(world.ramp_height(Vec2::new(30.0, 26.0)), Some(0.0));

        world.signals.push(TrafficSignal {
            pos: Vec2::ZERO,
            yaw: 0.0,
            offset: 0.0,
        });
        assert_eq!(
            world.traffic_signal(Vec2::new(0.0, 5.0), 1.0),
            Some(SignalState::Stop)
        );
        assert_eq!(
            world.traffic_signal(Vec2::new(0.0, 5.0), 8.0),
            Some(SignalState::Go)
        );
    }

    #[test]
    fn danger_zone_has_solid_barriers_but_a_passage() {
        let mut world = test_world();
        assert!(world.in_danger_zone(world.danger_zone.center()));
        assert!(!world.in_danger_zone(world.danger_zone.min - Vec2::ONE));
        world.barriers.push(Aabb {
            min: Vec2::new(-4.0, 0.0),
            max: Vec2::new(4.0, 1.0),
            height: 2.0,
        });
        let mut p = Vec3::new(0.0, 0.0, -4.0);
        assert!(world
            .move_circle(&mut p, Vec3::new(0.0, 0.0, 20.0), 0.5)
            .is_some());
        assert!(p.z < 0.0);
        let mut passage = Vec3::new(10.0, 0.0, -4.0);
        assert!(world
            .move_circle(&mut passage, Vec3::new(0.0, 0.0, 8.0), 0.5)
            .is_none());
    }

    #[test]
    fn destruction_is_idempotent_and_disables_collision_and_raycasts() {
        let mut world = test_world();
        world.home_building = Some(0);
        assert_eq!(world.home_door(), Vec3::new(1.0, 0.0, 2.0));
        assert_eq!(
            world.raycast(Vec3::new(-5.0, 1.0, 1.0), Vec3::X, 10.0),
            Some(5.0)
        );
        let exploded = world.destroy_buildings(Vec2::new(1.0, 1.0), 2.0);
        assert_eq!(exploded.len(), 1);
        assert!(world.building_is_destroyed(0));
        assert_eq!(world.rubble.len(), 1);
        assert!(world.destroy_buildings(Vec2::new(1.0, 1.0), 2.0).is_empty());
        assert_eq!(
            world.raycast(Vec3::new(-5.0, 1.0, 1.0), Vec3::X, 10.0),
            None
        );
        assert_eq!(
            world.raycast_solid(Vec3::new(-5.0, 1.0, 1.0), Vec3::X, 10.0),
            None
        );
    }
}
