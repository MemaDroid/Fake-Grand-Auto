// Ground police, foot officers, and airborne pursuit support.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{Mat4, Vec3};

use crate::assets as A;
use crate::game::fx::Fx;
use crate::game::player::Bullet;
use crate::game::wanted_system::{HELICOPTER_RESPONSE, PLANE_RESPONSE};
use crate::game::world::World;
use crate::gfx::mesh::MeshBuilder;
use crate::gfx::renderer::{DrawData, Instance, MeshId, Renderer};

pub struct Officer {
    pub pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub hp: f32,
    pub dead: bool,
    pub dead_t: f32,
    pub anim: f32,
    pub fire_cd: f32,
    pub car: usize,
    pub gait_phase: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AirKind {
    Helicopter,
    Plane,
}

impl AirKind {
    pub const ALL: [AirKind; 2] = [AirKind::Helicopter, AirKind::Plane];

    pub fn name(self) -> &'static str {
        match self {
            AirKind::Helicopter => "Вертолет",
            AirKind::Plane => "Самолет",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AirState {
    #[default]
    Patrol,
    Pursuit,
    AttackRun,
}

/// Mesh-independent airborne unit state. `pos` is the physics root; rendered
/// meshes add their own vertical offset.
#[derive(Clone, Copy, Debug)]
pub struct PoliceAir {
    pub kind: AirKind,
    pub pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub target: Vec3,
    pub searchlight_target: Vec3,
    pub orbit: f32,
    pub phase: f32,
    pub state: AirState,
    pub attack_dir: Vec3,
    pub attack_fired: bool,
    pub alive: bool,
}

impl PoliceAir {
    pub fn new(kind: AirKind, pos: Vec3, target: Vec3) -> PoliceAir {
        let altitude = match kind {
            AirKind::Helicopter => 30.0,
            AirKind::Plane => 52.0,
        };
        let pos = Vec3::new(pos.x, pos.y.max(altitude), pos.z);
        let to_target = target - pos;
        PoliceAir {
            kind,
            pos,
            vel: Vec3::ZERO,
            yaw: to_target.x.atan2(to_target.z),
            pitch: 0.0,
            roll: 0.0,
            target,
            searchlight_target: Vec3::new(target.x, 0.0, target.z),
            orbit: 0.0,
            phase: 0.0,
            state: AirState::Patrol,
            attack_dir: Vec3::Z,
            attack_fired: false,
            alive: true,
        }
    }

    pub fn distance_to_target(&self) -> f32 {
        self.pos.distance(self.target)
    }

    /// Advance one airborne unit. Aircraft use look-ahead rays for building
    /// avoidance and gain altitude rather than clipping through rooftops.
    pub fn update(&mut self, dt: f32, world: &World, target: Vec3, searching: bool) -> bool {
        if !self.alive || !dt.is_finite() {
            return false;
        }
        let dt = dt.clamp(0.0, 0.1);
        self.target = target;
        self.searchlight_target = Vec3::new(
            target.x,
            world.ground_height(target.x, target.z) + 0.08,
            target.z,
        );
        self.phase += dt;

        let desired = match self.kind {
            AirKind::Helicopter => {
                self.orbit += dt * 0.42;
                self.state = AirState::Pursuit;
                helicopter_orbit_position(target, self.orbit)
            }
            AirKind::Plane => {
                self.orbit += dt * if searching { 0.23 } else { 0.12 };
                plane_desired_position(self, target, searching)
            }
        };

        let mut desired_vel = (desired - self.pos)
            * match self.kind {
                AirKind::Helicopter => 1.25,
                AirKind::Plane => 0.72,
            };
        let max_speed = match self.kind {
            AirKind::Helicopter => 22.0,
            AirKind::Plane => 39.0,
        };
        if desired_vel.length() > max_speed {
            desired_vel = desired_vel.normalize() * max_speed;
        }

        // Look ahead along the current flight vector. A roof hit makes the
        // aircraft climb before the next integration step.
        let look_dir = if self.vel.length_squared() > 0.5 {
            self.vel.normalize()
        } else {
            (desired - self.pos).normalize_or_zero()
        };
        let look = self.pos + Vec3::Y * 0.8;
        if look_dir.length_squared() > 0.001 && world.raycast_solid(look, look_dir, 26.0).is_some()
        {
            desired_vel.y = desired_vel.y.max(15.0);
            desired_vel.x *= 0.55;
            desired_vel.z *= 0.55;
        }

        let response = (dt
            * match self.kind {
                AirKind::Helicopter => 2.2,
                AirKind::Plane => 1.1,
            })
        .min(1.0);
        let previous_yaw = self.yaw;
        let previous_pos = self.pos;
        self.vel += (desired_vel - self.vel) * response;
        self.pos += self.vel * dt;
        self.pos.y = self.pos.y.clamp(10.0, 95.0);
        world.clamp_point(&mut self.pos);

        if self.vel.length_squared() > 0.2 {
            let desired_yaw = self.vel.x.atan2(self.vel.z);
            self.yaw += wrap_angle(desired_yaw - self.yaw) * (dt * 2.8).min(1.0);
        }
        let yaw_rate = wrap_angle(self.yaw - previous_yaw) / dt.max(0.001);
        let target_roll = (yaw_rate
            * match self.kind {
                AirKind::Helicopter => 0.08,
                AirKind::Plane => 0.22,
            })
        .clamp(-0.65, 0.65);
        self.roll += (target_roll - self.roll) * (dt * 2.5).min(1.0);
        let target_pitch = (-self.vel.y / self.vel.length().max(1.0)).clamp(-0.35, 0.35);
        self.pitch += (target_pitch - self.pitch) * (dt * 2.0).min(1.0);
        if self.kind == AirKind::Plane && self.state == AirState::AttackRun && !self.attack_fired {
            let before = (previous_pos - target).dot(self.attack_dir);
            let after = (self.pos - target).dot(self.attack_dir);
            if before <= 0.0 && after > 0.0 {
                self.attack_fired = true;
                return true;
            }
        }
        false
    }
}

fn helicopter_orbit_position(target: Vec3, orbit: f32) -> Vec3 {
    target
        + Vec3::new(
            orbit.cos() * 24.0,
            25.0 + (orbit * 0.7).sin() * 2.0,
            orbit.sin() * 24.0,
        )
}

fn plane_desired_position(air: &mut PoliceAir, target: Vec3, searching: bool) -> Vec3 {
    if !searching {
        air.state = AirState::Patrol;
        return target
            + Vec3::new(
                air.orbit.cos() * 105.0,
                48.0 + (air.orbit * 0.5).sin() * 5.0,
                air.orbit.sin() * 105.0,
            );
    }

    match air.state {
        AirState::Patrol => {
            if air.phase > 9.0 {
                air.state = AirState::Pursuit;
                air.phase = 0.0;
            }
            target
                + Vec3::new(
                    air.orbit.cos() * 90.0,
                    43.0 + (air.orbit * 0.5).sin() * 4.0,
                    air.orbit.sin() * 90.0,
                )
        }
        AirState::Pursuit => {
            let radial =
                Vec3::new(air.pos.x - target.x, 0.0, air.pos.z - target.z).normalize_or_zero();
            let desired = target + radial * 48.0 + Vec3::Y * 22.0;
            if Vec3::new(air.pos.x - target.x, 0.0, air.pos.z - target.z).length() < 62.0
                || air.phase > 8.0
            {
                air.state = AirState::AttackRun;
                air.phase = 0.0;
                air.attack_dir =
                    Vec3::new(target.x - air.pos.x, 0.0, target.z - air.pos.z).normalize_or_zero();
                if air.attack_dir.length_squared() < 0.01 {
                    air.attack_dir = Vec3::new(air.yaw.sin(), 0.0, air.yaw.cos());
                }
                air.attack_fired = false;
            }
            desired
        }
        AirState::AttackRun => {
            let desired = if (air.pos - target).dot(air.attack_dir) > 0.0 {
                target - air.attack_dir * 120.0 + Vec3::Y * 24.0
            } else {
                target + air.attack_dir * 140.0 + Vec3::Y * 18.0
            };
            let past_target = (air.pos - target).dot(air.attack_dir) < -18.0;
            if past_target || air.phase > 6.5 {
                air.state = AirState::Patrol;
                air.phase = 0.0;
                air.orbit += FRAC_PI_2;
            }
            desired
        }
    }
}

pub struct AirMeshes {
    pub helicopter: MeshId,
    pub plane: MeshId,
    pub rotor: MeshId,
    pub prop: MeshId,
    pub beam: MeshId,
    pub pool: MeshId,
    pub beacon: MeshId,
}

pub fn build_air_meshes(r: &mut Renderer, device: &wgpu::Device) -> AirMeshes {
    let white = [1.0, 1.0, 1.0, 0.0];
    let navy = [0.035, 0.065, 0.14, 0.0];
    let glass = [0.12, 0.25, 0.38, 0.0];
    let dark = [0.08, 0.09, 0.11, 0.0];
    let red = [0.85, 0.04, 0.025, 0.0];

    let mut helicopter = MeshBuilder::new();
    helicopter.box3(
        Vec3::new(0.0, 0.65, 0.0),
        Vec3::new(1.75, 1.35, 2.9),
        A::TEX_WHITE,
        1.0,
        white,
    );
    helicopter.box3(
        Vec3::new(0.0, 0.8, 1.47),
        Vec3::new(1.5, 0.9, 0.18),
        A::TEX_WHITE,
        1.0,
        glass,
    );
    helicopter.box3(
        Vec3::new(0.0, 0.65, -2.65),
        Vec3::new(0.42, 0.42, 3.1),
        A::TEX_WHITE,
        1.0,
        navy,
    );
    helicopter.box3(
        Vec3::new(0.0, 1.3, -4.0),
        Vec3::new(0.16, 1.25, 0.7),
        A::TEX_WHITE,
        1.0,
        navy,
    );
    helicopter.box3(
        Vec3::new(0.0, 0.85, -3.8),
        Vec3::new(1.15, 0.12, 0.55),
        A::TEX_WHITE,
        1.0,
        white,
    );
    helicopter.box3(
        Vec3::new(0.0, 1.48, 0.0),
        Vec3::new(0.22, 0.35, 0.22),
        A::TEX_WHITE,
        1.0,
        dark,
    );
    for side in [-1.0f32, 1.0] {
        helicopter.box3(
            Vec3::new(side * 0.9, -0.05, 0.1),
            Vec3::new(0.11, 0.11, 3.0),
            A::TEX_WHITE,
            1.0,
            dark,
        );
        for z in [-0.85, 0.85] {
            helicopter.box3(
                Vec3::new(side * 0.9, 0.2, z),
                Vec3::new(0.1, 0.6, 0.1),
                A::TEX_WHITE,
                1.0,
                dark,
            );
        }
    }
    helicopter.box3(
        Vec3::new(0.0, 0.0, -0.6),
        Vec3::new(0.28, 0.24, 0.28),
        A::TEX_WHITE,
        1.0,
        red,
    );

    let mut plane = MeshBuilder::new();
    plane.box3(
        Vec3::new(0.0, 0.45, 0.0),
        Vec3::new(1.15, 0.85, 5.9),
        A::TEX_WHITE,
        1.0,
        white,
    );
    plane.box3(
        Vec3::new(0.0, 0.92, 0.6),
        Vec3::new(0.92, 0.38, 1.55),
        A::TEX_WHITE,
        1.0,
        glass,
    );
    plane.box3(
        Vec3::new(0.0, 0.42, -3.0),
        Vec3::new(0.5, 0.45, 1.0),
        A::TEX_WHITE,
        1.0,
        navy,
    );
    plane.box3(
        Vec3::new(0.0, 0.42, 0.0),
        Vec3::new(6.6, 0.16, 1.25),
        A::TEX_WHITE,
        1.0,
        white,
    );
    plane.box3(
        Vec3::new(0.0, 0.7, -2.7),
        Vec3::new(2.45, 0.13, 0.65),
        A::TEX_WHITE,
        1.0,
        white,
    );
    plane.box3(
        Vec3::new(0.0, 1.0, -2.75),
        Vec3::new(0.13, 0.95, 0.72),
        A::TEX_WHITE,
        1.0,
        navy,
    );
    for side in [-1.0f32, 1.0] {
        plane.box3(
            Vec3::new(side * 2.6, 0.47, 0.25),
            Vec3::new(0.55, 0.2, 0.8),
            A::TEX_WHITE,
            1.0,
            navy,
        );
        plane.box3(
            Vec3::new(side * 0.32, 0.43, 3.02),
            Vec3::new(0.16, 0.16, 0.12),
            A::TEX_WHITE,
            1.0,
            red,
        );
    }

    let mut rotor = MeshBuilder::new();
    rotor.box3(
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(9.2, 0.07, 0.24),
        A::TEX_WHITE,
        1.0,
        dark,
    );
    rotor.box3(
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(0.24, 0.07, 9.2),
        A::TEX_WHITE,
        1.0,
        dark,
    );
    rotor.cylinder(
        Vec3::ZERO,
        0.22,
        0.2,
        10,
        A::TEX_WHITE,
        A::TEX_WHITE,
        dark,
        dark,
    );

    let mut prop = MeshBuilder::new();
    prop.box3(
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(0.16, 2.4, 0.09),
        A::TEX_WHITE,
        1.0,
        dark,
    );
    prop.box3(
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.4, 0.16, 0.09),
        A::TEX_WHITE,
        1.0,
        dark,
    );

    let mut beam = MeshBuilder::new();
    beam.cylinder(
        Vec3::ZERO,
        1.0,
        1.0,
        16,
        A::TEX_WHITE,
        A::TEX_WHITE,
        [1.0, 0.94, 0.72, 1.0],
        [1.0, 0.94, 0.72, 1.0],
    );
    let mut pool = MeshBuilder::new();
    pool.ground_quad(
        Vec3::ZERO,
        1.0,
        1.0,
        0.0,
        A::TEX_GLOW,
        [1.0, 1.0],
        [1.0, 0.94, 0.72, 1.0],
    );
    let mut beacon = MeshBuilder::new();
    beacon.box3(
        Vec3::ZERO,
        Vec3::splat(0.3),
        A::TEX_WHITE,
        1.0,
        [1.0, 0.08, 0.03, 1.0],
    );

    AirMeshes {
        helicopter: r.add_mesh(device, &helicopter),
        plane: r.add_mesh(device, &plane),
        rotor: r.add_mesh(device, &rotor),
        prop: r.add_mesh(device, &prop),
        beam: r.add_mesh(device, &beam),
        pool: r.add_mesh(device, &pool),
        beacon: r.add_mesh(device, &beacon),
    }
}

/// Draw all air support, including the helicopter's animated searchlight.
pub fn draw_air(
    units: &[PoliceAir],
    meshes: &AirMeshes,
    draw: &mut DrawData,
    time: f32,
    night: f32,
) {
    let mut helicopters = Vec::new();
    let mut planes = Vec::new();
    let mut rotors = Vec::new();
    let mut props = Vec::new();
    let mut beams = Vec::new();
    let mut pools = Vec::new();
    let mut beacons = Vec::new();

    for air in units.iter().filter(|air| air.alive) {
        let root = Mat4::from_translation(air.pos)
            * Mat4::from_rotation_y(air.yaw)
            * Mat4::from_rotation_x(air.pitch)
            * Mat4::from_rotation_z(air.roll);
        match air.kind {
            AirKind::Helicopter => {
                helicopters.push(Instance::new(root, [1.0, 1.0, 1.0, 1.0]));
                let rotor = root
                    * Mat4::from_translation(Vec3::Y * 1.72)
                    * Mat4::from_rotation_y(time * 31.0 + air.orbit);
                rotors.push(Instance::new(rotor, [0.8, 0.85, 0.9, 1.0]));
                let source = air.pos + Vec3::Y * 0.15;
                let delta = air.searchlight_target - source;
                if delta.length() > 1.0 {
                    let light = (0.12 + night.clamp(0.0, 1.0) * 0.88).clamp(0.0, 1.0);
                    beams.push(Instance::unlit(
                        beam_transform(source, air.searchlight_target, 2.4),
                        [1.0, 0.91, 0.64, 0.055 * light],
                    ));
                    pools.push(Instance::unlit(
                        Mat4::from_translation(air.searchlight_target + Vec3::Y * 0.03)
                            * Mat4::from_rotation_y(air.yaw)
                            * Mat4::from_scale(Vec3::new(8.0, 1.0, 13.0)),
                        [1.0, 0.88, 0.55, 0.28 * light],
                    ));
                }
            }
            AirKind::Plane => {
                planes.push(Instance::new(root, [1.0, 1.0, 1.0, 1.0]));
                let prop = root
                    * Mat4::from_translation(Vec3::new(0.0, 0.45, 3.12))
                    * Mat4::from_rotation_z(time * 47.0);
                props.push(Instance::new(prop, [0.65, 0.7, 0.75, 0.8]));
            }
        }
        let pulse = 0.65 + (time * 5.0 + air.orbit).sin() * 0.35;
        beacons.push(Instance::unlit(
            Mat4::from_translation(
                air.pos
                    + Vec3::Y
                        * if air.kind == AirKind::Helicopter {
                            1.55
                        } else {
                            1.15
                        },
            ) * Mat4::from_scale(Vec3::splat(0.75 + pulse * 0.35)),
            [2.0, 0.12, 0.04, 0.8],
        ));
    }

    draw.push_opaque(meshes.helicopter, helicopters);
    draw.push_opaque(meshes.plane, planes);
    draw.push_opaque(meshes.rotor, rotors);
    draw.push_opaque(meshes.prop, props);
    draw.push_add(meshes.beam, beams);
    draw.push_add(meshes.pool, pools);
    draw.push_add(meshes.beacon, beacons);
}

fn beam_transform(from: Vec3, to: Vec3, radius: f32) -> Mat4 {
    let delta = to - from;
    let length = delta.length();
    if length < 0.001 {
        return Mat4::from_translation(from);
    }
    let y = delta / length;
    let x = Vec3::Y.cross(y).normalize_or_zero();
    let x = if x.length_squared() < 0.001 {
        Vec3::X
    } else {
        x
    };
    let z = y.cross(x).normalize_or_zero();
    Mat4::from_cols(
        (x * radius).extend(0.0),
        (y * length).extend(0.0),
        (z * radius).extend(0.0),
        ((from + to) * 0.5).extend(1.0),
    )
}

pub struct Police {
    pub officers: Vec<Officer>,
    pub air: Vec<PoliceAir>,
    seed: u32,
}

impl Police {
    pub fn new() -> Police {
        Police {
            officers: Vec::new(),
            air: Vec::new(),
            seed: 0x9e37_79b9,
        }
    }

