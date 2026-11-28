// Articulated characters, pedestrians and stray animals.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{Mat4, Vec3};

use crate::assets as A;
use crate::game::world::{Rng, World};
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

/// Independent linear RGBA tints; unknown styles fall back to tee/jeans.
#[derive(Clone, Copy)]
pub struct Appearance {
    pub top: [f32; 4],
    pub bottom: [f32; 4],
    pub skin: [f32; 4],
    /// Baseball cap tint. `None` shows hair or the hood selected by the top style.
    pub hat: Option<[f32; 4]>,
    pub top_style: u8,
    pub bottom_style: u8,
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

#[repr(usize)]
#[derive(Clone, Copy)]
enum Section {
    Torso,
    Block,
    Shoe,
    Head,
    Hair,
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
        Self { center: (hi + lo) * 0.5, half: (hi - lo) * 0.5 }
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
        (-0.38, 0.5), (-0.5, 0.32), (-0.5, -0.32), (-0.38, -0.5),
        (0.38, -0.5), (0.5, -0.32), (0.5, 0.32), (0.38, 0.5),
    ];
    let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for (i, &(x, z)) in outline.iter().enumerate() {
        let (nx, nz) = outline[(i + 1) % outline.len()];
        let b = Vec3::new(x, -0.5, z);
        let a = Vec3::new(nx, -0.5, nz);
        let normal = (b - a).cross(Vec3::Y).normalize_or_zero();
        torso.quad(a, b, b + Vec3::Y, a + Vec3::Y, normal, uv, WHITE, A::TEX_WHITE);
    }
    for (y, sign) in [(0.5, 1.0), (-0.5, -1.0)] {
        for i in [0, 1, 2] {
            let at = |j: usize| { let (x, z) = outline[j]; Vec3::new(x, y, z) };
            let mut pts = [at(i), at(i + 1), at(6 - i), at(7 - i)];
            if sign > 0.0 { pts.reverse(); }
            torso.quad(pts[0], pts[1], pts[2], pts[3], Vec3::Y * sign, uv, WHITE, A::TEX_WHITE);
        }
    }

    let mut block = MeshBuilder::new();
    box_at(&mut block, Vec3::ZERO, Vec3::ONE, WHITE);
    let mut shoe = MeshBuilder::new();
    box_at(&mut shoe, Vec3::new(0.0, SHOE_BOTTOM + 0.013, 0.052), Vec3::new(0.162, 0.026, 0.278), [0.19, 0.19, 0.20, 1.0]);
    box_at(&mut shoe, Vec3::new(0.0, -0.030, 0.050), Vec3::new(0.150, 0.066, 0.261), [0.055, 0.055, 0.066, 1.0]);
    let mut head = MeshBuilder::new();
    head.blob(Vec3::new(0.0, 0.147, 0.008), Vec3::new(0.128, 0.143, 0.119), 7, A::TEX_WHITE, WHITE);
    box_at(&mut head, Vec3::new(0.0, 0.15, 0.120), Vec3::new(0.042, 0.049, 0.036), WHITE);
    let mut hair = MeshBuilder::new();
    hair.blob(Vec3::new(0.0, 0.217, -0.028), Vec3::new(0.132, 0.101, 0.116), 9, A::TEX_WHITE, WHITE);
    let mut cap = MeshBuilder::new();
    cap.cylinder(Vec3::new(0.0, 0.266, -0.004), 0.145, 0.098, 8, A::TEX_WHITE, A::TEX_WHITE, WHITE, WHITE);
    box_at(&mut cap, Vec3::new(0.0, 0.227, 0.139), Vec3::new(0.219, 0.021, 0.171), [0.76, 0.76, 0.76, 1.0]);
    let mut hood = MeshBuilder::new();
    // Open at the front so the independently tinted face remains visible.
    box_at(&mut hood, Vec3::new(0.0, 0.170, -0.111), Vec3::new(0.285, 0.255, 0.100), WHITE);
    box_at(&mut hood, Vec3::new(0.0, 0.289, -0.026), Vec3::new(0.300, 0.067, 0.235), WHITE);
    for side in [-1.0, 1.0] {
        box_at(&mut hood, Vec3::new(side * 0.128, 0.167, -0.036), Vec3::new(0.054, 0.221, 0.184), WHITE);
    }
    [torso, block, shoe, head, hair, cap, hood]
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
            shadows.push(emit_character(pose, appearance, &meshes.section_bounds, &mut instances));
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

