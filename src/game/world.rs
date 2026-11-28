// Procedural city with distinct districts, enterable buildings, landmarks and a baked map.

use std::collections::HashMap;

use glam::{Mat4, Vec2, Vec3};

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

#[derive(Clone, Copy)]
pub struct Aabb {
    pub min: Vec2,
    pub max: Vec2,
    pub height: f32,
}

impl Aabb {
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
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
        self.buildings.get(index).map(|building| building.center()).unwrap_or(self.start.truncate())
    }

    pub fn door_position(&self, index: usize) -> Vec2 {
        self.buildings.get(index).map(|building| building.door).unwrap_or(self.start.truncate())
    }

    pub fn building_at(&self, p: Vec2) -> Option<usize> {
        self.buildings.iter().position(|building| building.contains_xz(p))
    }

    pub fn district_name(&self, p: Vec2) -> &'static str {
        let gx = ((p.x + HALF) / PITCH).floor() as i32;
        let gz = ((p.y + HALF) / PITCH).floor() as i32;
        if gx <= 1 && gz <= 1 { "Лес и заброшенные дома" }
        else if gx <= 1 || gz >= 9 { "Промышленный район" }
        else if gx >= 9 || gz <= 1 { "Северный лес" }
        else if gx <= 4 && gz <= 4 { "Старый город" }
        else if gx >= 6 && gz <= 5 { "Парковый район" }
        else if gx >= 6 && gz >= 6 { "Южный спальный" }
        else { "Центр" }
    }

    pub fn ground_height(&self, x: f32, z: f32) -> f32 {
        for b in &self.blocks {
            if (x - b.cx).abs() <= BLOCK_W * 0.5 && (z - b.cz).abs() <= BLOCK_W * 0.5 {
                return SIDEWALK_H;
            }
        }
        0.0
    }

    pub fn clamp_point(&self, p: &mut Vec3) {
        let lim = HALF + 30.0;
        p.x = p.x.clamp(-lim, lim);
        p.z = p.z.clamp(-lim, lim);
    }

    fn grid_cell(p: Vec2) -> (i32, i32) {
        ((p.x / 24.0).floor() as i32, (p.y / 24.0).floor() as i32)
    }

    pub fn colliders_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = &Building> {
        let mut keys = Vec::with_capacity(9);
        let (cx, cz) = Self::grid_cell(p);
        for dx in -1..=1 {
            for dz in -1..=1 {
                keys.push((cx + dx, cz + dz));
            }
        }
        let _ = r;
        self.grid.iter().filter(move |(k, _)| keys.contains(k)).flat_map(|(_, v)| v.iter()).map(|i| &self.buildings[*i as usize])
    }

    /// Push a circle out of building footprints.
    pub fn collide_circle(&self, p: &mut Vec3, r: f32) -> Option<Vec2> {
        let mut normal = None;
        let pc = Vec2::new(p.x, p.z);
        let nearby: Vec<&Building> = self.colliders_near(pc, r + 2.0).collect();
        for bb in nearby {
            let pc_now = Vec2::new(p.x, p.z);
            if bb.kind >= 2
                && r <= 0.8
                && (pc_now.x - bb.door.x).abs() < 1.25
                && (pc_now.y - bb.door.y).abs() < 0.9
            {
                continue;
            }
            let bounds = bb.bb;
            let closest = Vec2::new(pc_now.x.clamp(bounds.min.x, bounds.max.x), pc_now.y.clamp(bounds.min.y, bounds.max.y));
            let d = pc_now - closest;
            let dist2 = d.length_squared();
            if dist2 < r * r {
                let dist = dist2.sqrt();
                let push = if dist > 1e-4 { d / dist * (r - dist) } else {
                    // inside: push out along the smallest axis
                    let dx = (bounds.max.x + r - pc.x).min(pc.x - bounds.min.x + r);
                    let dz = (bounds.max.y + r - pc.y).min(pc.y - bounds.min.y + r);
                    if dx < dz {
                        Vec2::new(if pc.x < (bounds.min.x + bounds.max.x) * 0.5 { -dx } else { dx }, 0.0)
                    } else {
                        Vec2::new(0.0, if pc.y < (bounds.min.y + bounds.max.y) * 0.5 { -dz } else { dz })
                    }
                };
                p.x += push.x;
                p.z += push.y;
                normal = Some(push.normalize_or_zero());
            }
        }
        normal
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

    /// Ray vs all building footprints (2D slab test), returns nearest distance.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        let o = Vec2::new(origin.x, origin.z);
        let d = Vec2::new(dir.x, dir.z);
        for b in &self.buildings {
            let bb = b.bb;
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
            if t1 >= t0 && t0 >= 0.0 && t0 < max_t {
                if best.map(|b| t0 < b).unwrap_or(true) {
                    best = Some(t0);
                }
            }
        }
        best
    }

    /// Ray vs building volumes with height limit (bullets).
    pub fn raycast_solid(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        let o = Vec2::new(origin.x, origin.z);
        let d = Vec2::new(dir.x, dir.z);
        for b in &self.buildings {
            let bb = b.bb;
            let h = bb.height.max(1.0);
            // 3d slab test (x, z, y)
            let mut t0: f32 = -1e9;
            let mut t1: f32 = 1e9;
            for (oo, dd, mn, mx) in [
                (o.x, d.x, bb.min.x, bb.max.x),
                (o.y, d.y, bb.min.y, bb.max.y),
                (origin.y, dir.y, 0.0, h),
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
            if distance < radius { return candidate; }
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
const MAP_EXTENT: f32 = HALF + 48.0;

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
    map: Vec<u8>,
    _assets: &'a A::Assets,
}

const SIDEWALK: [f32; 4] = [1.0, 1.0, 1.0, 0.0];

pub fn build(r: &mut Renderer, device: &wgpu::Device, assets: &A::Assets) -> World {
    let mut ctx = Ctx {
        rng: Rng::new(0x5eed_1337),
        chunks: (0..(CHUNK_SIDE * CHUNK_SIDE)).map(|_| MeshBuilder::new()).collect(),
        ground: MeshBuilder::new(),
        marks: MeshBuilder::new(),
        buildings: Vec::new(),
        lamps: Vec::new(),
        trees: Vec::new(),
        parked: Vec::new(),
        blocks: Vec::new(),
        mission_points: Vec::new(),
        micro_spots: Vec::new(),
        map: vec![0; (MAP_DIM * MAP_DIM * 4) as usize],
        _assets: assets,
    };

    // base map fill: asphalt
    for p in ctx.map.chunks_exact_mut(4) {
        p.copy_from_slice(&[36, 39, 44, 255]);
    }

    build_streets(&mut ctx);

    for k in 0..N {
        for l in 0..N {
            build_block(&mut ctx, k, l);
        }
    }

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
        ctx.micro_spots.push(Vec3::new(cx + a.sin() * 27.0, SIDEWALK_H + 0.1, cz + a.cos() * 27.0));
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

    let mut grid: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
    for (i, b) in ctx.buildings.iter().enumerate() {
        let c = Vec2::new((b.bb.min.x + b.bb.max.x) * 0.5, (b.bb.min.y + b.bb.max.y) * 0.5);
        let (cx, cz) = World::grid_cell(c);
        for dx in -1..=1 {
            for dz in -1..=1 {
                grid.entry((cx + dx, cz + dz)).or_default().push(i as u32);
            }
        }
    }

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
        hospital: Vec3::new(block_center(1), SIDEWALK_H, block_center(3) + 16.0),
        police_station: Vec3::new(block_center(3), SIDEWALK_H, block_center(1) + 16.0),
        garage: Vec3::new(block_center(4) + 18.0, SIDEWALK_H, block_center(2) - 9.0),
        start: Vec3::new(road_center(3), 0.0, road_center(3) + 40.0),
        chunks: chunk_ids,
        identity_items,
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
    ctx.ground.ground_quad(Vec3::new(0.0, 0.0, 0.0), ext, ext, 0.0, A::TEX_ASPHALT, [ext / 8.0, ext / 8.0], [0.33, 0.34, 0.37, 0.0]);

    // lane markings
    let mark_col = [0.75, 0.73, 0.62, 0.0];
    for i in 0..=N {
        let c = road_center(i);
        for k in 0..N {
            let a = road_center(k) + ROAD_W * 0.5 + 2.0;
            let b = road_center(k + 1) - ROAD_W * 0.5 - 2.0;
            // center double line (solid)
            ctx.marks.ground_quad(Vec3::new(c - 0.16, 0.02, (a + b) * 0.5), 0.12, b - a, 0.0, A::TEX_WHITE, [1.0, 1.0], [0.8, 0.62, 0.25, 0.0]);
            ctx.marks.ground_quad(Vec3::new(c + 0.16, 0.02, (a + b) * 0.5), 0.12, b - a, 0.0, A::TEX_WHITE, [1.0, 1.0], [0.8, 0.62, 0.25, 0.0]);
            // lane dashes
            let mut t = a + 1.0;
            while t + 3.0 < b {
                for off in [-4.0f32, 4.0] {
                    ctx.marks.ground_quad(Vec3::new(c + off, 0.02, t + 1.5), 0.12, 3.0, 0.0, A::TEX_WHITE, [1.0, 1.0], mark_col);
                    ctx.marks.ground_quad(Vec3::new(t + 1.5, 0.02, c + off), 3.0, 0.12, 0.0, A::TEX_WHITE, [1.0, 1.0], mark_col);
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
                let (px, pz) = if nx != 0.0 { (cx + nx * (ROAD_W * 0.5 - 2.2), cz) } else { (cx, cz + nz * (ROAD_W * 0.5 - 2.2)) };
                for s in 0..6 {
                    let off = -3.75 + s as f32 * 1.5;
                    if nx != 0.0 {
                        ctx.marks.ground_quad(Vec3::new(px, 0.02, pz + off), 2.6, 0.7, 0.0, A::TEX_WHITE, [1.0, 1.0], [0.8, 0.8, 0.72, 0.0]);
                    } else {
                        ctx.marks.ground_quad(Vec3::new(px + off, 0.02, pz), 0.7, 2.6, 0.0, A::TEX_WHITE, [1.0, 1.0], [0.8, 0.8, 0.72, 0.0]);
                    }
                }
            }
        }
    }
}

fn sidewalk_slab(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32) {
    let c = chunk_index(x, z);
    ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H * 0.5, z), Vec3::new(w, SIDEWALK_H, d), A::TEX_SIDEWALK, 0.5, SIDEWALK);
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
        _ if k <= 1 || l >= 10 => 6,
        _ if k >= 10 || l <= 1 => 5,
        _ => {
            let roll = ctx.rng.f();
            if roll < 0.34 { 0 } else if roll < 0.66 { 1 } else if roll < 0.84 { 2 } else if roll < 0.94 { 3 } else { 4 }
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
        12 | 13 | 14 | 15 | 16 => [74, 78, 86, 255],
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
        ctx.chunks[c].box3(Vec3::new(cx + ox, SIDEWALK_H * 0.5 + 0.01, cz + oz), Vec3::new(w, SIDEWALK_H + 0.02, d), A::TEX_SIDEWALK, 0.6, curb);
    }

    match style {
        5 | 6 | 9 => {
            let c = chunk_index(cx, cz);
            ctx.chunks[c].box3(Vec3::new(cx, SIDEWALK_H + 0.03, cz), Vec3::new(BLOCK_W - 6.0, 0.06, BLOCK_W - 6.0), A::TEX_GRASS, 0.16, [0.78, 0.96, 0.74, 0.0]);
            let count = if style == 9 { 18 } else { 28 };
            for i in 0..count {
                let a = i as f32 * 2.399;
                let radius = 4.0 + ((i * 7) % 25) as f32;
                add_tree(ctx, Vec3::new(cx + a.cos() * radius, SIDEWALK_H, cz + a.sin() * radius));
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
            ctx.chunks[c].box3(Vec3::new(cx, SIDEWALK_H + 0.03, cz), Vec3::new(BLOCK_W - 8.0, 0.06, BLOCK_W - 8.0), A::TEX_SIDEWALK, 0.35, [0.82, 0.8, 0.72, 0.0]);
            ctx.chunks[c].box3(Vec3::new(cx, SIDEWALK_H + 0.08, cz + 2.0), Vec3::new(38.0, 0.1, 32.0), A::TEX_WINDOW2, 0.12, [0.12, 0.58, 0.78, 0.0]);
            for x in [-12.0, 0.0, 12.0] {
                ctx.chunks[c].box3(Vec3::new(cx + x, SIDEWALK_H + 0.17, cz + 2.0), Vec3::new(0.12, 0.05, 28.0), A::TEX_WHITE, 1.0, [0.86, 0.94, 0.95, 0.0]);
            }
            for z in [-8.0, 2.0, 12.0] {
                ctx.chunks[c].box3(Vec3::new(cx, SIDEWALK_H + 0.17, cz + z), Vec3::new(34.0, 0.05, 0.12), A::TEX_WHITE, 1.0, [0.86, 0.94, 0.95, 0.0]);
            }
            for i in 0..6 {
                let p = Vec3::new(cx - 17.0 + i as f32 * 6.8, SIDEWALK_H + 0.25, cz - 19.0);
                ctx.chunks[c].box3(p + Vec3::Y * 0.35, Vec3::new(0.12, 0.7, 2.2), A::TEX_WHITE, 1.0, [0.92, 0.92, 0.86, 0.0]);
                ctx.chunks[c].box3(p + Vec3::Y * 0.72, Vec3::new(2.0, 0.1, 2.2), A::TEX_WHITE, 1.0, [0.18, 0.35, 0.62, 0.0]);
            }
            add_shop(ctx, cx, cz - 20.0, 24.0, 10.0, 3.4, 13, "Касса бассейна");
        }
        8 => {
            let c = chunk_index(cx, cz);
            let wheel = Vec3::new(cx, SIDEWALK_H + 13.0, cz + 7.0);
            for i in 0..24 {
                let a = i as f32 / 24.0 * std::f32::consts::TAU;
                let rim = wheel + Vec3::new(a.cos() * 12.0, a.sin() * 12.0, 0.0);
                ctx.chunks[c].cylinder(rim, 0.12, 2.2, 6, A::TEX_METAL, A::TEX_WHITE, [0.85, 0.2, 0.28, 0.0], [0.85, 0.2, 0.28, 0.0]);
                let mut spoke = MeshBuilder::new();
                spoke.box3(Vec3::ZERO, Vec3::new(0.09, 24.0, 0.09), A::TEX_METAL, 1.0, [0.76, 0.78, 0.82, 0.0]);
                ctx.chunks[c].append_transformed(&spoke, Mat4::from_translation(wheel) * Mat4::from_rotation_z(a));
            }
            for x in [-9.0, 9.0] {
                let mut support = MeshBuilder::new();
                support.box3(Vec3::ZERO, Vec3::new(0.4, 14.0, 0.4), A::TEX_METAL, 1.0, [0.34, 0.36, 0.4, 0.0]);
                ctx.chunks[c].append_transformed(&support, Mat4::from_translation(wheel + Vec3::new(x, -6.0, 0.0)) * Mat4::from_rotation_z(if x < 0.0 { -0.5 } else { 0.5 }));
            }
            add_shop(ctx, cx - 17.0, cz - 16.0, 20.0, 14.0, 4.0, 14, "Билетная касса");
            for i in 0..5 {
                let x = cx + 12.0 + (i % 2) as f32 * 10.0;
                let z = cz - 22.0 + i as f32 * 9.0;
                ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + 0.75, z), Vec3::new(6.0, 1.5, 6.0), A::TEX_WHITE, 1.0, [0.72 + i as f32 * 0.04, 0.38, 0.48, 0.0]);
                ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + 1.58, z), Vec3::new(6.6, 0.16, 6.6), A::TEX_WHITE, 1.0, [0.9, 0.75, 0.25, 0.0]);
            }
        }
        10 | 11 | 12 | 13 | 14 => {
            let (kind, name) = match style {
                10 => (8, "Модный дом «Неон»"),
                11 => (9, "Продукты 24"),
                12 => (7, "Амуниция"),
                13 => (6, "Больница"),
                _ => (15, "Полиция"),
            };
            add_shop(ctx, cx, cz, 28.0, 24.0, if style == 12 { 7.0 } else { 6.0 }, kind, name);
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
                let h = if modern { ctx.rng.range(7.5, 10.5) } else { ctx.rng.range(4.6, 6.4) };
                add_house(ctx, cx + ox, cz + oz, w, d, h, modern);
            }
            // garden trees
            for _ in 0..3 {
                let t = Vec3::new(cx + ctx.rng.range(-26.0, 26.0), SIDEWALK_H, cz + ctx.rng.range(-26.0, 26.0));
                add_tree(ctx, t);
            }
        }
        3 => {
            // park
            let c = chunk_index(cx, cz);
            ctx.chunks[c].box3(Vec3::new(cx, SIDEWALK_H + 0.05, cz), Vec3::new(BLOCK_W - 8.0, 0.1, BLOCK_W - 8.0), A::TEX_GRASS, 0.16, [0.9, 1.0, 0.85, 0.0]);
            for i in 0..9 {
                let a = i as f32 * 2.4;
                let rad = 8.0 + (i % 3) as f32 * 6.0;
                add_tree(ctx, Vec3::new(cx + a.cos() * rad, SIDEWALK_H + 0.1, cz + a.sin() * rad));
            }
            // benches + fountain
            for i in 0..4 {
                let a = i as f32 * 1.57 + 0.4;
                let p = Vec3::new(cx + a.cos() * 8.5, SIDEWALK_H + 0.1, cz + a.sin() * 8.5);
                ctx.chunks[c].box3(p + Vec3::Y * 0.28, Vec3::new(1.8, 0.08, 0.5), A::TEX_WHITE, 1.0, [0.32, 0.24, 0.16, 0.0]);
                ctx.chunks[c].box3(p + Vec3::Y * 0.14, Vec3::new(0.12, 0.3, 0.12), A::TEX_METAL, 1.0, [0.25, 0.25, 0.25, 0.0]);
            }
            ctx.chunks[c].cylinder(Vec3::new(cx, SIDEWALK_H + 0.3, cz), 2.6, 0.5, 18, A::TEX_METAL, A::TEX_WINDOW2, [0.55, 0.55, 0.6, 0.0], [0.3, 0.5, 0.7, 0.0]);
            if ctx.rng.chance(0.22) {
                add_secret(ctx, cx + 22.0, cz - 22.0);
            }
        }
        _ => {
            // parking lot
            let c = chunk_index(cx, cz);
            ctx.chunks[c].box3(Vec3::new(cx, SIDEWALK_H + 0.02, cz), Vec3::new(BLOCK_W - 9.0, 0.06, BLOCK_W - 9.0), A::TEX_ASPHALT, 0.22, [0.55, 0.55, 0.6, 0.0]);
            for i in 0..5 {
                let z = cz - 20.0 + i as f32 * 10.0;
                ctx.marks.ground_quad(Vec3::new(cx - 8.0, SIDEWALK_H + 0.07, z), 0.12, 5.0, 0.0, A::TEX_WHITE, [1.0, 1.0], [0.6, 0.6, 0.6, 0.0]);
                ctx.marks.ground_quad(Vec3::new(cx + 8.0, SIDEWALK_H + 0.07, z), 0.12, 5.0, 0.0, A::TEX_WHITE, [1.0, 1.0], [0.6, 0.6, 0.6, 0.0]);
                ctx.parked.push((Vec3::new(cx - 5.8, SIDEWALK_H, z + 2.5), std::f32::consts::PI * 0.5));
                if ctx.rng.chance(0.6) {
                    ctx.parked.push((Vec3::new(cx + 5.8, SIDEWALK_H, z + 2.5), -std::f32::consts::PI * 0.5));
                }
            }
            if k == 4 && l == 2 {
                add_shop(ctx, cx + 18.0, cz - 18.0, 16.0, 12.0, 4.0, 16, "Гараж");
            }
            // a microwave in the corner
            ctx.micro_spots.push(Vec3::new(cx + 24.0, SIDEWALK_H + 0.1, cz - 24.0));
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
            ctx.chunks[c].cylinder(p + Vec3::Y * 3.1, 0.08, 6.2, 6, A::TEX_METAL, A::TEX_WHITE, lamp_col, lamp_col);
            ctx.chunks[c].box3(p + Vec3::new(nx * 0.8, 6.2, nz * 0.8), Vec3::new(nx.abs() * 1.6 + 0.12, 0.12, nz.abs() * 1.6 + 0.12), A::TEX_METAL, 2.0, lamp_col);
            // warm glowing head
            ctx.chunks[c].box3(p + Vec3::new(nx * 1.5, 6.15, nz * 1.5), Vec3::new(0.5, 0.16, 0.5), A::TEX_WHITE, 1.0, [1.4, 1.05, 0.62, 0.0]);
            ctx.lamps.push(p + Vec3::new(nx * 1.5, 0.0, nz * 1.5));
        }
    }

    // map drawing for roads around the block is done before the buildings are placed
}

