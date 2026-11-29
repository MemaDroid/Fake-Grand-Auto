// Articulated characters, pedestrians and stray animals.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{Mat4, Vec2, Vec3, Vec3Swizzles};

use crate::assets as A;
use crate::game::world::{Rng, SignalState, World};
use crate::gfx::mesh::MeshBuilder;
use crate::gfx::renderer::{DrawData, Instance, MeshId, Renderer};

pub struct PedMeshes {
    // Legacy whole-body meshes, kept for callers that have not switched to the rig.
    pub clothes: MeshId,
    pub skin: MeshId,
    pub cat: MeshId,
    pub dog: MeshId,
    sections: [MeshId; SECTION_COUNT],
    section_bounds: [Bounds; SECTION_COUNT],
    shadow: MeshId,
}

pub const TOP_TEE: u8 = 0;
pub const TOP_JACKET: u8 = 1;
pub const TOP_HOODIE: u8 = 2;
pub const BOTTOM_JEANS: u8 = 0;
pub const BOTTOM_CARGO: u8 = 1;
pub const BOTTOM_SHORTS: u8 = 2;
pub const HAIR_SHORT: u8 = 0;
pub const HAIR_LONG: u8 = 1;
pub const HAIR_MOHAWK: u8 = 2;
pub const HAIR_BALD: u8 = 3;

/// Independent linear RGBA tints; unknown styles fall back to tee/jeans/short hair.
#[derive(Clone, Copy)]
pub struct Appearance {
    pub top: [f32; 4],
    pub bottom: [f32; 4],
    pub skin: [f32; 4],
    /// Baseball cap tint. `None` shows hair or the hood selected by the top style.
    pub hat: Option<[f32; 4]>,
    pub top_style: u8,
    pub bottom_style: u8,
    /// One of `HAIR_SHORT`, `HAIR_LONG`, `HAIR_MOHAWK`, or `HAIR_BALD`.
    pub hair_style: u8,
    pub hair_color: [f32; 4],
    /// 0 is an ordinary citizen; 1 gives a tall, dark silhouette and glowing eyes.
    pub horror: f32,
    /// Linear eye tint. Alpha is retained by the emissive eye instances.
    pub eye_color: [f32; 4],
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            top: [0.62, 0.12, 0.10, 1.0],
            bottom: [0.065, 0.09, 0.14, 1.0],
            skin: [0.66, 0.43, 0.30, 1.0],
            hat: None,
            top_style: TOP_TEE,
            bottom_style: BOTTOM_JEANS,
            hair_style: HAIR_SHORT,
            hair_color: [0.083, 0.058, 0.044, 1.0],
            horror: 0.0,
            eye_color: [0.12, 0.09, 0.075, 1.0],
        }
    }
}

impl Appearance {
    /// A deliberately non-human silhouette for nightmare/event spawns.
    pub fn horror() -> Self {
        Self {
            top: [0.004, 0.005, 0.007, 1.0],
            bottom: [0.002, 0.003, 0.005, 1.0],
            skin: [0.34, 0.38, 0.36, 1.0],
            hat: None,
            top_style: TOP_TEE,
            bottom_style: BOTTOM_JEANS,
            hair_style: HAIR_BALD,
            hair_color: [0.001, 0.001, 0.002, 1.0],
            horror: 1.0,
            eye_color: [1.8, 0.12, 0.035, 1.0],
        }
    }
}

#[derive(Clone, Copy)]
pub struct Airborne {
    /// Height of the physics root above the ground (meters).
    pub height: f32,
    /// World vertical velocity (meters per second, positive upward).
    pub vertical_speed: f32,
}

#[derive(Clone, Copy, Default)]
pub enum CharacterAction {
    #[default]
    None,
    Aim {
        /// World-space direction, not a target position. Need not be normalized.
        direction: Vec3,
        /// Aim blend and kickback impulse, each in 0..=1.
        weight: f32,
        recoil: f32,
    },
    /// Progress through one punch, from 0 (wind-up begins) to 1 (recovered).
    Melee { progress: f32 },
    /// A two-handed shove, from 0 (wind-up) to 1 (recovered).
    Push { progress: f32 },
    /// Crouch/reach transition into a vehicle, in 0..=1.
    EnterVehicle { progress: f32 },
    /// Step out of a vehicle and stand upright, in 0..=1.
    ExitVehicle { progress: f32 },
    /// Persistent swimming stroke phase in radians.
    Swim { phase: f32 },
    /// One aimed shot, from 0 (trigger) to 1 (recovered).
    Shoot { progress: f32 },
}

/// Mesh-independent input for one character. Yaw zero faces +Z.
#[derive(Clone, Copy, Default)]
pub struct CharacterPose {
    /// Foot/physics root in world space, including any physics jump height.
    pub pos: Vec3,
    pub yaw: f32,
    /// World-space velocity. Only horizontal velocity drives the gait.
    pub velocity: Vec3,
    /// Persistent gait phase in radians, advanced with `advance_gait`.
    pub gait_phase: f32,
    /// Independent clock in seconds (advances even while still).
    pub idle_time: f32,
    pub airborne: Option<Airborne>,
    pub action: CharacterAction,
    /// Seconds since death. `Some(0.0)` begins the fall and overrides actions.
    pub death_time: Option<f32>,
}

/// Advance once per simulation step by horizontal distance actually traveled, not by wall time.
/// Pass the horizontal speed in m/s to match the walk/run stride used by the pose.
pub fn advance_gait(phase: f32, distance: f32, speed: f32) -> f32 {
    (phase + distance.max(0.0) * TAU / stride_length(run_blend(speed))).rem_euclid(TAU)
}

fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn run_blend(speed: f32) -> f32 {
    smooth(2.0, 5.1, speed)
}

fn stride_length(run: f32) -> f32 {
    mix(0.98, 2.12, run)
}

