// Player state: on-foot movement, weapons, health, wanted level, missions.

use glam::Vec3;

use crate::game::car::Car;
use crate::game::wanted_system::Wanted;
use crate::game::world::World;

pub struct FootMove {
    pub dir: Vec3,
    pub sprint: bool,
    pub jump: bool,
}

pub const W_PISTOL: usize = 1;

pub struct WeaponSpec {
    pub name: &'static str,
    pub dmg: f32,
    pub rate: f32,
    pub spread: f32,
    pub auto: bool,
    pub capacity: u32,
    pub pellets: u32,
    pub range: f32,
    pub recoil: f32,
}

pub const WEAPONS: [WeaponSpec; 5] = [
    WeaponSpec { name: "КУЛАКИ", dmg: 26.0, rate: 0.42, spread: 0.0, auto: false, capacity: 0, pellets: 1, range: 2.1, recoil: 0.0 },
    WeaponSpec { name: "ПИСТОЛЕТ", dmg: 34.0, rate: 0.24, spread: 0.012, auto: false, capacity: 12, pellets: 1, range: 85.0, recoil: 0.028 },
    WeaponSpec { name: "ПП «ОСА»", dmg: 15.0, rate: 0.08, spread: 0.026, auto: true, capacity: 30, pellets: 1, range: 72.0, recoil: 0.018 },
    WeaponSpec { name: "ДРОБОВИК", dmg: 15.0, rate: 0.68, spread: 0.083, auto: false, capacity: 6, pellets: 7, range: 45.0, recoil: 0.072 },
    WeaponSpec { name: "ВИНТОВКА", dmg: 29.0, rate: 0.12, spread: 0.016, auto: true, capacity: 25, pellets: 1, range: 115.0, recoil: 0.032 },
];

pub struct Bullet {
    pub pos: Vec3,
    pub vel: Vec3,
    pub dmg: f32,
    pub life: f32,
    pub from_player: bool,
}

impl Bullet {
    pub fn new(pos: Vec3, vel: Vec3, dmg: f32, from_player: bool) -> Bullet {
        Bullet { pos, vel, dmg, life: 1.6, from_player }
    }
}

pub struct Grenade {
    pub pos: Vec3,
    pub vel: Vec3,
    pub fuse: f32,
    pub spin: f32,
}

pub struct Player {
    pub pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub hp: f32,
    pub armor: f32,
    pub money: u32,
    pub weapon: usize,
    pub owned: [bool; 5],
    pub magazine: [u32; 5],
    pub ammo: [u32; 5],
    pub grenades: u32,
    pub car: Option<usize>,
    pub dead: bool,
    pub dead_t: f32,
    pub wanted: Wanted,
    pub anim: f32,
    pub fire_cd: f32,
    pub reload_cd: f32,
    pub recoil: f32,
    pub aiming: bool,
    pub vy: f32,
    pub on_ground: bool,
    pub shake: f32,
    pub throw_cd: f32,
    pub spray_cd: f32,
    pub gait_phase: f32,
    pub melee_t: f32,
}

impl Player {
    pub fn new(pos: Vec3) -> Player {
        Player {
            pos,
            vel: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            hp: 100.0,
            armor: 0.0,
            money: 240,
            weapon: W_PISTOL,
            owned: [true, true, false, false, false],
            magazine: [0, 12, 0, 0, 0],
            ammo: [0, 30, 0, 0, 0],
            grenades: 1,
            car: None,
            dead: false,
            dead_t: 0.0,
            wanted: Wanted::default(),
            anim: 0.0,
            fire_cd: 0.0,
            reload_cd: 0.0,
            recoil: 0.0,
            aiming: false,
            vy: 0.0,
            on_ground: true,
            shake: 0.0,
            throw_cd: 0.0,
            spray_cd: 0.0,
            gait_phase: 0.0,
            melee_t: -1.0,
        }
    }

    pub fn eye(&self) -> Vec3 {
        self.pos + Vec3::new(0.0, 1.56, 0.0)
    }