    pub fn alive_count(&self, near: Vec3, radius: f32) -> usize {
        self.officers
            .iter()
            .filter(|o| !o.dead && o.pos.distance(near) < radius)
            .count()
    }

    pub fn air_count(&self) -> usize {
        self.air.iter().filter(|air| air.alive).count()
    }

    pub fn air_count_kind(&self, kind: AirKind) -> usize {
        self.air
            .iter()
            .filter(|air| air.alive && air.kind == kind)
            .count()
    }

    pub fn spawn_pair(&mut self, at: Vec3, yaw: f32, car: usize) {
        for k in 0..2 {
            let side = if k == 0 { 1.6 } else { -1.6 };
            let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
            self.officers.push(Officer {
                pos: at + right * side,
                vel: Vec3::ZERO,
                yaw,
                hp: 70.0,
                dead: false,
                dead_t: 0.0,
                anim: k as f32 * 2.0,
                fire_cd: 1.2 + k as f32 * 0.5,
                car,
                gait_phase: k as f32 * PI,
            });
        }
    }

    /// Spawn one aircraft away from the target. Returns its stable index until
    /// the unit is removed by `reconcile_air` or `clear_air`.
    pub fn spawn_air(&mut self, kind: AirKind, at: Vec3, target: Vec3) -> usize {
        let index = self.air.len();
        self.air.push(PoliceAir::new(kind, at, target));
        index
    }