fn push_building(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32, h: f32, kind: u8, lit: bool, name: &'static str) {
    let bb = Aabb { min: Vec2::new(x - w * 0.5, z - d * 0.5), max: Vec2::new(x + w * 0.5, z + d * 0.5), height: SIDEWALK_H + h };
    ctx.buildings.push(Building { bb, kind, lit, door: Vec2::new(x, z + d * 0.5), place_name: name });
    let (mx0, mz0) = map_px(bb.min.x, bb.min.y);
    let (mx1, mz1) = map_px(bb.max.x, bb.max.y);
    let color = match kind { 2 => [66, 60, 52, 255], 7 => [82, 52, 48, 255], 8 => [74, 46, 66, 255], 9 => [48, 80, 58, 255], 10 => [45, 43, 40, 255], _ => [60, 54, 52, 255] };
    fill_rect(&mut ctx.map, mx0, mz0, mx1, mz1, color);
}

fn add_door(ctx: &mut Ctx, x: f32, z: f32, _w: f32, d: f32) {
    let c = chunk_index(x, z);
    ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + 1.2, z + d * 0.5 + 0.05), Vec3::new(2.1, 2.4, 0.12), A::TEX_DOOR2, 1.0, [0.7, 0.74, 0.78, 0.0]);
    ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + 2.55, z + d * 0.5 + 0.45), Vec3::new(3.0, 0.18, 1.1), A::TEX_METAL, 1.0, [0.18, 0.2, 0.24, 0.0]);
}