fn horizontal(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Continuous circle/expanded-AABB contact used for anticipatory wall response.
/// Returns the fraction along `delta` and an outward XZ normal.
fn circle_aabb_sweep(
    start: Vec2,
    delta: Vec2,
    radius: f32,
    min: Vec2,
    max: Vec2,
) -> Option<(f32, Vec2)> {
    if !start.is_finite() || !delta.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let min = min - Vec2::splat(radius);
    let max = max + Vec2::splat(radius);
    let mut near: f32 = 0.0;
    let mut far: f32 = 1.0;
    let mut normal = Vec2::ZERO;
    for (origin, direction, lo, hi, axis) in [
        (start.x, delta.x, min.x, max.x, Vec2::X),
        (start.y, delta.y, min.y, max.y, Vec2::Y),
    ] {
        if direction.abs() < 1e-7 {
            if origin < lo || origin > hi {
                return None;
            }
            continue;
        }
        let mut entry = (lo - origin) / direction;
        let mut exit = (hi - origin) / direction;
        let entry_normal = axis * -direction.signum();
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
    if far < 0.0 || near > 1.0 {
        return None;
    }
    if near <= 1e-5 {
        let left = start.x - min.x;
        let right = max.x - start.x;
        let back = start.y - min.y;
        let front = max.y - start.y;
        normal = if left.min(right) < back.min(front) {
            if left < right {
                Vec2::NEG_X
            } else {
                Vec2::X
            }
        } else if back < front {
            Vec2::NEG_Y
        } else {
            Vec2::Y
        };
    }
    Some((near.max(0.0), normal))
}

fn avoid_water_delta(world: &World, start: Vec3, delta: Vec3) -> Vec3 {
    if world.in_water(start) || delta.length_squared() < 1e-10 {
        return delta;
    }
    if !world.in_water(start + delta) && !world.in_water(start + delta * 0.5) {
        return delta;
    }
    let along_x = Vec3::new(delta.x, 0.0, 0.0);
    let along_z = Vec3::new(0.0, 0.0, delta.z);
    if !world.in_water(start + along_x) && !world.in_water(start + along_x * 0.5) {
        along_x
    } else if !world.in_water(start + along_z) && !world.in_water(start + along_z * 0.5) {
        along_z
    } else {
        Vec3::ZERO
    }
}

fn earliest_building_normal(world: &World, start: Vec3, delta: Vec3, radius: f32) -> Option<Vec2> {
    let origin = start.xz();
    let travel = delta.xz();
    let mut best = (1.0, Vec2::ZERO);
    for building in world.colliders_near(origin, radius + travel.length() + 1.0) {
        // Preserve the existing doorway exception for small pedestrians.
        if building.kind >= 2
            && radius <= 0.8
            && (origin.x - building.door.x).abs() < 1.25
            && (origin.y - building.door.y).abs() < 0.9
        {
            continue;
        }
        if let Some((time, normal)) =
            circle_aabb_sweep(origin, travel, radius, building.bb.min, building.bb.max)
        {
            if time < best.0 {
                best = (time, normal);
            }
        }
    }
    (best.0 < 1.0).then_some(best.1)
}

#[repr(usize)]
#[derive(Clone, Copy)]
enum Section {
    Torso,
    Block,
    Shoe,
    Head,
    Hair,
    LongHair,
    Mohawk,
    Eyes,
    Cap,
    Hood,
}

const SECTION_COUNT: usize = Section::Hood as usize + 1;
const WHITE: [f32; 4] = [1.0; 4];
const SHOE_BOTTOM: f32 = -0.087;
const SOLE_CLEARANCE: f32 = 0.016;
const SHADOW_LIFT: f32 = 0.009;
const THIGH: f32 = 0.404;
const SHIN: f32 = 0.392;
const UPPER_ARM: f32 = 0.275;
const FOREARM: f32 = 0.236;

#[derive(Clone, Copy)]
struct Bounds {
    center: Vec3,
    half: Vec3,
}

impl Bounds {
    fn from_mesh(mesh: &MeshBuilder) -> Self {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for v in &mesh.verts {
            let p = Vec3::from(v.pos);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        Self {
            center: (hi + lo) * 0.5,
            half: (hi - lo) * 0.5,
        }
    }

    fn min_y(self, m: Mat4) -> f32 {
        let y = Vec3::new(m.x_axis.y, m.y_axis.y, m.z_axis.y);
        m.transform_point3(self.center).y - self.half.dot(y.abs())
    }
}

fn box_at(mesh: &mut MeshBuilder, center: Vec3, size: Vec3, tint: [f32; 4]) {
    mesh.box3(center, size, A::TEX_WHITE, 1.0, tint);
}

fn rig_meshes() -> [MeshBuilder; SECTION_COUNT] {
    let mut torso = MeshBuilder::new();
    // Chamfered box: cheap flat faces with a less rectangular silhouette.
    let outline = [
        (-0.38, 0.5),
        (-0.5, 0.32),
        (-0.5, -0.32),
        (-0.38, -0.5),
        (0.38, -0.5),
        (0.5, -0.32),
        (0.5, 0.32),
        (0.38, 0.5),
    ];
    let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for (i, &(x, z)) in outline.iter().enumerate() {
        let (nx, nz) = outline[(i + 1) % outline.len()];
        let b = Vec3::new(x, -0.5, z);
        let a = Vec3::new(nx, -0.5, nz);
        let normal = (b - a).cross(Vec3::Y).normalize_or_zero();
        torso.quad(
            a,
            b,
            b + Vec3::Y,
            a + Vec3::Y,
            normal,
            uv,
            WHITE,
            A::TEX_WHITE,
        );
    }
    for (y, sign) in [(0.5, 1.0), (-0.5, -1.0)] {
        for i in [0, 1, 2] {
            let at = |j: usize| {
                let (x, z) = outline[j];
                Vec3::new(x, y, z)
            };
            let mut pts = [at(i), at(i + 1), at(6 - i), at(7 - i)];
            if sign > 0.0 {
                pts.reverse();
            }
            torso.quad(
                pts[0],
                pts[1],
                pts[2],
                pts[3],
                Vec3::Y * sign,
                uv,
                WHITE,
                A::TEX_WHITE,
            );
        }
    }

    let mut block = MeshBuilder::new();
    box_at(&mut block, Vec3::ZERO, Vec3::ONE, WHITE);
    let mut shoe = MeshBuilder::new();
    box_at(
        &mut shoe,
        Vec3::new(0.0, SHOE_BOTTOM + 0.013, 0.052),
        Vec3::new(0.162, 0.026, 0.278),
        [0.19, 0.19, 0.20, 1.0],
    );
    box_at(
        &mut shoe,
        Vec3::new(0.0, -0.030, 0.050),
        Vec3::new(0.150, 0.066, 0.261),
        [0.055, 0.055, 0.066, 1.0],
    );
    let mut head = MeshBuilder::new();
    head.blob(
        Vec3::new(0.0, 0.147, 0.008),
        Vec3::new(0.128, 0.143, 0.119),
        7,
        A::TEX_WHITE,
        WHITE,
    );
    box_at(
        &mut head,
        Vec3::new(0.0, 0.15, 0.120),
        Vec3::new(0.042, 0.049, 0.036),
        WHITE,
    );
    let mut hair = MeshBuilder::new();
    // Short crop: a close cap with a slightly uneven fringe.
    hair.blob(
        Vec3::new(0.0, 0.217, -0.028),
        Vec3::new(0.132, 0.101, 0.116),
        9,
        A::TEX_WHITE,
        WHITE,
    );
    for (x, y, z, sx, sy, sz) in [
        (-0.082, 0.226, 0.071, 0.070, 0.061, 0.045),
        (0.030, 0.238, 0.080, 0.096, 0.047, 0.038),
        (0.097, 0.216, 0.041, 0.041, 0.069, 0.064),
    ] {
        box_at(&mut hair, Vec3::new(x, y, z), Vec3::new(sx, sy, sz), WHITE);
    }
    let mut long_hair = MeshBuilder::new();
    // Long hair: visible crown, back curtain, and two side locks.
    long_hair.blob(
        Vec3::new(0.0, 0.219, -0.030),
        Vec3::new(0.137, 0.105, 0.121),
        9,
        A::TEX_WHITE,
        WHITE,
    );
    box_at(
        &mut long_hair,
        Vec3::new(0.0, 0.080, -0.103),
        Vec3::new(0.246, 0.344, 0.074),
        WHITE,
    );
    for side in [-1.0, 1.0] {
        box_at(
            &mut long_hair,
            Vec3::new(side * 0.122, 0.091, -0.025),
            Vec3::new(0.046, 0.300, 0.152),
            WHITE,
        );
        long_hair.blob(
            Vec3::new(side * 0.119, -0.050, -0.018),
            Vec3::new(0.030, 0.065, 0.071),
            6,
            A::TEX_WHITE,
            WHITE,
        );
    }
    let mut mohawk = MeshBuilder::new();
    // Mohawk: a tall narrow ridge running from the forehead to the nape.
    for (z, h) in [
        (0.082, 0.105),
        (0.010, 0.158),
        (-0.070, 0.176),
        (-0.133, 0.112),
    ] {
        mohawk.blob(
            Vec3::new(0.0, 0.220 + h * 0.32, z),
            Vec3::new(0.044, h * 0.68, 0.058),
            6,
            A::TEX_WHITE,
            WHITE,
        );
    }
    let mut eyes = MeshBuilder::new();
    box_at(&mut eyes, Vec3::ZERO, Vec3::ONE, WHITE);
    let mut cap = MeshBuilder::new();
    cap.cylinder(
        Vec3::new(0.0, 0.266, -0.004),
        0.145,
        0.098,
        8,
        A::TEX_WHITE,
        A::TEX_WHITE,
        WHITE,
        WHITE,
    );
    box_at(
        &mut cap,
        Vec3::new(0.0, 0.227, 0.139),
        Vec3::new(0.219, 0.021, 0.171),
        [0.76, 0.76, 0.76, 1.0],
    );
    let mut hood = MeshBuilder::new();
    // Open at the front so the independently tinted face remains visible.
    box_at(
        &mut hood,
        Vec3::new(0.0, 0.170, -0.111),
        Vec3::new(0.285, 0.255, 0.100),
        WHITE,
    );
    box_at(
        &mut hood,
        Vec3::new(0.0, 0.289, -0.026),
        Vec3::new(0.300, 0.067, 0.235),
        WHITE,
    );
    for side in [-1.0, 1.0] {
        box_at(
            &mut hood,
            Vec3::new(side * 0.128, 0.167, -0.036),
            Vec3::new(0.054, 0.221, 0.184),
            WHITE,
        );
    }
    [
        torso, block, shoe, head, hair, long_hair, mohawk, eyes, cap, hood,
    ]
}

#[derive(Default)]
pub struct CharacterBatch {
    characters: Vec<(CharacterPose, Appearance)>,
}

impl CharacterBatch {
    pub fn push(&mut self, pose: CharacterPose, appearance: Appearance) {
        self.characters.push((pose, appearance));
    }

    /// Consumes the frame batch and submits each populated mesh once.
    pub fn draw(self, meshes: &PedMeshes, draw: &mut DrawData) {
        let mut instances: [Vec<Instance>; SECTION_COUNT] = Default::default();
        let mut shadows = Vec::with_capacity(self.characters.len());
        for (pose, appearance) in self.characters {
            shadows.push(build_character_rig(
                pose,
                appearance,
                &meshes.section_bounds,
                &mut instances,
            ));
        }
        for (mesh, instances) in meshes.sections.into_iter().zip(instances) {
            draw.push_opaque(mesh, instances);
        }
        draw.push_decal(meshes.shadow, shadows);
    }
}

struct Rig<'a> {
    root: Mat4,
    batches: &'a mut [Vec<Instance>; SECTION_COUNT],
}

impl Rig<'_> {
    fn part(&mut self, section: Section, m: Mat4, tint: [f32; 4]) {
        self.batches[section as usize].push(Instance::new(self.root * m, tint));
    }

    fn part_emissive(&mut self, section: Section, m: Mat4, tint: [f32; 4], emission: f32) {
        self.batches[section as usize].push(Instance::new(self.root * m, tint).emissive(emission));
    }

    fn block(&mut self, frame: Mat4, center: Vec3, size: Vec3, tint: [f32; 4]) {
        self.part(
            Section::Block,
            frame * Mat4::from_translation(center) * Mat4::from_scale(size),
            tint,
        );
    }

    fn bone(
        &mut self,
        frame: Mat4,
        start: Vec3,
        end: Vec3,
        width: f32,
        depth: f32,
        tint: [f32; 4],
    ) {
        let y = (start - end).normalize_or_zero();
        let mut x = (Vec3::X - y * y.x).normalize_or_zero();
        if x.length_squared() < 0.5 {
            x = y.cross(Vec3::Z).normalize_or_zero();
        }
        let z = x.cross(y);
        let m = Mat4::from_cols(
            (x * width).extend(0.0),
            (y * (start.distance(end) + 0.033)).extend(0.0),
            (z * depth).extend(0.0),
            ((start + end) * 0.5).extend(1.0),
        );
        self.part(Section::Block, frame * m, tint);
    }
}

// Two-bone IK: locate the joint on the intersection circle around the root-to-tip axis.
fn solve_limb(root: Vec3, target: Vec3, hint: Vec3, upper: f32, lower: f32) -> (Vec3, Vec3) {
    let delta = target - root;
    let len = delta.length();
    let dir = if len > 1e-5 { delta / len } else { Vec3::NEG_Y };
    let distance = len.clamp((upper - lower).abs() + 0.001, upper + lower - 0.001);
    let along = (upper * upper - lower * lower + distance * distance) / (2.0 * distance);
    let mut bend = (hint - dir * hint.dot(dir)).normalize_or_zero();
    if bend.length_squared() < 0.5 {
        let other = if dir.x.abs() < 0.8 { Vec3::X } else { Vec3::Z };
        bend = (other - dir * other.dot(dir)).normalize_or_zero();
    }
    let reach = (upper * upper - along * along).max(0.0).sqrt();
    (root + dir * along + bend * reach, root + dir * distance)
}

#[derive(Clone, Copy)]
struct Step {
    offset: f32,
    lift: f32,
    pitch: f32,
}

fn sample_step(phase: f32, run: f32) -> Step {
    let stance = mix(0.62, 0.44, run);
    let stride = stride_length(run);
    let phase = phase.rem_euclid(1.0);
    if phase <= stance {
        // A planted foot travels backward at the same rate the root moves forward.
        return Step {
            offset: (stance * 0.5 - phase) * stride,
            lift: 0.0,
            pitch: 0.0,
        };
    }
    let swing = (phase - stance) / (1.0 - stance);
    let wave = (PI * swing).sin();
    // Match the plant velocity at both transitions, including at the phase wrap.
    let offset = stride * ((-0.5 * stance) + smooth(0.0, 1.0, swing) - (1.0 - stance) * swing);
    Step {
        offset,
        lift: wave * mix(0.125, 0.275, run),
        pitch: wave * (0.34 - 0.64 * swing),
    }
}

struct Gesture {
    aim: Vec3,
    weight: f32,
    recoil: f32,
    yaw: f32,
    pitch: f32,
    windup: f32,
    strike: f32,
    push: f32,
    enter: f32,
    exit: f32,
    swim: f32,
    swim_phase: f32,
    shoot: f32,
}

impl Gesture {
    fn sample(action: CharacterAction, facing: Mat4, alive: f32) -> Self {
        let mut out = Self {
            aim: Vec3::Z,
            weight: 0.0,
            recoil: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            windup: 0.0,
            strike: 0.0,
            push: 0.0,
            enter: 0.0,
            exit: 0.0,
            swim: 0.0,
            swim_phase: 0.0,
            shoot: 0.0,
        };
        match action {
            CharacterAction::None => {}
            CharacterAction::Aim {
                direction,
                weight,
                recoil,
            } => {
                let dir = facing
                    .transpose()
                    .transform_vector3(direction)
                    .normalize_or_zero();
                let yaw = dir.x.atan2(dir.z).clamp(-1.12, 1.12);
                out.pitch = dir.y.clamp(-1.0, 1.0).asin().clamp(-0.95, 0.95);
                out.yaw = yaw;
                out.weight = weight.clamp(0.0, 1.0) * alive;
                out.recoil = recoil.clamp(0.0, 1.0) * out.weight;
                out.aim = Vec3::new(
                    yaw.sin() * out.pitch.cos(),
                    out.pitch.sin(),
                    yaw.cos() * out.pitch.cos(),
                );
            }
            CharacterAction::Melee { progress } => {
                let progress = progress.clamp(0.0, 1.0);
                out.windup =
                    smooth(0.0, 0.22, progress) * (1.0 - smooth(0.22, 0.43, progress)) * alive;
                out.strike =
                    smooth(0.19, 0.43, progress) * (1.0 - smooth(0.52, 1.0, progress)) * alive;
            }
            CharacterAction::Push { progress } => {
                let progress = progress.clamp(0.0, 1.0);
                out.push =
                    smooth(0.0, 0.25, progress) * (1.0 - smooth(0.72, 1.0, progress)) * alive;
                out.windup =
                    smooth(0.0, 0.18, progress) * (1.0 - smooth(0.18, 0.34, progress)) * out.push;
                out.strike =
                    smooth(0.25, 0.42, progress) * (1.0 - smooth(0.55, 0.78, progress)) * out.push;
            }
            CharacterAction::EnterVehicle { progress } => {
                let progress = progress.clamp(0.0, 1.0);
                out.enter =
                    smooth(0.0, 0.22, progress) * (1.0 - smooth(0.76, 1.0, progress)) * alive;
            }
            CharacterAction::ExitVehicle { progress } => {
                let progress = progress.clamp(0.0, 1.0);
                out.exit = smooth(0.0, 0.78, progress) * alive;
            }
            CharacterAction::Swim { phase } => {
                out.swim = alive;
                out.swim_phase = if phase.is_finite() { phase } else { 0.0 };
            }
            CharacterAction::Shoot { progress } => {
                let progress = progress.clamp(0.0, 1.0);
                out.shoot =
                    smooth(0.0, 0.12, progress) * (1.0 - smooth(0.72, 1.0, progress)) * alive;
                out.weight = out.shoot;
                out.recoil =
                    smooth(0.10, 0.19, progress) * (1.0 - smooth(0.22, 0.48, progress)) * alive;
            }
        }
        out
    }
}

fn build_character_rig(
    pose: CharacterPose,
    look: Appearance,
    bounds: &[Bounds; SECTION_COUNT],
    batches: &mut [Vec<Instance>; SECTION_COUNT],
) -> Instance {
    let facing = Mat4::from_rotation_y(pose.yaw);
    let velocity = horizontal(pose.velocity);
    let speed = velocity.length();
    let travel = facing
        .transpose()
        .transform_vector3(velocity.normalize_or_zero());
    let fall = pose.death_time.map_or(0.0, |t| smooth(0.0, 0.68, t));
    let alive = 1.0 - fall;
    let horror = look.horror.clamp(0.0, 1.0);
    let gesture = Gesture::sample(
        pose.action,
        facing,
        if pose.death_time.is_some() { 0.0 } else { 1.0 },
    );
    let motion = smooth(0.10, 1.0, speed) * alive * (1.0 - gesture.swim);
    let run = run_blend(speed);
    let (air, tuck, height) = pose.airborne.map_or((0.0, 0.0, 0.0), |state| {
        (
            smooth(0.0, 0.20, state.height) * alive,
            smooth(-5.8, -0.3, state.vertical_speed),
            state.height.max(0.0),
        )
    });
    let breathe = (pose.idle_time * 2.3).sin() * (1.0 - motion) * alive;
    let sway = pose.gait_phase.sin() * motion * (1.0 - air);
    let bounce = 0.5 - 0.5 * (2.0 * pose.gait_phase).cos();
    let vehicle = gesture.enter.max(gesture.exit) * (1.0 - gesture.swim);
    let crouch = vehicle * 0.78;
    let mut hip = Vec3::new(
        0.022 * sway + 0.015 * breathe,
        0.844 + motion * (mix(-0.028, -0.096, run) + bounce * mix(0.025, 0.045, run))
            - 0.041 * gesture.strike
            - 0.092 * fall
            + breathe * 0.009,
        0.024 * gesture.strike + 0.085 * vehicle,
    );
    hip.y -= 0.255 * crouch + 0.050 * gesture.push;
    hip.y = mix(hip.y, 0.83 - 0.04 * tuck, air);
    hip = hip.lerp(Vec3::new(0.0, 0.455, 0.075), gesture.swim);
    let feet: [(Step, Vec3, f32); 2] = std::array::from_fn(|i| {
        let side = 2.0 * i as f32 - 1.0;
        let step = sample_step(pose.gait_phase / TAU + i as f32 * 0.5, run);
        let base = Vec3::new(side * 0.122, -SHOE_BOTTOM + SOLE_CLEARANCE, 0.0);
        let lateral = Vec3::Z * (side * travel.x.abs() * 0.102);
        let mut ankle = base + (travel * step.offset + lateral + Vec3::Y * step.lift) * motion;
        let tucked = base
            + Vec3::new(
                side * 0.028,
                0.07 + tuck * mix(0.34, 0.21, i as f32),
                mix(side * 0.08, -side * 0.18, tuck),
            );
        ankle = ankle.lerp(tucked, air)
            + Vec3::new(side * 0.045, mix(0.038, 0.125, i as f32), side * 0.035) * fall;
        let seated = Vec3::new(side * 0.132, 0.075, mix(0.30, -0.12, i as f32));
        ankle = ankle.lerp(seated, vehicle);
        let stroke = (gesture.swim_phase + i as f32 * PI).sin();
        let swimming = Vec3::new(
            side * 0.135,
            0.225 + 0.035 * stroke.cos(),
            -0.335 + 0.105 * stroke,
        );
        ankle = ankle.lerp(swimming, gesture.swim);
        let pitch =
            mix(step.pitch * motion, mix(0.32, 0.65, tuck) * -side, air) + side * 0.20 * fall;
        (step, ankle, pitch)
    });
    // Lower the pelvis enough to reach both feet at full extension, rather than slide a planted shoe.
    for (i, &(_, ankle, _)) in feet.iter().enumerate() {
        let hip_side = (2.0 * i as f32 - 1.0) * 0.108;
        let separation = horizontal(hip + Vec3::X * hip_side - ankle).length_squared();
        let reach = ((THIGH + SHIN - 0.006).powi(2) - separation)
            .max(0.0)
            .sqrt();
        hip.y = hip.y.min(ankle.y + 0.021 + reach);
    }

    let chest_yaw = -0.12 * sway * travel.z + gesture.yaw * gesture.weight + 0.51 * gesture.windup
        - 0.58 * gesture.strike
        + 0.16 * gesture.push;
    let chest_pitch = 0.038 * breathe
        + travel.z * motion * mix(0.06, 0.23, run) * (1.0 - air)
        + air * mix(0.07, 0.20, tuck)
        + 0.12 * gesture.strike
        - 0.30 * gesture.recoil
        - 0.12 * fall
        + 0.16 * gesture.push
        + 0.24 * gesture.enter
        + 0.12 * gesture.exit
        + 1.02 * gesture.swim;
    let chest_roll = 0.042 * sway
        + 0.028 * breathe
        + 0.14 * fall
        + 0.055 * gesture.swim_phase.sin() * gesture.swim;
    let chest_rot = Mat4::from_rotation_y(chest_yaw)
        * Mat4::from_rotation_x(chest_pitch)
        * Mat4::from_rotation_z(chest_roll);
    let torso = Mat4::from_translation(hip) * chest_rot;
    let stopped = pose.death_time.is_some();
    let ground_y = pose.pos.y - height;
    let origin = if stopped {
        pose.pos.with_y(ground_y)
    } else {
        pose.pos
    };
    let drag = Vec3::new(0.055, 0.0, 0.25) * fall;
    let root = Mat4::from_translation(origin)
        * facing
        * Mat4::from_translation(drag)
        * Mat4::from_rotation_z(0.16 * fall)
        * Mat4::from_rotation_x(-FRAC_PI_2 * fall)
        * Mat4::from_scale(Vec3::new(
            1.0 + 0.14 * horror,
            1.0 + 0.20 * horror,
            1.0 + 0.08 * horror,
        ));
    let start: [usize; SECTION_COUNT] = std::array::from_fn(|i| batches[i].len());
    let mut rig = Rig { root, batches };

    let (mut torso_size, mut sleeve_width, long_sleeve) = match look.top_style {
        TOP_JACKET => (Vec3::new(0.445, 0.554, 0.296), 0.149, true),
        TOP_HOODIE => (Vec3::new(0.463, 0.570, 0.317), 0.164, true),
        _ => (Vec3::new(0.400, 0.506, 0.250), 0.126, false),
    };
    torso_size *= Vec3::new(
        1.0 + 0.08 * horror,
        1.0 + 0.05 * horror,
        1.0 + 0.04 * horror,
    );
    sleeve_width += 0.018 * horror;
    let (thigh_width, shin_width, shorts) = match look.bottom_style {
        BOTTOM_CARGO => (0.191, 0.162, false),
        BOTTOM_SHORTS => (0.187, 0.108, true),
        _ => (0.173, 0.131, false),
    };
    let dark_top = shade(look.top, 0.72);
    let dark_bottom = shade(look.bottom, 0.75);
    rig.part(
        Section::Torso,
        torso * Mat4::from_translation(Vec3::Y * 0.244) * Mat4::from_scale(torso_size),
        look.top,
    );
    rig.part(
        Section::Torso,
        Mat4::from_translation(hip - Vec3::Y * 0.055)
            * Mat4::from_scale(Vec3::new(0.219 + thigh_width, 0.155, 0.224)),
        look.bottom,
    );
    if look.top_style == TOP_JACKET {
        rig.block(
            torso,
            Vec3::new(0.0, 0.238, 0.149),
            Vec3::new(0.022, 0.487, 0.014),
            dark_top,
        );
    } else if look.top_style == TOP_HOODIE {
        rig.block(
            torso,
            Vec3::new(0.0, 0.098, 0.162),
            Vec3::new(0.222, 0.102, 0.014),
            dark_top,
        );
    }
    rig.block(
        torso,
        Vec3::new(0.0, 0.529, 0.007),
        Vec3::new(0.118, 0.142, 0.112),
        look.skin,
    );
    let head = torso
        * Mat4::from_translation(Vec3::new(0.0, 0.561, 0.008))
        * Mat4::from_rotation_y(0.092 * breathe + 0.054 * sway - 0.24 * fall)
        * Mat4::from_rotation_x(
            -chest_pitch * (0.72 - 0.50 * fall) - gesture.pitch * gesture.weight * 0.74
                + 0.24 * fall,
        )
        * Mat4::from_rotation_z(-0.65 * chest_roll - 0.15 * fall);
    rig.part(Section::Head, head, look.skin);
    if let Some(hat) = look.hat {
        rig.part(Section::Cap, head, hat);
    } else if look.top_style == TOP_HOODIE {
        rig.part(Section::Hood, head, dark_top);
    } else {
        match look.hair_style {
            HAIR_LONG => rig.part(Section::LongHair, head, look.hair_color),
            HAIR_MOHAWK => rig.part(Section::Mohawk, head, look.hair_color),
            HAIR_BALD => {}
            _ => rig.part(Section::Hair, head, look.hair_color),
        }
    }
    for side in [-1.0, 1.0] {
        let eye = head
            * Mat4::from_translation(Vec3::new(side * 0.047, 0.174, 0.121))
            * Mat4::from_scale(Vec3::new(0.031, 0.014 + 0.006 * horror, 0.012));
        if horror > 0.0 {
            rig.part_emissive(Section::Eyes, eye, look.eye_color, 0.4 + 2.4 * horror);
        } else {
            rig.part(Section::Eyes, eye, shade(look.eye_color, 0.45));
        }
    }

    for (i, &(step, ankle, pitch)) in feet.iter().enumerate() {
        let side = 2.0 * i as f32 - 1.0;
        let joint = hip + Vec3::new(side * 0.108, -0.021, 0.0);
        let (knee, ankle) = solve_limb(
            joint,
            ankle,
            Vec3::new(side * (0.15 + 0.36 * travel.x.abs() + 0.7 * fall), 0.0, 1.0),
            THIGH,
            SHIN,
        );
        let hem = if shorts { joint.lerp(knee, 0.88) } else { knee };
        rig.bone(Mat4::IDENTITY, joint, hem, thigh_width, 0.191, look.bottom);
        rig.bone(
            Mat4::IDENTITY,
            hem,
            ankle,
            shin_width,
            if shorts { 0.120 } else { 0.143 },
            if shorts { look.skin } else { dark_bottom },
        );
        let shoe = Mat4::from_translation(ankle)
            * Mat4::from_rotation_y(side * (0.07 + 0.24 * fall))
            * Mat4::from_rotation_x(pitch);
        rig.part(Section::Shoe, shoe, WHITE);

        let shoulder = Vec3::new(side * (torso_size.x * 0.5 + 0.019), 0.434, -0.009);
        let swing = step.offset / stride_length(run) * motion * travel.z * mix(1.72, 3.42, run);
        let upper_x =
            mix(0.08 + swing, -0.34 - tuck * 0.62 + side * 0.33, air) * alive + 0.18 * fall;
        let upper_z = side * (0.13 + 0.34 * air + 0.52 * fall);
        let elbow_x = mix(
            0.21 + motion * mix(0.18, 0.94, run),
            0.62 + 0.51 * tuck,
            air,
        ) * alive
            + mix(0.22, 0.84, i as f32) * fall;
        let upper_rot = Mat4::from_rotation_x(upper_x) * Mat4::from_rotation_z(upper_z);
        let mut elbow = shoulder + upper_rot.transform_vector3(Vec3::NEG_Y) * UPPER_ARM;
        let mut wrist = elbow
            + (upper_rot * Mat4::from_rotation_x(elbow_x)).transform_vector3(Vec3::NEG_Y) * FOREARM;
        let aim = chest_rot.transpose().transform_vector3(gesture.aim);
        let aim_target = Vec3::new(0.090, 0.405, 0.036)
            + aim * mix(0.469, 0.396, gesture.recoil)
            + if side < 0.0 {
                Vec3::new(-0.105, -0.037, 0.0) - aim * 0.055
            } else {
                Vec3::ZERO
            };
        let wound = Vec3::new(side * 0.235, 0.316, if side > 0.0 { -0.065 } else { 0.259 });
        let punched = if side > 0.0 {
            Vec3::new(0.058, 0.398, 0.468)
        } else {
            Vec3::new(-0.235, 0.294, 0.205)
        };
        let pushed = Vec3::new(side * 0.145, 0.402, 0.560 - 0.065 * gesture.strike);
        let vehicle_target = Vec3::new(side * 0.390, 0.265, 0.185);
        let stroke = (gesture.swim_phase + i as f32 * PI).sin();
        let swim_target = Vec3::new(
            side * (0.390 + 0.105 * stroke),
            0.370 + 0.155 * stroke,
            0.300 - 0.310 * stroke,
        );
        let action = gesture
            .weight
            .max(gesture.windup)
            .max(gesture.strike)
            .max(gesture.push)
            .max(vehicle)
            .max(gesture.swim);
        if action > 0.0 {
            let target = wrist
                .lerp(aim_target, gesture.weight)
                .lerp(wound, gesture.windup)
                .lerp(punched, gesture.strike)
                .lerp(pushed, gesture.push)
                .lerp(vehicle_target, vehicle)
                .lerp(swim_target, gesture.swim);
            let hint = Vec3::new(side * 0.74, -0.66, 0.0);
            let (new_elbow, new_wrist) = solve_limb(shoulder, target, hint, UPPER_ARM, FOREARM);
            // Blend directions (not positions) to preserve bone lengths while bringing the elbow out.
            let upper = (elbow - shoulder)
                .lerp(new_elbow - shoulder, action)
                .normalize_or_zero();
            let lower = (wrist - elbow)
                .lerp(new_wrist - new_elbow, action)
                .normalize_or_zero();
            elbow = shoulder + upper * UPPER_ARM;
            wrist = elbow + lower * FOREARM;
        }
        if long_sleeve {
            rig.bone(torso, shoulder, elbow, sleeve_width, sleeve_width, look.top);
            rig.bone(
                torso,
                elbow,
                wrist,
                sleeve_width * 0.81,
                sleeve_width * 0.80,
                look.top,
            );
        } else {
            let cuff = shoulder.lerp(elbow, 0.63);
            rig.bone(torso, shoulder, cuff, sleeve_width, 0.142, look.top);
            rig.bone(torso, cuff, elbow, 0.100, 0.104, look.skin);
            rig.bone(torso, elbow, wrist, 0.083, 0.094, look.skin);
        }
        let hand = (wrist - elbow).normalize_or_zero();
        rig.bone(torso, wrist, wrist + hand * 0.071, 0.096, 0.105, look.skin);
    }

    if stopped {
        // Seat the falling rig on the floor using all visible sections, not just the root or shoes.
        let mut min_y = f32::INFINITY;
        for (i, batch) in batches.iter().enumerate() {
            for instance in &batch[start[i]..] {
                min_y = min_y.min(bounds[i].min_y(instance.m));
            }
        }
        let lift = ground_y + SOLE_CLEARANCE - min_y;
        for (i, batch) in batches.iter_mut().enumerate() {
            for instance in &mut batch[start[i]..] {
                instance.m.w_axis.y += lift;
            }
        }
    }

    let shadow_center = pose.pos.with_y(ground_y + SHADOW_LIFT)
        + facing.transform_vector3(Vec3::NEG_Z * 0.54 * fall + drag);
    let shadow = Mat4::from_translation(shadow_center)
        * facing
        * Mat4::from_scale(Vec3::new(
            0.92 + height * 0.25 + 0.18 * horror,
            1.0,
            0.89 + fall * 1.44 + height * 0.25 + 0.12 * horror,
        ));
    Instance::decal(shadow, [1.0, 1.0, 1.0, 0.74 / (1.0 + 0.95 * height)])
}

fn shade(color: [f32; 4], scale: f32) -> [f32; 4] {
    [
        color[0] * scale,
        color[1] * scale,
        color[2] * scale,
        color[3],
    ]
}

pub const PED_CIV: u8 = 0;
pub const PED_CAT: u8 = 1;
pub const PED_DOG: u8 = 2;
pub const PED_GANG: u8 = 3;

#[derive(Clone)]
pub struct Ped {
    pub kind: u8,
    pub pos: Vec3,
    pub yaw: f32,
    pub vel: Vec3,
    pub color: [f32; 4],
    pub panic: f32,
    pub dead: bool,
    pub dead_t: f32,
    pub anim: f32,
    /// Shared simulation time used for traffic lights; main may synchronize it each frame.
    pub sim_time: f32,
    /// Optional anchor for wandering, gang territory, or an apartment door.
    pub home: Option<Vec3>,
    /// Apartment buildings have kind 3; `Some` enables periodic emergence.
    pub home_building: Option<usize>,
    /// An apartment resident is hidden while indoors and cannot collide with the building.
    pub indoors: bool,
    pub target: Vec3,
    pub wait: f32,
    pub seed: u32,
    pub hp: f32,
    /// Legacy melee timer retained for the existing gang controller.
    pub attack_cd: f32,
    pub gang_alert: bool,
    pub armed: bool,
    pub hostile: bool,
    pub aggression: f32,
    pub melee_cooldown: f32,
    pub fire_cooldown: f32,
    pub stagger: f32,
    /// Current rig action; simulation controllers may replace it for vehicle transitions.
    pub action: CharacterAction,
    gait_phase: f32,
    action_elapsed: f32,
    action_duration: f32,
    residence_cooldown: f32,
    residence_away: f32,
    returning_home: bool,
    stuck_time: f32,
    last_pos: Vec3,
}

const CLOTHES: [u32; 16] = [
    0x3a5f8a, 0x8a3a3a, 0x3f7a4a, 0x777777, 0xb0a060, 0x6a4a8a, 0x2f3d4f, 0xc07040, 0x506070,
    0x9a9a8a, 0xc8b7a2, 0x435f47, 0x734b62, 0x293b52, 0xa34f32, 0x596166,
];
const SKIN_TONES: [[f32; 4]; 6] = [
    [0.90, 0.68, 0.52, 1.0],
    [0.76, 0.52, 0.36, 1.0],
    [0.58, 0.36, 0.24, 1.0],
    [0.42, 0.25, 0.17, 1.0],
    [0.96, 0.78, 0.62, 1.0],
    [0.68, 0.46, 0.32, 1.0],
];
const HAIR_COLORS: [[f32; 4]; 8] = [
    [0.018, 0.014, 0.012, 1.0],
    [0.055, 0.030, 0.016, 1.0],
    [0.16, 0.082, 0.032, 1.0],
    [0.38, 0.22, 0.085, 1.0],
    [0.62, 0.48, 0.27, 1.0],
    [0.32, 0.12, 0.055, 1.0],
    [0.11, 0.12, 0.14, 1.0],
    [0.72, 0.69, 0.63, 1.0],
];
const MELEE_DURATION: f32 = 0.62;
const FIRE_DURATION: f32 = 0.42;
const STAGGER_DURATION: f32 = 0.45;

pub fn build_meshes(r: &mut Renderer, device: &wgpu::Device) -> PedMeshes {
    let mut clothes = MeshBuilder::new();
    let mut skin = MeshBuilder::new();
    let white = [1.0, 1.0, 1.0, 0.0];
    let shoe = [0.1, 0.1, 0.11, 0.0];
    // legs
    for sx in [-1.0f32, 1.0] {
        clothes.box3(
            Vec3::new(sx * 0.11, 0.42, 0.0),
            Vec3::new(0.16, 0.78, 0.18),
            A::TEX_WHITE,
            1.0,
            white,
        );
        clothes.box3(
            Vec3::new(sx * 0.11, 0.05, 0.03),
            Vec3::new(0.17, 0.1, 0.26),
            A::TEX_WHITE,
            1.0,
            shoe,
        );
    }
    // torso
    clothes.box3(
        Vec3::new(0.0, 1.12, 0.0),
        Vec3::new(0.44, 0.6, 0.26),
        A::TEX_WHITE,
        1.0,
        white,
    );
    // arms
    for sx in [-1.0f32, 1.0] {
        clothes.box3(
            Vec3::new(sx * 0.29, 1.12, 0.0),
            Vec3::new(0.12, 0.54, 0.16),
            A::TEX_WHITE,
            1.0,
            white,
        );
    }
    // neck + head + hair
    skin.box3(
        Vec3::new(0.0, 1.45, 0.0),
        Vec3::new(0.12, 0.12, 0.12),
        A::TEX_WHITE,
        1.0,
        [0.7, 0.53, 0.4, 0.0],
    );
    skin.blob(
        Vec3::new(0.0, 1.58, 0.01),
        Vec3::new(0.145, 0.16, 0.14),
        7,
        A::TEX_WHITE,
        [0.78, 0.6, 0.46, 0.0],
    );
    skin.blob(
        Vec3::new(0.0, 1.66, -0.015),
        Vec3::new(0.15, 0.1, 0.145),
        9,
        A::TEX_WHITE,
        [0.09, 0.07, 0.06, 0.0],
    );

    let rig = rig_meshes();
    let section_bounds = std::array::from_fn(|i| Bounds::from_mesh(&rig[i]));
    let sections = std::array::from_fn(|i| r.add_mesh(device, &rig[i]));
    let mut shadow = MeshBuilder::new();
    let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    shadow.quad(
        Vec3::new(-0.5, 0.0, -0.5),
        Vec3::new(0.5, 0.0, -0.5),
        Vec3::new(0.5, 0.0, 0.5),
        Vec3::new(-0.5, 0.0, 0.5),
        Vec3::Y,
        uv,
        WHITE,
        A::TEX_SHADOW,
    );

    let mut cat = MeshBuilder::new();
    let uv = [[0.03, 0.97], [0.97, 0.97], [0.97, 0.03], [0.03, 0.03]];
    let w = 0.62;
    let h = 0.5;
    for yaw in [0.0f32, std::f32::consts::FRAC_PI_2] {
        let m = Mat4::from_rotation_y(yaw);
        let p = |x: f32, y: f32| m.transform_point3(Vec3::new(x, y, 0.0));
        cat.quad(
            p(-w, 0.0),
            p(w, 0.0),
            p(w, h),
            p(-w, h),
            Vec3::new(yaw.sin(), 0.0, yaw.cos()),
            uv,
            [1.0, 1.0, 1.0, 0.0],
            A::TEX_CAT,
        );
    }
    let mut dog = MeshBuilder::new();
    let dw = 1.0;
    let dh = 0.72;
    for yaw in [0.0f32, std::f32::consts::FRAC_PI_2] {
        let m = Mat4::from_rotation_y(yaw);
        let p = |x: f32, y: f32| m.transform_point3(Vec3::new(x, y, 0.0));
        dog.quad(
            p(-dw, 0.0),
            p(dw, 0.0),
            p(dw, dh),
            p(-dw, dh),
            Vec3::new(yaw.sin(), 0.0, yaw.cos()),
            uv,
            [1.0, 1.0, 1.0, 0.0],
            A::TEX_DOG,
        );
    }

    PedMeshes {
        clothes: r.add_mesh(device, &clothes),
        skin: r.add_mesh(device, &skin),
        cat: r.add_mesh(device, &cat),
        dog: r.add_mesh(device, &dog),
        sections,
        section_bounds,
        shadow: r.add_mesh(device, &shadow),
    }
}

impl Ped {
    pub fn new(kind: u8, pos: Vec3, rng: &mut Rng) -> Ped {
        let hex = CLOTHES[(rng.next() as usize) % CLOTHES.len()];
        let r = ((hex >> 16) & 255) as f32 / 255.0;
        let g = ((hex >> 8) & 255) as f32 / 255.0;
        let b = (hex & 255) as f32 / 255.0;
        let color = [
            crate::gfx::ui::srgb_to_linear(r),
            crate::gfx::ui::srgb_to_linear(g),
            crate::gfx::ui::srgb_to_linear(b),
            1.0,
        ];
        let target = pos + Vec3::new(rng.range(-8.0, 8.0), 0.0, rng.range(-8.0, 8.0));
        let gang = kind == PED_GANG;
        Ped {
            kind,
            pos,
            yaw: rng.range(0.0, 6.28),
            vel: Vec3::ZERO,
            color,
            panic: 0.0,
            dead: false,
            dead_t: 0.0,
            anim: rng.range(0.0, 6.0),
            sim_time: 0.0,
            home: Some(pos),
            home_building: None,
            indoors: false,
            target,
            wait: 0.0,
            seed: rng.next(),
            hp: if kind == PED_CIV {
                60.0
            } else if gang {
                120.0
            } else {
                30.0
            },
            attack_cd: 0.0,
            gang_alert: false,
            armed: gang,
            hostile: false,
            aggression: if gang { 0.78 } else { 0.02 },
            melee_cooldown: 0.0,
            fire_cooldown: 0.0,
            stagger: 0.0,
            action: CharacterAction::None,
            gait_phase: 0.0,
            action_elapsed: 0.0,
            action_duration: 0.0,
            residence_cooldown: 0.0,
            residence_away: 0.0,
            returning_home: false,
            stuck_time: 0.0,
            last_pos: pos,
        }
    }

    /// Spawn an apartment resident outside the door, never inside its collider.
    pub fn new_at_apartment_door(
        kind: u8,
        building_index: usize,
        world: &World,
        rng: &mut Rng,
    ) -> Option<Ped> {
        let building = world.buildings.get(building_index)?;
        if kind != PED_CIV || building.kind != 3 {
            return None;
        }
        let mut outward = (building.door - building.center()).normalize_or_zero();
        if outward.length_squared() < 0.5 {
            outward = Vec2::Y;
        }
        let spawn = Vec3::new(
            building.door.x + outward.x * 2.8,
            0.0,
            building.door.y + outward.y * 2.8,
        );
        let spawn = spawn.with_y(world.ground_height(spawn.x, spawn.z));
        if world.building_at(spawn.xz()).is_some()
            || world.water_at(spawn.xz()).is_some()
            || world.in_water(spawn)
        {
            return None;
        }
        let mut ped = Ped::new(kind, spawn, rng);
        ped.home = Some(spawn);
        ped.home_building = Some(building_index);
        ped.residence_cooldown = rng.range(8.0, 18.0);
        ped.wait = rng.range(1.0, 5.0);
        ped.target = spawn + Vec3::new(outward.x * 7.0, 0.0, outward.y * 7.0);
        Some(ped)
    }

    /// Descriptive alias for callers that distinguish residents from street spawns.
    pub fn spawn_at_apartment_door(
        kind: u8,
        building_index: usize,
        world: &World,
        rng: &mut Rng,
    ) -> Option<Ped> {
        Self::new_at_apartment_door(kind, building_index, world, rng)
    }

    pub fn home_point(&self) -> Option<Vec3> {
        self.home
    }

    /// Place the resident outside again and start a new errand.
    pub fn leave_home(&mut self, world: &World, rng: &mut Rng) {
        let Some(home) = self.home else { return };
        self.pos = home.with_y(world.ground_height(home.x, home.z));
        self.vel = Vec3::ZERO;
        self.indoors = false;
        self.returning_home = false;
        self.residence_cooldown = rng.range(18.0, 40.0);
        self.residence_away = 0.0;
        self.stuck_time = 0.0;
        self.last_pos = self.pos;
        self.action = CharacterAction::None;
        if let Some(index) = self.home_building {
            if let Some(building) = world.buildings.get(index) {
                let mut outward = (building.door - building.center()).normalize_or_zero();
                if outward.length_squared() < 0.5 {
                    outward = Vec2::Y;
                }
                self.yaw = outward.x.atan2(outward.y);
                self.target = self.pos + Vec3::new(outward.x * 9.0, 0.0, outward.y * 9.0);
                self.wait = rng.range(0.5, 2.5);
                return;
            }
        }
        let forward = Vec3::new(self.yaw.sin(), 0.0, self.yaw.cos());
        self.target = self.pos + forward * 8.0;
        self.wait = rng.range(0.5, 2.5);
    }

    pub fn return_home(&mut self) {
        let Some(home) = self.home else { return };
        self.target = home;
        self.returning_home = true;
        self.wait = 0.0;
    }

    fn tick_residence(&mut self, dt: f32, world: &World, rng: &mut Rng) {
        if self.home_building.is_none() || self.dead {
            return;
        }
        if self.indoors {
            self.residence_cooldown -= dt;
            if self.residence_cooldown <= 0.0 {
                self.leave_home(world, rng);
            }
            return;
        }
        self.residence_cooldown = (self.residence_cooldown - dt).max(0.0);
        self.residence_away += dt;
        if let Some(home) = self.home {
            let distance = horizontal(self.pos - home).length();
            if self.returning_home && distance < 2.3 {
                self.indoors = true;
                self.residence_cooldown = rng.range(14.0, 48.0);
                self.vel = Vec3::ZERO;
                self.action = CharacterAction::None;
                return;
            }
            let away_limit = 28.0 + (self.seed % 38) as f32;
            if !self.hostile
                && self.panic <= 0.0
                && self.residence_cooldown <= 0.0
                && self.residence_away > away_limit
            {
                self.return_home();
            }
        }
    }

    pub fn eye(&self) -> Vec3 {
        self.pos
            + Vec3::new(
                0.0,
                if self.kind == PED_CIV || self.kind == PED_GANG {
                    1.55
                } else {
                    0.4
                },
                0.0,
            )
    }

    pub fn radius(&self) -> f32 {
        if self.kind == PED_CIV || self.kind == PED_GANG {
            0.34
        } else {
            0.4
        }
    }

    pub fn arm(&mut self) {
        self.armed = true;
        self.aggression = self.aggression.max(0.35);
    }

    /// Arm humans in the world's explicit danger zone without making peaceful NPCs hostile.
    /// Returns true when the ped is in the zone and eligible.
    pub fn refresh_danger_stance(&mut self, world: &World) -> bool {
        if self.dead
            || !matches!(self.kind, PED_CIV | PED_GANG)
            || !world.in_danger_zone(self.pos.xz())
        {
            return false;
        }
        self.arm();
        if self.kind == PED_GANG {
            self.hostile = true;
        }
        true
    }

    pub fn disarm(&mut self) {
        self.armed = false;
        self.hostile = false;
        self.fire_cooldown = 0.0;
        if matches!(
            self.action,
            CharacterAction::Shoot { .. } | CharacterAction::Aim { .. }
        ) {
            self.action = CharacterAction::None;
        }
    }

    pub fn start_melee(&mut self) -> bool {
        if self.dead || self.stagger > 0.0 || self.melee_cooldown > 0.0 {
            return false;
        }
        self.hostile = true;
        self.aggression = self.aggression.max(0.65);
        self.melee_cooldown = MELEE_DURATION;
        self.attack_cd = MELEE_DURATION;
        self.action = CharacterAction::Melee { progress: 0.0 };
        true
    }

    pub fn start_fire(&mut self) -> bool {
        if !self.can_fire() {
            return false;
        }
        self.fire_cooldown = FIRE_DURATION;
        self.action = CharacterAction::Shoot { progress: 0.0 };
        true
    }

    pub fn can_fire(&self) -> bool {
        self.armed && self.hostile && !self.dead && self.fire_cooldown <= 0.0 && self.stagger <= 0.0
    }

    pub fn apply_stagger(&mut self, duration: f32) {
        if self.dead || !duration.is_finite() {
            return;
        }
        self.stagger = self.stagger.max(duration.clamp(0.0, STAGGER_DURATION));
        self.action = CharacterAction::Push { progress: 0.0 };
        self.melee_cooldown = self.melee_cooldown.max(0.18);
    }

    /// A shove/damage response: peaceful citizens become hostile after sufficient provocation.
    pub fn provoke(&mut self, amount: f32) {
        if self.dead || self.kind == PED_CAT || self.kind == PED_DOG || !amount.is_finite() {
            return;
        }
        self.aggression = (self.aggression + amount.max(0.0)).clamp(0.0, 1.0);
        if self.aggression >= 0.55 {
            self.hostile = true;
        }
    }

    pub fn calm(&mut self) {
        self.hostile = false;
        self.aggression = self.aggression.min(0.2);
        self.gang_alert = false;
    }

    pub fn start_vehicle_transition(&mut self, entering: bool) {
        if self.dead {
            return;
        }
        self.action_elapsed = 0.0;
        self.action_duration = 0.85;
        self.action = if entering {
            CharacterAction::EnterVehicle { progress: 0.0 }
        } else {
            CharacterAction::ExitVehicle { progress: 0.0 }
        };
        self.vel = Vec3::ZERO;
    }

    pub fn tick_combat(&mut self, dt: f32) {
        let dt = dt.max(0.0);
        // Accept the old controller writing attack_cd directly.
        if self.melee_cooldown <= 0.0 && self.attack_cd > 0.0 {
            self.melee_cooldown = self.attack_cd;
        }
        self.attack_cd = (self.attack_cd - dt).max(0.0);
        self.melee_cooldown = (self.melee_cooldown - dt).max(0.0);
        self.fire_cooldown = (self.fire_cooldown - dt).max(0.0);
        self.stagger = (self.stagger - dt).max(0.0);
        if !self.hostile {
            self.aggression = (self.aggression - dt * 0.035).max(0.0);
        }
        match self.action {
            CharacterAction::Melee { .. } => {
                self.action = CharacterAction::Melee {
                    progress: 1.0 - self.melee_cooldown / MELEE_DURATION,
                };
                if self.melee_cooldown <= 0.0 {
                    self.action = CharacterAction::None;
                }
            }
            CharacterAction::Shoot { .. } => {
                self.action = CharacterAction::Shoot {
                    progress: 1.0 - self.fire_cooldown / FIRE_DURATION,
                };
                if self.fire_cooldown <= 0.0 {
                    self.action = CharacterAction::None;
                }
            }
            CharacterAction::Push { .. } => {
                self.action = CharacterAction::Push {
                    progress: 1.0 - self.stagger / STAGGER_DURATION,
                };
                if self.stagger <= 0.0 {
                    self.action = CharacterAction::None;
                }
            }
            CharacterAction::EnterVehicle { .. } | CharacterAction::ExitVehicle { .. } => {
                self.action_elapsed += dt;
                let progress =
                    (self.action_elapsed / self.action_duration.max(0.001)).clamp(0.0, 1.0);
                self.action = match self.action {
                    CharacterAction::EnterVehicle { .. } => {
                        CharacterAction::EnterVehicle { progress }
                    }
                    CharacterAction::ExitVehicle { .. } => {
                        CharacterAction::ExitVehicle { progress }
                    }
                    _ => CharacterAction::None,
                };
                if progress >= 1.0 {
                    self.action = CharacterAction::None;
                }
            }
            _ => {}
        }
    }

    pub fn run_over(&mut self) {
        if self.dead {
            return;
        }
        self.dead = true;
        self.dead_t = 0.0;
        self.vel = Vec3::ZERO;
        self.hostile = false;
        self.action = CharacterAction::None;
    }

    pub fn damage(&mut self, d: f32) -> bool {
        if self.dead || !d.is_finite() {
            return false;
        }
        self.hp -= d.max(0.0);
        self.panic = 8.0;
        self.provoke(d.max(0.0) * 0.055);
        if self.kind == PED_GANG {
            self.hostile = true;
        }
        if self.hp <= 0.0 {
            self.run_over();
            return true;
        }
        false
    }

    fn pick_target(&mut self, world: &World, rng: &mut Rng) {
        let anchor = self.home.map_or(self.pos, |home| home);
        let rad = if self.kind == PED_CIV {
            rng.range(4.0, 20.0)
        } else {
            rng.range(2.0, 9.0)
        };
        let mut fallback = anchor + Vec3::new(rad, 0.0, 0.0);
        for _ in 0..16 {
            let a = rng.range(0.0, TAU);
            let radius = rad * rng.range(0.55, 1.0);
            let candidate = anchor + Vec3::new(a.cos() * radius, 0.0, a.sin() * radius);
            fallback = candidate;
            if world.building_at(candidate.xz()).is_none()
                && world.water_at(candidate.xz()).is_none()
                && !world.in_water(candidate)
            {
                self.target = candidate.with_y(world.ground_height(candidate.x, candidate.z));
                self.wait = rng.range(0.5, 3.0);
                self.returning_home = false;
                return;
            }
        }
        self.target = fallback.with_y(world.ground_height(fallback.x, fallback.z));
        self.wait = rng.range(0.5, 3.0);
        self.returning_home = false;
    }

    /// Swept steering with wall sliding, water avoidance, and crosswalk signal compliance.
    pub fn steer(&mut self, dt: f32, world: &mut World, direction: Vec3, speed: f32) {
        let dt = dt.max(0.0);
        if dt <= 0.0 || self.dead {
            return;
        }
        let direction = horizontal(direction).normalize_or_zero();
        let red_light = direction.length_squared() > 0.01
            && (matches!(
                world.traffic_signal(self.pos.xz(), self.sim_time),
                Some(SignalState::Stop)
            ) || matches!(
                world.traffic_signal((self.pos + direction * 1.25).xz(), self.sim_time),
                Some(SignalState::Stop)
            ));
        let stagger_factor = if self.stagger > 0.0 { 0.30 } else { 1.0 };
        let desired = if red_light {
            Vec3::ZERO
        } else {
            direction * speed.max(0.0) * stagger_factor
        };
        self.vel += (desired - self.vel) * (dt * 8.0).min(1.0);
        let previous = self.pos;
        let was_in_water = world.in_water(previous);
        let attempted = horizontal(self.vel) * dt;
        let mut delta = avoid_water_delta(world, previous, attempted);
        if !was_in_water && (delta - attempted).length_squared() > 1e-10 {
            self.vel = delta / dt;
        }
        let before = self.vel;
        if let Some(normal) = earliest_building_normal(world, previous, delta, self.radius()) {
            let n = Vec3::new(normal.x, 0.0, normal.y).normalize_or_zero();
            self.vel -= n * self.vel.dot(n).min(0.0);
            delta = avoid_water_delta(world, previous, horizontal(self.vel) * dt);
        }
        let radius = self.radius();
        let hit = world.move_circle(&mut self.pos, delta, radius);
        world.clamp_point(&mut self.pos);
        if let Some(normal) = hit {
            let n = Vec3::new(normal.x, 0.0, normal.y).normalize_or_zero();
            // Remove only the inward component; preserve tangential sliding along the wall.
            let into = self.vel.dot(n).min(0.0);
            self.vel -= n * into;
            if before.length_squared() > 0.01 && self.vel.length_squared() < 0.01 {
                let tangent = Vec3::new(-n.z, 0.0, n.x);
                self.vel = tangent * tangent.dot(horizontal(direction)).max(0.0) * speed.max(0.0);
            }
        }
        if world.in_water(self.pos) {
            if let Some(zone) = world.water_zone_at(self.pos.xz()) {
                self.pos.y = zone.surface - 0.42;
            }
        } else {
            self.pos.y = world.ground_height(self.pos.x, self.pos.z);
        }
        if self.vel.length_squared() > 0.04 {
            self.yaw = self.vel.x.atan2(self.vel.z);
        }
        let traveled = horizontal(self.pos - previous).length();
        self.gait_phase = advance_gait(self.gait_phase, traveled, self.vel.length());
        self.last_pos = self.pos;
    }

    /// Separation-aware variant for dense sidewalks. `nearby` contains other ped positions.
    pub fn steer_separated(
        &mut self,
        dt: f32,
        world: &mut World,
        direction: Vec3,
        speed: f32,
        nearby: &[Vec3],
    ) {
        let mut adjusted = horizontal(direction);
        for &other in nearby {
            let away = horizontal(self.pos - other);
            let distance = away.length();
            if distance > 0.001 && distance < 1.25 {
                adjusted += away / distance * (1.25 - distance) * 1.8;
            }
        }
        self.steer(dt, world, adjusted, speed);
    }

    pub fn update(&mut self, dt: f32, world: &mut World, threat: Option<Vec3>, rng: &mut Rng) {
        let dt = dt.max(0.0);
        self.sim_time += dt;
        self.anim += dt;
        self.tick_combat(dt);
        if self.dead {
            self.dead_t += dt;
            return;
        }
        if self.indoors {
            self.tick_residence(dt, world, rng);
            return;
        }
        self.tick_residence(dt, world, rng);
        if self.indoors {
            return;
        }
        if self.gang_alert {
            self.hostile = true;
            self.aggression = self.aggression.max(0.8);
        }
        if threat.is_none() && self.panic <= 0.0 && self.kind != PED_GANG {
            self.aggression = (self.aggression - dt * 0.06).max(0.0);
            if self.aggression < 0.15 {
                self.hostile = false;
            }
        }
        let in_water = world.in_water(self.pos);
        let mut speed: f32 = if self.kind == PED_CIV { 1.35 } else { 1.1 };
        let mut move_dir = Vec3::ZERO;
        if self.hostile {
            if let Some(target) = threat {
                let to = target - self.pos;
                let distance = horizontal(to).length();
                move_dir = horizontal(to).normalize_or_zero();
                speed = 3.5;
                if self.armed && distance > 11.0 {
                    speed = 4.1;
                } else if self.armed && distance <= 11.0 {
                    move_dir = Vec3::ZERO;
                    speed = 0.0;
                }
                if distance < 1.55 {
                    move_dir = Vec3::ZERO;
                    speed = 0.0;
                }
                if self.hostile && self.refresh_danger_stance(world) {
                    self.aggression = self.aggression.max(0.65);
                }
            } else {
                speed *= 0.65;
            }
        } else if self.panic > 0.0 {
            self.panic -= dt;
            speed = if self.kind == PED_CIV { 5.0 } else { 4.2 };
            if let Some(t) = threat {
                let away = self.pos - t;
                move_dir = horizontal(away).normalize_or_zero();
            }
            if move_dir == Vec3::ZERO {
                let a = (self.seed % 1000) as f32;
                move_dir = Vec3::new(a.cos(), 0.0, a.sin());
            }
            if self.panic <= 0.0 && self.home_building.is_none() {
                self.home = Some(self.pos);
                self.pick_target(world, rng);
            }
        } else {
            self.wait -= dt;
            let to = self.target - self.pos;
            let d = horizontal(to).length();
            if !self.returning_home && (d < 1.2 || self.wait <= -7.0) {
                self.pick_target(world, rng);
            }
            move_dir = horizontal(to).normalize_or_zero();
            if self.returning_home && d < 1.6 {
                move_dir = Vec3::ZERO;
            } else if self.wait > 0.0 && d > 2.0 {
                move_dir = Vec3::ZERO;
            }
        }
        if in_water {
            speed = speed.min(1.8);
            move_dir = horizontal(move_dir).normalize_or_zero();
        }
        self.steer(dt, world, move_dir, speed);
        let moved = horizontal(self.pos - self.last_pos).length();
        if move_dir.length_squared() > 0.05 && moved < 0.008 && !in_water {
            self.stuck_time += dt;
        } else {
            self.stuck_time = 0.0;
        }
        if self.stuck_time > 1.35 {
            self.stuck_time = 0.0;
            self.vel *= 0.25;
            if self.returning_home {
                let side = Vec3::new(-move_dir.z, 0.0, move_dir.x);
                self.target = self.pos + side * 3.0;
            } else {
                self.pick_target(world, rng);
            }
        }
        // Keep animals from wandering too far, without moving their anchor into a building.
        if matches!(self.kind, PED_CAT | PED_DOG) {
            if let Some(home) = self.home {
                if horizontal(self.pos - home).length() > 26.0 {
                    self.home = Some(self.pos);
                    self.pick_target(world, rng);
                }
            }
        }
        if self.melee_cooldown <= 0.0 && self.fire_cooldown <= 0.0 && self.stagger <= 0.0 {
            if in_water {
                self.action = CharacterAction::Swim {
                    phase: self.gait_phase,
                };
            } else if !matches!(
                self.action,
                CharacterAction::EnterVehicle { .. } | CharacterAction::ExitVehicle { .. }
            ) {
                self.action = if self.armed && self.hostile {
                    if let Some(target) = threat {
                        CharacterAction::Aim {
                            direction: (target + Vec3::Y * 1.2 - self.eye()).normalize_or_zero(),
                            weight: 0.68,
                            recoil: 0.0,
                        }
                    } else {
                        CharacterAction::Aim {
                            direction: Vec3::new(self.yaw.sin(), 0.0, self.yaw.cos()),
                            weight: 0.45,
                            recoil: 0.0,
                        }
                    }
                } else {
                    CharacterAction::None
                };
            }
        }
    }

    pub fn panic_now(&mut self) {
        self.panic = 9.0;
        self.provoke(0.12);
    }
}

pub fn build(peds: &[Ped], meshes: &PedMeshes, draw: &mut DrawData, eye: Vec3) {
    let mut cats: Vec<Instance> = Vec::new();
    let mut dogs: Vec<Instance> = Vec::new();
    let mut rigs = CharacterBatch::default();
    for p in peds {
        if p.indoors {
            continue;
        }
        match p.kind {
            PED_CAT | PED_DOG => {
                let m = Mat4::from_translation(p.pos) * Mat4::from_rotation_y(p.yaw);
                let instance = Instance::new(m, [1.0, 1.0, 1.0, 1.0]).alpha_test();
                if p.kind == PED_CAT {
                    cats.push(instance);
                } else {
                    dogs.push(instance);
                }
            }
            _ => {
                let bottom = [p.color[0] * 0.42, p.color[1] * 0.46, p.color[2] * 0.53, 1.0];
                let skin = SKIN_TONES[(p.seed as usize) % SKIN_TONES.len()];
                let hair_color = HAIR_COLORS[((p.seed >> 3) as usize) % HAIR_COLORS.len()];
                let hat = if p.seed % 13 == 0 {
                    Some([0.035, 0.045, 0.065, 1.0])
                } else {
                    None
                };
                let mut appearance = Appearance {
                    top: p.color,
                    bottom,
                    skin,
                    hat,
                    top_style: (p.seed % 3) as u8,
                    bottom_style: ((p.seed >> 2) % 3) as u8,
                    hair_style: ((p.seed >> 5) % 4) as u8,
                    hair_color,
                    horror: 0.0,
                    eye_color: [0.12, 0.09, 0.075, 1.0],
                };
                if p.kind == PED_CIV && p.seed % 257 == 0 {
                    appearance = Appearance::horror();
                }
                rigs.push(
                    CharacterPose {
                        pos: p.pos,
                        yaw: p.yaw,
                        velocity: p.vel,
                        gait_phase: p.gait_phase,
                        idle_time: p.anim,
                        airborne: None,
                        action: p.action,
                        death_time: p.dead.then_some(p.dead_t),
                    },
                    appearance,
                );
            }
        }
    }
    rigs.draw(meshes, draw);
    draw.push_opaque(meshes.cat, cats);
    draw.push_opaque(meshes.dog, dogs);
    let _ = eye;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(action: CharacterAction, look: Appearance) -> [Vec<Instance>; SECTION_COUNT] {
        let meshes = rig_meshes();
        let bounds = std::array::from_fn(|i| Bounds::from_mesh(&meshes[i]));
        let mut batches: [Vec<Instance>; SECTION_COUNT] = std::array::from_fn(|_| Vec::new());
        build_character_rig(
            CharacterPose {
                action,
                ..CharacterPose::default()
            },
            look,
            &bounds,
            &mut batches,
        );
        batches
    }

    #[test]
    fn hairstyles_have_distinct_geometry_and_tint() {
        let meshes = rig_meshes();
        let short = Bounds::from_mesh(&meshes[Section::Hair as usize]);
        let long = Bounds::from_mesh(&meshes[Section::LongHair as usize]);
        let mohawk = Bounds::from_mesh(&meshes[Section::Mohawk as usize]);
        assert!(long.half.y > short.half.y * 1.5);
        assert!(mohawk.center.y + mohawk.half.y > short.center.y + short.half.y);

        let hair_color = [0.31, 0.17, 0.08, 1.0];
        for style in [HAIR_SHORT, HAIR_LONG, HAIR_MOHAWK, HAIR_BALD] {
            let look = Appearance {
                hair_style: style,
                hair_color,
                ..Appearance::default()
            };
            let batches = render(CharacterAction::None, look);
            let count = batches[Section::Hair as usize].len()
                + batches[Section::LongHair as usize].len()
                + batches[Section::Mohawk as usize].len();
            assert_eq!(count, if style == HAIR_BALD { 0 } else { 1 });
            if count != 0 {
                let instance = batches[Section::Hair as usize]
                    .first()
                    .or_else(|| batches[Section::LongHair as usize].first())
                    .or_else(|| batches[Section::Mohawk as usize].first());
                assert_eq!(instance.map(|item| item.tint), Some(hair_color));
            }
        }
    }

    #[test]
    fn every_action_builds_a_finite_articulated_pose() {
        let actions = [
            CharacterAction::None,
            CharacterAction::Aim {
                direction: Vec3::new(0.3, 0.1, 1.0),
                weight: 0.8,
                recoil: 0.2,
            },
            CharacterAction::Melee { progress: 0.35 },
            CharacterAction::Push { progress: 0.40 },
            CharacterAction::EnterVehicle { progress: 0.50 },
            CharacterAction::ExitVehicle { progress: 0.50 },
            CharacterAction::Swim { phase: 1.7 },
            CharacterAction::Shoot { progress: 0.20 },
        ];
        for action in actions {
            let batches = render(action, Appearance::default());
            assert!(batches[Section::Block as usize].len() >= 4);
            for batch in &batches {
                for instance in batch {
                    assert!(instance.m.is_finite());
                }
            }
        }
        let facing = Mat4::IDENTITY;
        assert!(Gesture::sample(CharacterAction::Push { progress: 0.4 }, facing, 1.0).push > 0.0);
        assert!(
            Gesture::sample(CharacterAction::EnterVehicle { progress: 0.5 }, facing, 1.0).enter
                > 0.0
        );
        assert!(
            Gesture::sample(CharacterAction::ExitVehicle { progress: 0.5 }, facing, 1.0).exit > 0.0
        );
        assert!(Gesture::sample(CharacterAction::Swim { phase: 2.0 }, facing, 1.0).swim > 0.0);
        assert!(Gesture::sample(CharacterAction::Shoot { progress: 0.2 }, facing, 1.0).shoot > 0.0);
    }

    #[test]
    fn swept_circle_detects_fast_crossing_and_misses_parallel_paths() {
        let Some((time, normal)) = circle_aabb_sweep(
            Vec2::new(-50.0, 0.5),
            Vec2::new(100.0, 0.0),
            0.25,
            Vec2::ZERO,
            Vec2::ONE,
        ) else {
            panic!("fast crossing should hit");
        };
        assert!((time - 0.4975).abs() < 0.001);
        assert_eq!(normal, Vec2::NEG_X);
        assert!(circle_aabb_sweep(
            Vec2::new(-5.0, 2.0),
            Vec2::new(10.0, 0.0),
            0.25,
            Vec2::ZERO,
            Vec2::ONE,
        )
        .is_none());
    }

    #[test]
    fn combat_transitions_respect_cooldowns_and_provocation() {
        let mut rng = Rng::new(7);
        let mut ped = Ped::new(PED_CIV, Vec3::ZERO, &mut rng);
        ped.arm();
        assert!(!ped.can_fire());
        ped.provoke(0.60);
        assert!(ped.hostile);
        assert!(ped.start_fire());
        assert!(!ped.can_fire());
        ped.tick_combat(FIRE_DURATION + 0.01);
        assert!(ped.can_fire());
        ped.disarm();
        assert!(!ped.armed);
        assert!(!ped.hostile);
        assert!(ped.start_melee());
        assert!(matches!(ped.action, CharacterAction::Melee { .. }));
    }

    #[test]
    fn horror_appearance_emits_glowing_eyes() {
        let batches = render(CharacterAction::None, Appearance::horror());
        let eyes = &batches[Section::Eyes as usize];
        assert_eq!(eyes.len(), 2);
        assert!(eyes.iter().all(|eye| eye.prm[0] > 1.0));
    }
}