    pub fn remove_air(&mut self, index: usize) {
        if index < self.air.len() {
            self.air.remove(index);
        }
    }

    pub fn clear_air(&mut self) {
        self.air.clear();
    }

    /// Add/remove aircraft to match the wanted budget. This method does not
    /// need a rendered world, so main can call it before updating flight AI.
    pub fn reconcile_air(&mut self, stars: u8, target: Vec3) {
        let stars = (stars as usize).min(5);
        for (kind, desired) in [
            (AirKind::Helicopter, HELICOPTER_RESPONSE[stars]),
            (AirKind::Plane, PLANE_RESPONSE[stars]),
        ] {
            while self.air_count_kind(kind) > desired {
                if let Some(index) = self
                    .air
                    .iter()
                    .position(|air| air.alive && air.kind == kind)
                {
                    self.air.remove(index);
                } else {
                    break;
                }
            }
            while self.air_count_kind(kind) < desired {
                let angle = rnd(&mut self.seed) * TAU;
                let radius = 95.0 + rnd(&mut self.seed) * 55.0;
                let altitude = match kind {
                    AirKind::Helicopter => 34.0,
                    AirKind::Plane => 55.0,
                };
                let at = target + Vec3::new(angle.cos() * radius, altitude, angle.sin() * radius);
                self.spawn_air(kind, at, target);
            }
        }
        self.air.retain(|air| air.alive);
    }