fn add_shop(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32, h: f32, kind: u8, name: &'static str) {
    let c = chunk_index(x, z);
    let tex = match kind { 7 => A::TEX_BRICK, 8 => A::TEX_MODERN, 9 => A::TEX_CABIN, _ => A::TEX_TOWER };
    let paint = match kind { 7 => [0.62, 0.35, 0.24, 0.0], 8 => [0.72, 0.32, 0.58, 0.0], 9 => [0.38, 0.66, 0.4, 0.0], _ => [0.42, 0.68, 0.85, 0.0] };
    ctx.chunks[c].box3_uv(Vec3::new(x, SIDEWALK_H + h * 0.5, z), Vec3::new(w, h, d), tex, [1.0 / 4.0, 1.0 / 3.0, 1.0 / 4.0], paint);
    ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + h + 0.12, z), Vec3::new(w + 0.4, 0.24, d + 0.4), A::TEX_METAL, 2.0, [0.2, 0.22, 0.25, 0.0]);
    for sx in [-1.0f32, 1.0] {
        ctx.chunks[c].box3(Vec3::new(x + sx * w * 0.32, SIDEWALK_H + 1.7, z + d * 0.5 + 0.08), Vec3::new(w * 0.23, 2.5, 0.12), A::TEX_WINDOW2, 1.0, [0.38, 0.68, 0.86, 0.0]);
    }
    ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + 3.3, z + d * 0.5 + 0.15), Vec3::new(w * 0.84, 0.85, 0.18), A::TEX_WHITE, 1.0, paint);
    for sx in [-1.0f32, 1.0] {
        ctx.chunks[c].cylinder(Vec3::new(x + sx * w * 0.42, SIDEWALK_H + 2.0, z + d * 0.5 + 0.75), 0.06, 4.0, 6, A::TEX_METAL, A::TEX_WHITE, [0.18, 0.2, 0.22, 0.0], [0.18, 0.2, 0.22, 0.0]);
    }
    add_door(ctx, x, z, w, d);
    push_building(ctx, x, z, w, d, h, kind, true, name);
}