    fn block(&mut self, frame: Mat4, center: Vec3, size: Vec3, tint: [f32; 4]) {
        self.part(Section::Block, frame * Mat4::from_translation(center) * Mat4::from_scale(size), tint);
    }

    fn bone(&mut self, frame: Mat4, start: Vec3, end: Vec3, width: f32, depth: f32, tint: [f32; 4]) {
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
        return Step { offset: (stance * 0.5 - phase) * stride, lift: 0.0, pitch: 0.0 };
    }
    let swing = (phase - stance) / (1.0 - stance);
    let wave = (PI * swing).sin();
    // Match the plant velocity at both transitions, including at the phase wrap.
    let offset = stride * ((-0.5 * stance) + smooth(0.0, 1.0, swing) - (1.0 - stance) * swing);
    Step { offset, lift: wave * mix(0.125, 0.275, run), pitch: wave * (0.34 - 0.64 * swing) }
}

struct Gesture {
    aim: Vec3,
    weight: f32,
    recoil: f32,
    yaw: f32,
    pitch: f32,
    windup: f32,
    strike: f32,
}

impl Gesture {
    fn sample(action: CharacterAction, facing: Mat4, alive: f32) -> Self {
        let mut out = Self { aim: Vec3::Z, weight: 0.0, recoil: 0.0, yaw: 0.0, pitch: 0.0, windup: 0.0, strike: 0.0 };
        match action {
            CharacterAction::None => {}
            CharacterAction::Aim { direction, weight, recoil } => {
                let dir = facing.transpose().transform_vector3(direction).normalize_or_zero();
                let yaw = dir.x.atan2(dir.z).clamp(-1.12, 1.12);
                out.pitch = dir.y.clamp(-1.0, 1.0).asin().clamp(-0.95, 0.95);
                out.yaw = yaw;
                out.weight = weight.clamp(0.0, 1.0) * alive;
                out.recoil = recoil.clamp(0.0, 1.0) * out.weight;
                out.aim = Vec3::new(yaw.sin() * out.pitch.cos(), out.pitch.sin(), yaw.cos() * out.pitch.cos());
            }
            CharacterAction::Melee { progress } => {
                out.windup = smooth(0.0, 0.22, progress) * (1.0 - smooth(0.22, 0.43, progress)) * alive;
                out.strike = smooth(0.19, 0.43, progress) * (1.0 - smooth(0.52, 1.0, progress)) * alive;
            }
        }
        out
    }
}