    /// Update existing air support. Main should call `reconcile_air` first
    /// whenever wanted level changes.
    pub fn update_air(&mut self, dt: f32, world: &World, target: Vec3, searching: bool) -> Vec<(Vec3, Vec3)> {
        let mut attacks = Vec::new();
        for air in &mut self.air {
            if air.update(dt, world, target, searching) {
                let origin = air.pos + Vec3::Y * 0.5;
                let direction = (target + Vec3::Y * 0.8 - origin).normalize_or_zero();
                attacks.push((origin, direction));
            }
        }
        attacks
    }

    pub fn clear(&mut self) {
        self.officers.clear();
        self.air.clear();
    }

    pub fn update(
        &mut self,
        dt: f32,
        world: &World,
        stars: u8,
        player_pos: Vec3,
        player_eye: Vec3,
        player_in_car: bool,
        bullets: &mut Vec<Bullet>,
        fx: &mut Fx,
    ) {
        let mut seed = self.seed;
        let hunting = stars > 0;
        for i in 0..self.officers.len() {
            let o = &mut self.officers[i];
            o.anim += dt;
            if o.dead {
                o.dead_t += dt;
                continue;
            }
            o.fire_cd = (o.fire_cd - dt).max(0.0);
            let previous = o.pos;
            let to = player_pos - o.pos;
            let dist = Vec3::new(to.x, 0.0, to.z).length();
            let mut dir = Vec3::ZERO;
            if hunting && dist > 10.0 {
                dir = Vec3::new(to.x, 0.0, to.z).normalize_or_zero();
                let strafe =
                    Vec3::new(-dir.z, 0.0, dir.x) * ((o.anim * 1.3 + i as f32).sin() * 0.25);
                dir = (dir + strafe).normalize_or_zero();
            } else if hunting && dist <= 10.0 {
                let side = Vec3::new(to.z, 0.0, -to.x).normalize_or_zero();
                dir = side * ((o.anim * 1.7 + i as f32 * 2.0).sin() * 0.5);
            } else if !hunting {
                let to_st = world.police_station - o.pos;
                if to_st.length() > 20.0 {
                    dir = Vec3::new(to_st.x, 0.0, to_st.z).normalize_or_zero() * 0.6;
                }
            }
            let speed = if hunting { 4.7 } else { 1.5 };
            let desired = dir * speed;
            o.vel += (desired - o.vel) * (dt * 8.0).min(1.0);
            o.pos += o.vel * dt;
            if o.vel.length_squared() > 0.1 {
                o.yaw = o.vel.x.atan2(o.vel.z);
            }
            world.collide_circle(&mut o.pos, 0.34);
            world.clamp_point(&mut o.pos);
            o.pos.y = world.ground_height(o.pos.x, o.pos.z);
            o.gait_phase = super::peds::advance_gait(
                o.gait_phase,
                Vec3::new(o.pos.x - previous.x, 0.0, o.pos.z - previous.z).length(),
                o.vel.length(),
            );

            if hunting && dist < 30.0 && o.fire_cd <= 0.0 {
                let eye = o.pos + Vec3::Y * 1.5;
                let target = player_eye;
                if !world.seg_blocked(eye, target) {
                    let aim = (target - eye).normalize_or_zero();
                    let spread = 0.05;
                    let sx = (rnd(&mut seed) - 0.5) * spread;
                    let sy = (rnd(&mut seed) - 0.5) * spread;
                    let v = (aim + Vec3::new(sx, sy, sx * 0.5)).normalize_or_zero() * 52.0;
                    bullets.push(Bullet::new(
                        eye,
                        v,
                        if player_in_car { 7.0 } else { 9.0 },
                        false,
                    ));
                    fx.muzzle(eye, aim);
                    o.fire_cd = 0.85 + rnd(&mut seed) * 0.9;
                    let pan = rnd(&mut seed);
                    fx.smoke(
                        eye + aim * 0.4 + Vec3::new(pan * 0.1, 0.0, 0.0),
                        1,
                        0.25,
                        0.35,
                    );
                } else {
                    o.fire_cd = 0.4;
                }
            }
        }
        self.officers.retain(|o| !o.dead || o.dead_t < 40.0);
        self.seed = seed;
    }