fn add_warehouse(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32) {
    let c = chunk_index(x, z);
    ctx.chunks[c].box3_uv(Vec3::new(x, SIDEWALK_H + 4.0, z), Vec3::new(w, 8.0, d), A::TEX_METAL, [1.0 / 5.0, 1.0 / 5.0, 1.0 / 5.0], [0.52, 0.56, 0.58, 0.0]);
    ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + 8.2, z), Vec3::new(w + 0.4, 0.4, d + 0.4), A::TEX_METAL, 1.0, [0.24, 0.26, 0.28, 0.0]);
    ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + 3.0, z + d * 0.5 + 0.08), Vec3::new(w * 0.55, 6.0, 0.14), A::TEX_DOOR, 1.0, [0.34, 0.38, 0.4, 0.0]);
    push_building(ctx, x, z, w, d, 8.0, 1, false, "Промышленный склад");
}

fn add_abandoned(ctx: &mut Ctx, x: f32, z: f32) {
    add_house(ctx, x, z, 13.0, 11.0, 4.2, false);
    let c = chunk_index(x, z);
    for side in [-3.6f32, 3.6] {
        ctx.chunks[c].box3(Vec3::new(x + side, SIDEWALK_H + 1.8, z + 5.58), Vec3::new(2.1, 1.9, 0.12), A::TEX_METAL, 1.0, [0.17, 0.13, 0.1, 0.0]);
        ctx.chunks[c].box3(Vec3::new(x + side, SIDEWALK_H + 1.8, z + 5.66), Vec3::new(2.3, 0.16, 0.08), A::TEX_CABIN, 1.0, [0.31, 0.23, 0.16, 0.0]);
    }
    for i in 0..5 {
        let ox = -5.0 + i as f32 * 2.3;
        ctx.chunks[c].box3(Vec3::new(x + ox, SIDEWALK_H + 0.22, z + 7.0 + (i % 2) as f32), Vec3::new(1.3, 0.44, 0.8), A::TEX_BRICK, 1.0, [0.32, 0.3, 0.27, 0.0]);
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
    let tint = if lit { [1.06, 1.0, 0.94, 0.0] } else { [0.92, 0.95, 1.0, 0.0] };
    ctx.chunks[c].box3_uv(
        Vec3::new(x, SIDEWALK_H + h * 0.5, z),
        Vec3::new(w, h, d),
        A::TEX_TOWER,
        [1.0 / 13.0, 1.0 / 11.5, 1.0 / 13.0],
        tint,
    );
    // roof slab + parapet
    let parapet = [0.52, 0.52, 0.55, 0.0];
    ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + h + 0.25, z), Vec3::new(w + 0.3, 0.5, d + 0.3), A::TEX_METAL, 3.0, parapet);
    // rooftop boxes
    let n = ctx.rng.irange(1, 3);
    for i in 0..n {
        let bw = ctx.rng.range(2.0, 4.5);
        let bh = ctx.rng.range(0.8, 2.4);
        let ox = ctx.rng.range(-w * 0.25, w * 0.25);
        let oz = ctx.rng.range(-d * 0.25, d * 0.25);
        let _ = i;
        ctx.chunks[c].box3(Vec3::new(x + ox, SIDEWALK_H + h + 0.5 + bh * 0.5, z + oz), Vec3::new(bw, bh, bw * 0.8), A::TEX_METAL, 2.0, [0.42, 0.43, 0.45, 0.0]);
    }
    if ctx.rng.chance(0.5) {
        // antenna
        ctx.chunks[c].cylinder(Vec3::new(x, SIDEWALK_H + h + 3.0, z), 0.06, 5.0, 5, A::TEX_METAL, A::TEX_WHITE, [0.3, 0.3, 0.3, 0.0], [0.3, 0.3, 0.3, 0.0]);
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
                let tint = if lit { [1.45, 1.2, 0.8, 0.0] } else { [0.72, 0.76, 0.82, 0.0] };
                let tex = if ctx.rng.chance(0.5) { A::TEX_WINDOW } else { A::TEX_WINDOW2 };
                let p0 = base + tan * (t - 0.72) + Vec3::Y * y;
                let p1 = base + tan * (t + 0.72) + Vec3::Y * y;
                let p2 = p1 + Vec3::Y * 1.85;
                let p3 = p0 + Vec3::Y * 1.85;
                ctx.chunks[c].quad(p0, p1, p2, p3, nrm, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]], tint, tex);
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
    ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + h + 0.2, z), Vec3::new(w + 0.24, 0.4, d + 0.24), A::TEX_METAL, 3.0, [0.46, 0.44, 0.43, 0.0]);
    building_wall_decor(ctx, x, z, w, d, h);
    // awning shop on front
    if ctx.rng.chance(0.6) {
        let awn = *ctx.rng.pick(&[[0.55, 0.12, 0.12, 0.0], [0.12, 0.32, 0.18, 0.0], [0.16, 0.2, 0.45, 0.0]]);
        let ww = w * 0.5;
        let ox = ctx.rng.range(-w * 0.15, w * 0.15);
        ctx.chunks[c].box3(Vec3::new(x + ox, SIDEWALK_H + 2.75, z + d * 0.5 + 0.5), Vec3::new(ww, 0.1, 1.0), A::TEX_WHITE, 1.0, awn);
    }
    add_door(ctx, x, z, w, d);
    push_building(ctx, x, z, w, d, h, 3, false, "ЖК «Кирпичный»");
}