    pub fn damage(&mut self, d: f32) -> bool {
        if self.dead {
            return true;
        }
        let mut left = d;
        if self.armor > 0.0 {
            let absorb = self.armor.min(left * 0.6);
            self.armor -= absorb;
            left -= absorb;
        }
        self.hp -= left;
        self.shake = (self.shake + 0.25).min(0.9);
        if self.hp <= 0.0 {
            self.hp = 0.0;
            self.dead = true;
            self.dead_t = 0.0;
            return true;
        }
        false
    }

    pub fn crime(&mut self, amount: f32) {
        self.wanted.report(amount);
    }

    pub fn select_weapon(&mut self, slot: usize) -> bool {
        if !self.owned.get(slot).copied().unwrap_or(false) {
            return false;
        }
        if self.weapon != slot {
            self.weapon = slot;
            self.reload_cd = 0.0;
        }
        true
    }

    pub fn start_reload(&mut self) {
        let slot = self.weapon;
        if self.reload_cd <= 0.0 && self.magazine[slot] < WEAPONS[slot].capacity && self.ammo[slot] > 0 {
            self.reload_cd = if slot == 3 { 1.65 } else { 1.05 };
        }
    }

    pub fn update_weapon(&mut self, dt: f32) {
        self.fire_cd = (self.fire_cd - dt).max(0.0);
        self.recoil = (self.recoil - dt * 4.4).max(0.0);
        if self.reload_cd > 0.0 {
            self.reload_cd = (self.reload_cd - dt).max(0.0);
            if self.reload_cd == 0.0 {
                let slot = self.weapon;
                let rounds = WEAPONS[slot].capacity.saturating_sub(self.magazine[slot]).min(self.ammo[slot]);
                self.magazine[slot] += rounds;
                self.ammo[slot] -= rounds;
            }
        }
    }

    pub fn update_foot(&mut self, dt: f32, world: &World, mv: &FootMove, cars: &[Car]) {
        let speed = if mv.sprint { 6.2 } else { 3.5 };
        if mv.jump && self.on_ground {
            self.vy = 7.2;
            self.on_ground = false;
        }
        self.vy -= 22.0 * dt;
        self.pos.y += self.vy * dt;
        let gh = world.ground_height(self.pos.x, self.pos.z);
        if self.pos.y <= gh {
            self.pos.y = gh;
            self.vy = 0.0;
            self.on_ground = true;
        }
        let target = Vec3::new(mv.dir.x, 0.0, mv.dir.z) * speed;
        self.vel += (target - self.vel) * (dt * 12.0).min(1.0);
        if self.vel.length_squared() > 0.15 {
            self.yaw = self.vel.x.atan2(self.vel.z);
            self.anim += dt * self.vel.length() * 1.9;
        }
        self.pos += self.vel * dt;
        world.collide_circle(&mut self.pos, 0.36);
        world.clamp_point(&mut self.pos);

        // shove out of cars, take damage if one is fast
        for c in cars.iter() {
            if !c.alive {
                continue;
            }
            let f = c.forward();
            let r = Vec3::new(f.z, 0.0, -f.x);
            let d = self.pos - c.pos;
            let along = d.dot(f).clamp(-c.spec().len * 0.5, c.spec().len * 0.5);
            let side = d.dot(r).clamp(-c.spec().width * 0.42, c.spec().width * 0.42);
            let closest = c.pos + f * along + r * side;
            let off = self.pos - closest;
            let dist = Vec3::new(off.x, 0.0, off.z).length();
            if dist < 0.55 {
                let n = if dist > 1e-3 { Vec3::new(off.x, 0.0, off.z) / dist } else { Vec3::new(f.z, 0.0, -f.x) };
                self.pos += n * (0.55 - dist);
                if c.vel.length() > 5.0 {
                    self.damage(c.vel.length() * 0.85);
                    self.vel += c.vel * 0.6 + n * 2.0;
                    self.shake = 0.7;
                }
            }
        }
        self.throw_cd = (self.throw_cd - dt).max(0.0);
        self.shake = (self.shake - dt * 1.6).max(0.0);
    }

    pub fn heal(&mut self, v: f32) -> bool {
        if self.hp >= 100.0 {
            return false;
        }
        self.hp = (self.hp + v).min(100.0);
        true
    }

    pub fn add_armor(&mut self, v: f32) -> bool {
        if self.armor >= 100.0 {
            return false;
        }
        self.armor = (self.armor + v).min(100.0);
        true
    }
}