    pub fn damage_officer(&mut self, idx: usize, d: f32) -> bool {
        if let Some(o) = self.officers.get_mut(idx) {
            if o.dead {
                return false;
            }
            o.hp -= d;
            if o.hp <= 0.0 {
                o.dead = true;
                o.dead_t = 0.0;
                return true;
            }
        }
        false
    }

    pub fn nearest_officer(&self, p: Vec3, max_d: f32) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (i, o) in self.officers.iter().enumerate() {
            if o.dead {
                continue;
            }
            let d = o.pos.distance(p);
            if d < max_d && best.map(|b| d < b.1).unwrap_or(true) {
                best = Some((i, d));
            }
        }
        best.map(|b| b.0)
    }
}

fn wrap_angle(mut a: f32) -> f32 {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

fn rnd(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed & 0xffffff) as f32 / 0xffffff as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn air_budget_reconciles_and_despawns() {
        let mut police = Police::new();
        let target = Vec3::new(12.0, 0.0, -8.0);
        police.reconcile_air(5, target);
        assert_eq!(
            police.air_count(),
            crate::game::wanted_system::AIR_RESPONSE[5]
        );
        assert_eq!(police.air_count_kind(AirKind::Helicopter), 1);
        assert_eq!(police.air_count_kind(AirKind::Plane), 2);
        assert!(police
            .air
            .iter()
            .all(|air| air.alive && air.pos.is_finite()));
        police.reconcile_air(3, target);
        assert_eq!(police.air_count(), 0);
    }

    #[test]
    fn helicopter_has_an_independent_searchlight_target() {
        let mut police = Police::new();
        let target = Vec3::new(40.0, 1.5, 60.0);
        let index = police.spawn_air(AirKind::Helicopter, Vec3::new(0.0, 30.0, 0.0), target);
        assert_eq!(police.air[index].kind, AirKind::Helicopter);
        assert!(police.air[index].pos.y >= 30.0);
        assert_eq!(
            police.air[index].searchlight_target,
            Vec3::new(40.0, 0.0, 60.0)
        );
        police.clear_air();
        assert!(police.air.is_empty());
    }

    #[test]
    fn plane_reports_one_attack_when_crossing_the_target() {
        use crate::game::world::tests::test_world;

        let mut world = test_world();
        world.map_extent = 500.0;
        let target = Vec3::new(100.0, 0.0, 100.0);
        let mut air = PoliceAir::new(AirKind::Plane, Vec3::new(100.0, 52.0, 110.0), target);
        air.state = AirState::AttackRun;
        air.attack_dir = Vec3::new(0.0, 0.0, -1.0);
        air.vel = air.attack_dir * 35.0;
        air.phase = 0.0;
        air.attack_fired = false;

        let mut attacks = 0;
        for _ in 0..12 {
            if air.update(0.05, &world, target, true) {
                attacks += 1;
            }
        }
        assert_eq!(attacks, 1);
        assert!(air.attack_fired);
    }

    #[test]
    fn helicopter_orbit_is_offset_and_above_target() {
        let target = Vec3::new(5.0, 0.0, 7.0);
        let position = helicopter_orbit_position(target, FRAC_PI_2);
        assert!(position.y > target.y + 20.0);
        let horizontal_radius = (position.x - target.x).hypot(position.z - target.z);
        assert!((horizontal_radius - 24.0).abs() < 0.001);
    }
}