fn add_house(ctx: &mut Ctx, x: f32, z: f32, w: f32, d: f32, h: f32, modern: bool) {
    let c = chunk_index(x, z);
    if modern {
        ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + h * 0.5, z), Vec3::new(w, h, d), A::TEX_MODERN, 1.0 / w.max(d), [0.86, 0.84, 0.82, 0.0]);
        ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + h + 0.15, z), Vec3::new(w + 0.5, 0.3, d + 0.5), A::TEX_METAL, 2.0, [0.35, 0.35, 0.36, 0.0]);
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
        ctx.chunks[c].box3(Vec3::new(x, SIDEWALK_H + h * 0.5, z), Vec3::new(w, h, d), A::TEX_CABIN, 1.0 / w.max(d), [0.95, 0.9, 0.82, 0.0]);
        // roof slabs
        let rh = 2.0;
        let m = Mat4::from_translation(Vec3::new(x, SIDEWALK_H + h + 0.6, z));
        let slope = Mat4::from_rotation_x(0.62);
        let left = m * Mat4::from_translation(Vec3::new(0.0, 0.0, -d * 0.24)) * slope;
        let right = m * Mat4::from_translation(Vec3::new(0.0, 0.0, d * 0.24)) * Mat4::from_rotation_x(-0.62);
        let mut roof = MeshBuilder::new();
        roof.box3(Vec3::ZERO, Vec3::new(w + 0.8, 0.18, d * 0.62), A::TEX_BRICK, 1.0, [0.35, 0.22, 0.18, 0.0]);
        ctx.chunks[c].append_transformed(&roof, left);
        ctx.chunks[c].append_transformed(&roof, right);
        // porch posts
        for i in 0..3 {
            let px = x - w * 0.4 + i as f32 * w * 0.4;
            ctx.chunks[c].cylinder(Vec3::new(px, SIDEWALK_H + 1.2, z + d * 0.5 + 0.7), 0.09, 2.4, 5, A::TEX_METAL, A::TEX_WHITE, [0.6, 0.5, 0.4, 0.0], [0.6, 0.5, 0.4, 0.0]);
        }
        let _ = rh;
    }
    add_door(ctx, x, z, w, d);
    push_building(ctx, x, z, w, d, h, 2, false, "Частный дом");
}