fn emit_character(
    pose: CharacterPose,
    look: Appearance,
    bounds: &[Bounds; SECTION_COUNT],
    batches: &mut [Vec<Instance>; SECTION_COUNT],
) -> Instance {
    let facing = Mat4::from_rotation_y(pose.yaw);
    let velocity = horizontal(pose.velocity);
    let speed = velocity.length();
    let travel = facing.transpose().transform_vector3(velocity.normalize_or_zero());
    let fall = pose.death_time.map_or(0.0, |t| smooth(0.0, 0.68, t));
    let alive = 1.0 - fall;
    let motion = smooth(0.10, 1.0, speed) * alive;
    let run = run_blend(speed);
    let (air, tuck, height) = pose.airborne.map_or((0.0, 0.0, 0.0), |state| {
        (smooth(0.0, 0.20, state.height) * alive,
            smooth(-5.8, -0.3, state.vertical_speed), state.height.max(0.0))
    });
    let gesture = Gesture::sample(pose.action, facing, if pose.death_time.is_some() { 0.0 } else { 1.0 });
    let breathe = (pose.idle_time * 2.3).sin() * (1.0 - motion) * alive;
    let sway = pose.gait_phase.sin() * motion * (1.0 - air);
    let bounce = 0.5 - 0.5 * (2.0 * pose.gait_phase).cos();
    let mut hip = Vec3::new(0.022 * sway + 0.015 * breathe,
        0.844 + motion * (mix(-0.028, -0.096, run) + bounce * mix(0.025, 0.045, run))
            - 0.041 * gesture.strike - 0.092 * fall + breathe * 0.009, 0.024 * gesture.strike);
    hip.y = mix(hip.y, 0.83 - 0.04 * tuck, air);
    let feet: [(Step, Vec3, f32); 2] = std::array::from_fn(|i| {
        let side = 2.0 * i as f32 - 1.0;
        let step = sample_step(pose.gait_phase / TAU + i as f32 * 0.5, run);
        let base = Vec3::new(side * 0.122, -SHOE_BOTTOM + SOLE_CLEARANCE, 0.0);
        let lateral = Vec3::Z * (side * travel.x.abs() * 0.102);
        let mut ankle = base + (travel * step.offset + lateral + Vec3::Y * step.lift) * motion;
        let tucked = base + Vec3::new(side * 0.028, 0.07 + tuck * mix(0.34, 0.21, i as f32),
            mix(side * 0.08, -side * 0.18, tuck));
        ankle = ankle.lerp(tucked, air) + Vec3::new(side * 0.045, mix(0.038, 0.125, i as f32), side * 0.035) * fall;
        let pitch = mix(step.pitch * motion, mix(0.32, 0.65, tuck) * -side, air) + side * 0.20 * fall;
        (step, ankle, pitch)
    });
    // Lower the pelvis enough to reach both feet at full extension, rather than slide a planted shoe.
    for (i, &(_, ankle, _)) in feet.iter().enumerate() {
        let hip_side = (2.0 * i as f32 - 1.0) * 0.108;
        let separation = horizontal(hip + Vec3::X * hip_side - ankle).length_squared();
        let reach = ((THIGH + SHIN - 0.006).powi(2) - separation).max(0.0).sqrt();
        hip.y = hip.y.min(ankle.y + 0.021 + reach);
    }

    let chest_yaw = -0.12 * sway * travel.z + gesture.yaw * gesture.weight
        + 0.51 * gesture.windup - 0.58 * gesture.strike;
    let chest_pitch = 0.038 * breathe + travel.z * motion * mix(0.06, 0.23, run) * (1.0 - air)
        + air * mix(0.07, 0.20, tuck) + 0.12 * gesture.strike - 0.30 * gesture.recoil - 0.12 * fall;
    let chest_roll = 0.042 * sway + 0.028 * breathe + 0.14 * fall;
    let chest_rot = Mat4::from_rotation_y(chest_yaw) * Mat4::from_rotation_x(chest_pitch) * Mat4::from_rotation_z(chest_roll);
    let torso = Mat4::from_translation(hip) * chest_rot;
    let stopped = pose.death_time.is_some();
    let ground_y = pose.pos.y - height;
    let origin = if stopped { pose.pos.with_y(ground_y) } else { pose.pos };
    let drag = Vec3::new(0.055, 0.0, 0.25) * fall;
    let root = Mat4::from_translation(origin) * facing * Mat4::from_translation(drag)
        * Mat4::from_rotation_z(0.16 * fall) * Mat4::from_rotation_x(-FRAC_PI_2 * fall);
    let start: [usize; SECTION_COUNT] = std::array::from_fn(|i| batches[i].len());
    let mut rig = Rig { root, batches };

    let (torso_size, sleeve_width, long_sleeve) = match look.top_style {
        TOP_JACKET => (Vec3::new(0.445, 0.554, 0.296), 0.149, true),
        TOP_HOODIE => (Vec3::new(0.463, 0.570, 0.317), 0.164, true),
        _ => (Vec3::new(0.400, 0.506, 0.250), 0.126, false),
    };
    let (thigh_width, shin_width, shorts) = match look.bottom_style {
        BOTTOM_CARGO => (0.191, 0.162, false),
        BOTTOM_SHORTS => (0.187, 0.108, true),
        _ => (0.173, 0.131, false),
    };
    let dark_top = shade(look.top, 0.72);
    let dark_bottom = shade(look.bottom, 0.75);
    rig.part(Section::Torso, torso * Mat4::from_translation(Vec3::Y * 0.244) * Mat4::from_scale(torso_size), look.top);
    rig.part(Section::Torso, Mat4::from_translation(hip - Vec3::Y * 0.055)
        * Mat4::from_scale(Vec3::new(0.219 + thigh_width, 0.155, 0.224)), look.bottom);
    if look.top_style == TOP_JACKET {
        rig.block(torso, Vec3::new(0.0, 0.238, 0.149), Vec3::new(0.022, 0.487, 0.014), dark_top);
    } else if look.top_style == TOP_HOODIE {
        rig.block(torso, Vec3::new(0.0, 0.098, 0.162), Vec3::new(0.222, 0.102, 0.014), dark_top);
    }
    rig.block(torso, Vec3::new(0.0, 0.529, 0.007), Vec3::new(0.118, 0.142, 0.112), look.skin);
    let head = torso * Mat4::from_translation(Vec3::new(0.0, 0.561, 0.008))
        * Mat4::from_rotation_y(0.092 * breathe + 0.054 * sway - 0.24 * fall)
        * Mat4::from_rotation_x(-chest_pitch * (0.72 - 0.50 * fall) - gesture.pitch * gesture.weight * 0.74 + 0.24 * fall)
        * Mat4::from_rotation_z(-0.65 * chest_roll - 0.15 * fall);
    rig.part(Section::Head, head, look.skin);
    if let Some(hat) = look.hat {
        rig.part(Section::Cap, head, hat);
    } else if look.top_style == TOP_HOODIE {
        rig.part(Section::Hood, head, dark_top);
    } else {
        rig.part(Section::Hair, head, [0.083, 0.058, 0.044, 1.0]);
    }

    for (i, &(step, ankle, pitch)) in feet.iter().enumerate() {
        let side = 2.0 * i as f32 - 1.0;
        let joint = hip + Vec3::new(side * 0.108, -0.021, 0.0);
        let (knee, ankle) = solve_limb(joint, ankle, Vec3::new(side * (0.15 + 0.36 * travel.x.abs() + 0.7 * fall), 0.0, 1.0), THIGH, SHIN);
        let hem = if shorts { joint.lerp(knee, 0.88) } else { knee };
        rig.bone(Mat4::IDENTITY, joint, hem, thigh_width, 0.191, look.bottom);
        rig.bone(Mat4::IDENTITY, hem, ankle, shin_width, if shorts { 0.120 } else { 0.143 }, if shorts { look.skin } else { dark_bottom });
        let shoe = Mat4::from_translation(ankle) * Mat4::from_rotation_y(side * (0.07 + 0.24 * fall)) * Mat4::from_rotation_x(pitch);
        rig.part(Section::Shoe, shoe, WHITE);

        let shoulder = Vec3::new(side * (torso_size.x * 0.5 + 0.019), 0.434, -0.009);
        let swing = step.offset / stride_length(run) * motion * travel.z * mix(1.72, 3.42, run);
        let upper_x = mix(0.08 + swing, -0.34 - tuck * 0.62 + side * 0.33, air) * alive + 0.18 * fall;
        let upper_z = side * (0.13 + 0.34 * air + 0.52 * fall);
        let elbow_x = mix(0.21 + motion * mix(0.18, 0.94, run), 0.62 + 0.51 * tuck, air) * alive
            + mix(0.22, 0.84, i as f32) * fall;
        let upper_rot = Mat4::from_rotation_x(upper_x) * Mat4::from_rotation_z(upper_z);
        let mut elbow = shoulder + upper_rot.transform_vector3(Vec3::NEG_Y) * UPPER_ARM;
        let mut wrist = elbow + (upper_rot * Mat4::from_rotation_x(elbow_x)).transform_vector3(Vec3::NEG_Y) * FOREARM;
        let aim = chest_rot.transpose().transform_vector3(gesture.aim);
        let aim_target = Vec3::new(0.090, 0.405, 0.036) + aim * mix(0.469, 0.396, gesture.recoil)
            + if side < 0.0 { Vec3::new(-0.105, -0.037, 0.0) - aim * 0.055 } else { Vec3::ZERO };
        let wound = Vec3::new(side * 0.235, 0.316, if side > 0.0 { -0.065 } else { 0.259 });
        let punched = if side > 0.0 { Vec3::new(0.058, 0.398, 0.468) } else { Vec3::new(-0.235, 0.294, 0.205) };
        let action = gesture.weight.max(gesture.windup).max(gesture.strike);
        if action > 0.0 {
            let target = wrist.lerp(aim_target, gesture.weight).lerp(wound, gesture.windup).lerp(punched, gesture.strike);
            let hint = Vec3::new(side * 0.74, -0.66, 0.0);
            let (new_elbow, new_wrist) = solve_limb(shoulder, target, hint, UPPER_ARM, FOREARM);
            // Blend directions (not positions) to preserve bone lengths while bringing the elbow out.
            let upper = (elbow - shoulder).lerp(new_elbow - shoulder, action).normalize_or_zero();
            let lower = (wrist - elbow).lerp(new_wrist - new_elbow, action).normalize_or_zero();
            elbow = shoulder + upper * UPPER_ARM;
            wrist = elbow + lower * FOREARM;
        }
        if long_sleeve {
            rig.bone(torso, shoulder, elbow, sleeve_width, sleeve_width, look.top);
            rig.bone(torso, elbow, wrist, sleeve_width * 0.81, sleeve_width * 0.80, look.top);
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

    let shadow_center = pose.pos.with_y(ground_y + SHADOW_LIFT) + facing.transform_vector3(Vec3::NEG_Z * 0.54 * fall + drag);
    let shadow = Mat4::from_translation(shadow_center) * facing
        * Mat4::from_scale(Vec3::new(0.92 + height * 0.25, 1.0, 0.89 + fall * 1.44 + height * 0.25));
    Instance::decal(shadow, [1.0, 1.0, 1.0, 0.74 / (1.0 + 0.95 * height)])
}

fn shade(color: [f32; 4], scale: f32) -> [f32; 4] {
    [color[0] * scale, color[1] * scale, color[2] * scale, color[3]]
}

pub const PED_CIV: u8 = 0;
pub const PED_CAT: u8 = 1;
pub const PED_DOG: u8 = 2;
pub const PED_GANG: u8 = 3;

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
    pub home: Vec3,
    pub target: Vec3,
    pub wait: f32,
    pub seed: u32,
    pub hp: f32,
    pub attack_cd: f32,
    pub gang_alert: bool,
    gait_phase: f32,
}

const CLOTHES: [u32; 10] = [0x3a5f8a, 0x8a3a3a, 0x3f7a4a, 0x777777, 0xb0a060, 0x6a4a8a, 0x2f3d4f, 0xc07040, 0x506070, 0x9a9a8a];

pub fn build_meshes(r: &mut Renderer, device: &wgpu::Device) -> PedMeshes {
    let mut clothes = MeshBuilder::new();
    let mut skin = MeshBuilder::new();
    let white = [1.0, 1.0, 1.0, 0.0];
    let shoe = [0.1, 0.1, 0.11, 0.0];
    // legs
    for sx in [-1.0f32, 1.0] {
        clothes.box3(Vec3::new(sx * 0.11, 0.42, 0.0), Vec3::new(0.16, 0.78, 0.18), A::TEX_WHITE, 1.0, white);
        clothes.box3(Vec3::new(sx * 0.11, 0.05, 0.03), Vec3::new(0.17, 0.1, 0.26), A::TEX_WHITE, 1.0, shoe);
    }
    // torso
    clothes.box3(Vec3::new(0.0, 1.12, 0.0), Vec3::new(0.44, 0.6, 0.26), A::TEX_WHITE, 1.0, white);
    // arms
    for sx in [-1.0f32, 1.0] {
        clothes.box3(Vec3::new(sx * 0.29, 1.12, 0.0), Vec3::new(0.12, 0.54, 0.16), A::TEX_WHITE, 1.0, white);
    }
    // neck + head + hair
    skin.box3(Vec3::new(0.0, 1.45, 0.0), Vec3::new(0.12, 0.12, 0.12), A::TEX_WHITE, 1.0, [0.7, 0.53, 0.4, 0.0]);
    skin.blob(Vec3::new(0.0, 1.58, 0.01), Vec3::new(0.145, 0.16, 0.14), 7, A::TEX_WHITE, [0.78, 0.6, 0.46, 0.0]);
    skin.blob(Vec3::new(0.0, 1.66, -0.015), Vec3::new(0.15, 0.1, 0.145), 9, A::TEX_WHITE, [0.09, 0.07, 0.06, 0.0]);

    let rig = rig_meshes();
    let section_bounds = std::array::from_fn(|i| Bounds::from_mesh(&rig[i]));
    let sections = std::array::from_fn(|i| r.add_mesh(device, &rig[i]));
    let mut shadow = MeshBuilder::new();
    let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    shadow.quad(Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 0.0, -0.5), Vec3::new(0.5, 0.0, 0.5), Vec3::new(-0.5, 0.0, 0.5), Vec3::Y, uv, WHITE, A::TEX_SHADOW);

    let mut cat = MeshBuilder::new();
    let uv = [[0.03, 0.97], [0.97, 0.97], [0.97, 0.03], [0.03, 0.03]];
    let w = 0.62;
    let h = 0.5;
    for yaw in [0.0f32, std::f32::consts::FRAC_PI_2] {
        let m = Mat4::from_rotation_y(yaw);
        let p = |x: f32, y: f32| m.transform_point3(Vec3::new(x, y, 0.0));
        cat.quad(p(-w, 0.0), p(w, 0.0), p(w, h), p(-w, h), Vec3::new(yaw.sin(), 0.0, yaw.cos()), uv, [1.0, 1.0, 1.0, 0.0], A::TEX_CAT);
    }
    let mut dog = MeshBuilder::new();
    let dw = 1.0;
    let dh = 0.72;
    for yaw in [0.0f32, std::f32::consts::FRAC_PI_2] {
        let m = Mat4::from_rotation_y(yaw);
        let p = |x: f32, y: f32| m.transform_point3(Vec3::new(x, y, 0.0));
        dog.quad(p(-dw, 0.0), p(dw, 0.0), p(dw, dh), p(-dw, dh), Vec3::new(yaw.sin(), 0.0, yaw.cos()), uv, [1.0, 1.0, 1.0, 0.0], A::TEX_DOG);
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
            home: pos,
            target,
            wait: 0.0,
            seed: rng.next(),
            hp: if kind == PED_CIV { 60.0 } else if kind == PED_GANG { 120.0 } else { 30.0 },
            attack_cd: 0.0,
            gang_alert: false,
            gait_phase: 0.0,
        }
    }

    pub fn eye(&self) -> Vec3 {
        self.pos + Vec3::new(0.0, if self.kind == PED_CIV || self.kind == PED_GANG { 1.55 } else { 0.4 }, 0.0)
    }

    pub fn radius(&self) -> f32 {
        if self.kind == PED_CIV || self.kind == PED_GANG {
            0.34
        } else {
            0.4
        }
    }

    pub fn run_over(&mut self) {
        if self.dead {
            return;
        }
        self.dead = true;
        self.dead_t = 0.0;
    }

    pub fn damage(&mut self, d: f32) -> bool {
        if self.dead {
            return false;
        }
        self.hp -= d;
        self.panic = 8.0;
        if self.hp <= 0.0 {
            self.run_over();
            return true;
        }
        false
    }

    fn pick_target(&mut self, rng: &mut Rng) {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let rad = if self.kind == PED_CIV { rng.range(4.0, 20.0) } else { rng.range(2.0, 9.0) };
        self.target = self.home + Vec3::new(a.cos() * rad, 0.0, a.sin() * rad);
        self.wait = rng.range(0.5, 3.0);
    }

    pub fn steer(&mut self, dt: f32, world: &World, direction: Vec3, speed: f32) {
        let previous = self.pos;
        let desired = direction * speed;
        self.vel += (desired - self.vel) * (dt * 8.0).min(1.0);
        self.pos += self.vel * dt;
        if self.vel.length_squared() > 0.2 {
            self.yaw = self.vel.x.atan2(self.vel.z);
        }
        let radius = self.radius();
        world.collide_circle(&mut self.pos, radius);
        world.clamp_point(&mut self.pos);
        self.pos.y = world.ground_height(self.pos.x, self.pos.z);
        self.gait_phase = advance_gait(self.gait_phase, Vec3::new(self.pos.x - previous.x, 0.0, self.pos.z - previous.z).length(), self.vel.length());
    }

    pub fn update(&mut self, dt: f32, world: &World, threat: Option<Vec3>, rng: &mut Rng) {
        self.anim += dt;
        self.attack_cd = (self.attack_cd - dt).max(0.0);
        if self.dead {
            self.dead_t += dt;
            return;
        }
        let mut speed = if self.kind == PED_CIV { 1.35 } else { 1.1 };
        let mut move_dir = Vec3::ZERO;
        if self.panic > 0.0 {
            self.panic -= dt;
            speed = if self.kind == PED_CIV { 5.0 } else { 4.2 };
            if let Some(t) = threat {
                let away = self.pos - t;
                move_dir = Vec3::new(away.x, 0.0, away.z).normalize_or_zero();
            }
            if move_dir == Vec3::ZERO {
                let a = (self.seed % 1000) as f32;
                move_dir = Vec3::new(a.cos(), 0.0, a.sin());
            }
            if self.panic <= 0.0 {
                self.home = self.pos;
                self.pick_target(rng);
            }
        } else {
            self.wait -= dt;
            let to = self.target - self.pos;
            let d = Vec3::new(to.x, 0.0, to.z).length();
            if d < 1.2 || self.wait <= -7.0 {
                self.pick_target(rng);
            }
            move_dir = Vec3::new(to.x, 0.0, to.z).normalize_or_zero();
            if self.wait > 0.0 && d > 2.0 {
                move_dir = Vec3::ZERO;
            }
        }
        self.steer(dt, world, move_dir, speed);
        // keep animals from wandering into buildings: nudge back home
        if matches!(self.kind, PED_CAT | PED_DOG) && (self.pos - self.home).length() > 26.0 {
            self.home = self.pos;
        }
    }

    pub fn panic_now(&mut self) {
        self.panic = 9.0;
    }
}

