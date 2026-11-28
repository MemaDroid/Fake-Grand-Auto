// Cops on foot: exit cruisers, chase on foot and open fire.

use std::f32::consts::PI;

use glam::Vec3;

use crate::game::fx::Fx;
use crate::game::player::Bullet;
use crate::game::world::World;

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

pub struct Police {
    pub officers: Vec<Officer>,
    seed: u32,
}

impl Police {
    pub fn new() -> Police {
        Police { officers: Vec::new(), seed: 0x9e37_79b9 }
    }

    pub fn alive_count(&self, near: Vec3, radius: f32) -> usize {
        self.officers.iter().filter(|o| !o.dead && o.pos.distance(near) < radius).count()
    }

    pub fn spawn_pair(&mut self, at: Vec3, yaw: f32, car: usize) {
        for k in 0..2 {
            let side = if k == 0 { 1.6 } else { -1.6 };
            let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
            self.officers.push(Officer {
                pos: at + right * side + Vec3::new(0.0, 0.0, 0.0),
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

    pub fn clear(&mut self) {
        self.officers.clear();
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
                let strafe = Vec3::new(-dir.z, 0.0, dir.x) * ((o.anim * 1.3 + i as f32).sin() * 0.25);
                dir = (dir + strafe).normalize_or_zero();
            } else if hunting && dist <= 10.0 {
                let side = Vec3::new(to.z, 0.0, -to.x).normalize_or_zero();
                dir = side * ((o.anim * 1.7 + i as f32 * 2.0).sin() * 0.5);
            } else if !hunting {
                // idle: wander back to the station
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
            o.gait_phase = super::peds::advance_gait(o.gait_phase,
                Vec3::new(o.pos.x - previous.x, 0.0, o.pos.z - previous.z).length(), o.vel.length());

            // shoot
            if hunting && dist < 30.0 && o.fire_cd <= 0.0 {
                let eye = o.pos + Vec3::Y * 1.5;
                let target = player_eye;
                if !world.seg_blocked(eye, target) {
                    let aim = (target - eye).normalize_or_zero();
                    let spread = 0.05;
                    let sx = (rnd(&mut seed) - 0.5) * spread;
                    let sy = (rnd(&mut seed) - 0.5) * spread;
                    let v = (aim + Vec3::new(sx, sy, sx * 0.5)).normalize_or_zero() * 52.0;
                    bullets.push(Bullet::new(eye, v, if player_in_car { 7.0 } else { 9.0 }, false));
                    fx.muzzle(eye, aim);
                    o.fire_cd = 0.85 + rnd(&mut seed) * 0.9;
                    let pan = rnd(&mut seed);
                    fx.smoke(eye + aim * 0.4 + Vec3::new(pan * 0.1, 0.0, 0.0), 1, 0.25, 0.35);
                } else {
                    o.fire_cd = 0.4;
                }
            }
        }
        // drop corpses after a while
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

fn rnd(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed & 0xffffff) as f32 / 0xffffff as f32
}