fn add_tree(ctx: &mut Ctx, p: Vec3) {
    let c = chunk_index(p.x, p.z);
    let h = ctx.rng.range(2.4, 3.6);
    ctx.chunks[c].cylinder(p + Vec3::Y * (h * 0.5), 0.2, h, 6, A::TEX_METAL, A::TEX_WHITE, [0.28, 0.2, 0.14, 0.0], [0.28, 0.2, 0.14, 0.0]);
    let r = ctx.rng.range(1.9, 2.9);
    let tint = [ctx.rng.range(0.75, 1.1), ctx.rng.range(0.85, 1.15), ctx.rng.range(0.7, 0.95), 0.0];
    ctx.chunks[c].blob(p + Vec3::Y * (h + r * 0.55), Vec3::new(r, r * 0.95, r), ctx.rng.next(), A::TEX_FOLIAGE, tint);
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
        ctx.ground
            .box3_uv(Vec3::new(x, h * 0.5, z), Vec3::new(w, h, d), A::TEX_TOWER, [1.0 / 16.0, 1.0 / 14.0, 1.0 / 16.0], tint);
    }
    // two big billboards in town
    let spots = [
        (block_center(2) + 26.0, block_center(4) + 26.0, 0.0),
        (block_center(5) - 26.0, block_center(2) + 26.0, std::f32::consts::PI),
    ];
    for (i, (x, z, yaw)) in spots.iter().enumerate() {
        let c = chunk_index(*x, *z);
        let rot = Mat4::from_translation(Vec3::new(*x, SIDEWALK_H, *z)) * Mat4::from_rotation_y(*yaw);
        let mut frame = MeshBuilder::new();
        frame.box3(Vec3::new(0.0, 3.4, 0.0), Vec3::new(6.4, 4.2, 0.25), A::TEX_METAL, 1.0, [0.2, 0.22, 0.26, 0.0]);
        for ox in [-2.6f32, 2.6] {
            frame.box3(Vec3::new(ox, 1.3, -0.2), Vec3::new(0.22, 2.6, 0.22), A::TEX_METAL, 1.0, [0.2, 0.2, 0.22, 0.0]);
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
mod tests {
    use super::*;

    fn test_world() -> World {
        World {
            buildings: vec![Building {
                bb: Aabb { min: Vec2::new(0.0, 0.0), max: Vec2::new(2.0, 2.0), height: 3.0 },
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
        assert_eq!(world.raycast(Vec3::new(-5.0, 5.0, 1.0), Vec3::X, 10.0), Some(5.0));
        assert_eq!(world.raycast_solid(Vec3::new(-5.0, 5.0, 1.0), Vec3::X, 10.0), None);
        assert_eq!(world.raycast_solid(Vec3::new(-5.0, 1.0, 1.0), Vec3::X, 10.0), Some(5.0));
        assert_eq!(world.raycast_solid(Vec3::new(1.0, 6.0, 1.0), Vec3::NEG_Y, 10.0), Some(3.0));
    }

    #[test]
    fn sight_is_blocked_at_eye_height_but_not_above_roof() {
        let world = test_world();
        assert!(world.seg_blocked(Vec3::new(-5.0, 1.0, 1.0), Vec3::new(5.0, 1.0, 1.0)));
        assert!(!world.seg_blocked(Vec3::new(-5.0, 5.0, 1.0), Vec3::new(5.0, 5.0, 1.0)));
    }

    #[test]
    fn pursuit_steers_around_a_blocking_building() {
        let world = test_world();
        let direction = crate::game::combat_ai::pursuit_direction(&world, Vec3::new(-2.5, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), &[], 0.0);
        assert!(direction.x > 0.0);
        assert!(direction.z.abs() > 0.1);
    }
}