pub fn build(peds: &[Ped], meshes: &PedMeshes, draw: &mut DrawData, eye: Vec3) {
    let mut cats: Vec<Instance> = Vec::new();
    let mut dogs: Vec<Instance> = Vec::new();
    let mut rigs = CharacterBatch::default();
    for p in peds {
        match p.kind {
            PED_CAT | PED_DOG => {
                let m = Mat4::from_translation(p.pos) * Mat4::from_rotation_y(p.yaw);
                let instance = Instance::new(m, [1.0, 1.0, 1.0, 1.0]).alpha_test();
                if p.kind == PED_CAT { cats.push(instance); } else { dogs.push(instance); }
            }
            _ => {
                let bottom = [p.color[0] * 0.42, p.color[1] * 0.46, p.color[2] * 0.53, 1.0];
                let skin = [0.46 + (p.seed % 5) as f32 * 0.06, 0.31 + (p.seed % 5) as f32 * 0.035, 0.22 + (p.seed % 5) as f32 * 0.02, 1.0];
                rigs.push(CharacterPose {
                    pos: p.pos, yaw: p.yaw, velocity: p.vel,
                    gait_phase: p.gait_phase, idle_time: p.anim, airborne: None,
                    action: if p.kind == PED_GANG && p.attack_cd > 0.34 {
                        CharacterAction::Melee { progress: (0.62 - p.attack_cd) / 0.42 }
                    } else { CharacterAction::None }, death_time: p.dead.then_some(p.dead_t),
                }, Appearance { top: p.color, bottom, skin, hat: None,
                    top_style: (p.seed % 3) as u8, bottom_style: (p.seed % 2) as u8 });
            }
        }
    }
    rigs.draw(meshes, draw);
    draw.push_opaque(meshes.cat, cats);
    draw.push_opaque(meshes.dog, dogs);
    let _ = eye;
}
