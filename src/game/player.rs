// Player state: on-foot movement, weapons, health, wanted level, missions.

use glam::{Vec3, Vec3Swizzles};

use crate::game::car::Car;
use crate::game::wanted_system::Wanted;
use crate::game::world::World;

pub struct FootMove {
    pub dir: Vec3,
    pub sprint: bool,
    pub jump: bool,
    pub descend: bool,
}

pub const W_PISTOL: usize = 1;
pub const W_RPG: usize = 5;
pub const WEAPON_SLOTS: usize = 6;
const HUNGER_RATE: f32 = 0.10;
const SWIMMING_HUNGER_RATE: f32 = 0.15;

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

pub const WEAPONS: [WeaponSpec; WEAPON_SLOTS] = [
    WeaponSpec {
        name: "КУЛАКИ",
        dmg: 26.0,
        rate: 0.42,
        spread: 0.0,
        auto: false,
        capacity: 0,
        pellets: 1,
        range: 2.1,
        recoil: 0.0,
    },
    WeaponSpec {
        name: "ПИСТОЛЕТ",
        dmg: 34.0,
        rate: 0.24,
        spread: 0.012,
        auto: false,
        capacity: 12,
        pellets: 1,
        range: 85.0,
        recoil: 0.028,
    },
    WeaponSpec {
        name: "ПП «ОСА»",
        dmg: 15.0,
        rate: 0.08,
        spread: 0.026,
        auto: true,
        capacity: 30,
        pellets: 1,
        range: 72.0,
        recoil: 0.018,
    },
    WeaponSpec {
        name: "ДРОБОВИК",
        dmg: 15.0,
        rate: 0.68,
        spread: 0.083,
        auto: false,
        capacity: 6,
        pellets: 7,
        range: 45.0,
        recoil: 0.072,
    },
    WeaponSpec {
        name: "ВИНТОВКА",
        dmg: 29.0,
        rate: 0.12,
        spread: 0.016,
        auto: true,
        capacity: 25,
        pellets: 1,
        range: 115.0,
        recoil: 0.032,
    },
    WeaponSpec {
        name: "РПГ",
        dmg: 220.0,
        rate: 1.15,
        spread: 0.004,
        auto: false,
        capacity: 1,
        pellets: 1,
        range: 160.0,
        recoil: 0.11,
    },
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
        Bullet {
            pos,
            vel,
            dmg,
            life: 1.6,
            from_player,
        }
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
    pub owned: [bool; WEAPON_SLOTS],
    pub magazine: [u32; WEAPON_SLOTS],
    pub ammo: [u32; WEAPON_SLOTS],
    pub grenades: u32,
    pub car: Option<usize>,
    pub dead: bool,
    pub dead_t: f32,
    pub hunger: f32,
    pub breath: f32,
    pub swimming: bool,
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
            owned: [true, true, false, false, false, false],
            magazine: [0, 12, 0, 0, 0, 0],
            ammo: [0, 30, 0, 0, 0, 0],
            grenades: 1,
            car: None,
            dead: false,
            dead_t: 0.0,
            hunger: 100.0,
            breath: 100.0,
            swimming: false,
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
        if !self.owned.get(slot).copied().unwrap_or(false) || WEAPONS.get(slot).is_none() {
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
        let Some(spec) = WEAPONS.get(slot) else {
            return;
        };
        let (Some(mag), Some(ammo)) = (self.magazine.get(slot), self.ammo.get(slot)) else {
            return;
        };
        if spec.capacity > 0 && self.reload_cd <= 0.0 && *mag < spec.capacity && *ammo > 0 {
            self.reload_cd = match slot {
                3 => 1.65,
                W_RPG => 2.4,
                _ => 1.05,
            };
        }
    }

    pub fn update_weapon(&mut self, dt: f32) {
        if !dt.is_finite() || dt < 0.0 {
            return;
        }
        self.fire_cd = (self.fire_cd - dt).max(0.0);
        self.recoil = (self.recoil - dt * 4.4).max(0.0);
        if self.reload_cd > 0.0 {
            self.reload_cd = (self.reload_cd - dt).max(0.0);
            if self.reload_cd == 0.0 {
                let slot = self.weapon;
                let Some(spec) = WEAPONS.get(slot) else {
                    return;
                };
                let (Some(mag), Some(ammo)) =
                    (self.magazine.get_mut(slot), self.ammo.get_mut(slot))
                else {
                    return;
                };
                let rounds = spec.capacity.saturating_sub(*mag).min(*ammo);
                *mag += rounds;
                *ammo -= rounds;
            }
        }
    }

    pub fn update_foot(&mut self, dt: f32, world: &mut World, mv: &FootMove, cars: &[Car]) {
        let surface = world.water_zone_at(self.pos.xz()).map(|zone| zone.surface);
        let mut swimming = surface.map(|surface| self.pos.y < surface + 0.2).unwrap_or(false);
        let horizontal_dir = Vec3::new(mv.dir.x, 0.0, mv.dir.z);
        if swimming {
            let speed = if mv.sprint { 4.2 } else { 2.7 };
            let target = horizontal_dir * speed;
            let blend = (dt * 6.0).min(1.0);
            self.vel.x += (target.x - self.vel.x) * blend;
            self.vel.z += (target.z - self.vel.z) * blend;
            let Some(surface) = surface else { return };
            let vertical = if mv.jump {
                2.6
            } else if mv.descend {
                -2.6
            } else {
                ((surface - 1.05 - self.pos.y) * 2.2).clamp(-1.2, 1.2)
            };
            self.vy += (vertical - self.vy) * blend;
            self.pos.y += self.vy * dt;
            let floor = world.ground_height(self.pos.x, self.pos.z) + 0.3;
            if self.pos.y < floor {
                self.pos.y = floor;
                self.vy = self.vy.max(0.0);
            }
            if self.pos.y >= surface + 0.15 && self.vy > 0.0 {
                swimming = false;
                self.on_ground = false;
            }
        } else {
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
            let target = horizontal_dir * speed;
            self.vel += (target - self.vel) * (dt * 12.0).min(1.0);
            self.vel.y = 0.0;
        }
        self.swimming = swimming;
        if Vec3::new(self.vel.x, 0.0, self.vel.z).length_squared() > 0.15 {
            self.yaw = self.vel.x.atan2(self.vel.z);
            self.anim += dt * self.vel.length() * if swimming { 1.5 } else { 1.9 };
        }
        world.move_circle(&mut self.pos, self.vel * dt, 0.36);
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
            let side = d
                .dot(r)
                .clamp(-c.spec().width * 0.42, c.spec().width * 0.42);
            let closest = c.pos + f * along + r * side;
            let off = self.pos - closest;
            let dist = Vec3::new(off.x, 0.0, off.z).length();
            if dist < 0.55 {
                let n = if dist > 1e-3 {
                    Vec3::new(off.x, 0.0, off.z) / dist
                } else {
                    Vec3::new(f.z, 0.0, -f.x)
                };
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

    /// Advances survival needs. `eating` pauses hunger loss; `in_water` controls
    /// breath use and drowning. Invalid timesteps leave the needs unchanged.
    pub fn update_needs(&mut self, dt: f32, eating: bool, in_water: bool) {
        self.hunger = if self.hunger.is_finite() {
            self.hunger.clamp(0.0, 100.0)
        } else {
            100.0
        };
        self.breath = if self.breath.is_finite() {
            self.breath.clamp(0.0, 100.0)
        } else {
            100.0
        };
        self.swimming = in_water;
        if !dt.is_finite() || dt < 0.0 || self.dead {
            return;
        }

        let hunger_rate = if self.swimming { SWIMMING_HUNGER_RATE } else { HUNGER_RATE };
        if !eating {
            self.hunger = (self.hunger - hunger_rate * dt).max(0.0);
        }
        let breath_before = self.breath;
        if self.swimming {
            self.breath = (self.breath - 12.0 * dt).max(0.0);
        } else {
            self.breath = (self.breath + 20.0 * dt).min(100.0);
        }

        let drowning_time = if self.swimming {
            (dt - breath_before / 12.0).max(0.0)
        } else {
            0.0
        };
        let drowning = 14.0 * drowning_time;
        let starvation = if self.hunger <= 0.0 { 3.0 * dt } else { 0.0 };
        let damage = drowning + starvation;
        if damage > 0.0 {
            self.hp = (self.hp - damage).max(0.0);
            if self.hp <= 0.0 {
                self.dead = true;
                self.dead_t = 0.0;
            }
        }
    }

    /// Applies food satiety and returns the amount actually restored.
    pub fn eat(&mut self, food: f32) -> f32 {
        if !food.is_finite() || food <= 0.0 {
            return 0.0;
        }
        let hunger = if self.hunger.is_finite() {
            self.hunger.clamp(0.0, 100.0)
        } else {
            100.0
        };
        let restored = (100.0 - hunger).min(food);
        self.hunger = hunger + restored;
        restored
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpg_has_a_sixth_slot_rockets_and_a_slow_reload() {
        let mut player = Player::new(Vec3::ZERO);
        assert_eq!(WEAPONS.len(), 6);
        assert_eq!(W_RPG, 5);
        assert_eq!(player.owned.len(), WEAPON_SLOTS);
        assert_eq!(player.magazine.len(), WEAPON_SLOTS);
        assert_eq!(player.ammo.len(), WEAPON_SLOTS);
        assert!(!player.owned[W_RPG]);
        assert!(!player.select_weapon(W_RPG));

        let rpg = &WEAPONS[W_RPG];
        assert_eq!(rpg.name, "РПГ");
        assert!(rpg.dmg >= 200.0);
        assert!(rpg.rate >= 1.0);
        assert!(rpg.spread < WEAPONS[W_PISTOL].spread);
        assert_eq!(rpg.capacity, 1);
        assert!(!rpg.auto);

        player.owned[W_RPG] = true;
        player.magazine[W_RPG] = 0;
        player.ammo[W_RPG] = 3;
        assert!(player.select_weapon(W_RPG));
        player.start_reload();
        assert_eq!(player.reload_cd, 2.4);
        player.update_weapon(2.4);
        assert_eq!(player.magazine[W_RPG], 1);
        assert_eq!(player.ammo[W_RPG], 2);
        assert!(!player.select_weapon(WEAPON_SLOTS));
        player.weapon = WEAPON_SLOTS;
        player.start_reload();
        player.update_weapon(1.0);
    }

    #[test]
    fn hunger_changes_with_time_and_food_clamps_to_full() {
        let mut player = Player::new(Vec3::ZERO);
        player.update_needs(100.0, false, false);
        assert!(player.hunger < 100.0);
        let hungry = player.hunger;
        assert!((hungry - 90.0).abs() < 1e-4);
        player.update_needs(100.0, true, false);
        assert_eq!(player.hunger, hungry);
        assert_eq!(player.eat(20.0), 10.0);
        assert_eq!(player.eat(1_000.0), 0.0);
        assert_eq!(player.hunger, 100.0);
        assert_eq!(player.eat(50.0), 0.0);
        assert_eq!(player.eat(f32::NAN), 0.0);

        player.update_needs(f32::NAN, false, false);
        assert_eq!(player.hunger, 100.0);
    }

    #[test]
    fn hunger_lasts_long_enough_to_reach_a_restaurant() {
        let mut player = Player::new(Vec3::ZERO);
        player.update_needs(600.0, false, false);
        assert!((player.hunger - 40.0).abs() < 0.01, "ten minutes should leave 40% hunger: {}", player.hunger);
        assert_eq!(player.hp, 100.0);

        let mut swimmer = Player::new(Vec3::ZERO);
        swimmer.update_needs(10.0, false, true);
        assert!((swimmer.hunger - 98.5).abs() < 0.01);
    }

    #[test]
    fn water_consumes_breath_drowns_and_recovers_on_land() {
        let mut player = Player::new(Vec3::ZERO);
        player.update_needs(2.0, false, true);
        assert!(player.swimming);
        assert_eq!(player.breath, 76.0);
        assert_eq!(player.hp, 100.0);
        player.update_needs(5.0, false, true);
        assert_eq!(player.breath, 16.0);
        assert_eq!(player.hp, 100.0);
        player.update_needs(2.0, false, true);
        assert_eq!(player.breath, 0.0);
        assert!((player.hp - (100.0 - 14.0 * (2.0 - 16.0 / 12.0))).abs() < 1e-4);
        player.update_needs(5.0, false, true);
        assert_eq!(player.breath, 0.0);
        assert!((player.hp - (100.0 - 14.0 * (7.0 - 16.0 / 12.0))).abs() < 1e-4);
        assert!(!player.dead);

        player.update_needs(5.0, false, false);
        assert!(!player.swimming);
        assert_eq!(player.breath, 100.0);
        assert!((player.hp - (100.0 - 14.0 * (7.0 - 16.0 / 12.0))).abs() < 1e-4);
        player.update_needs(100.0, false, true);
        assert!(player.dead);
        assert_eq!(player.hp, 0.0);
    }

    #[test]
    fn swimming_moves_once_at_controlled_speed_and_supports_diving() {
        use glam::Vec2;
        use crate::game::world::{tests::test_world, Aabb, WaterKind, WaterZone};

        let mut world = test_world();
        world.water.push(WaterZone {
            kind: WaterKind::Pool,
            bb: Aabb {
                min: Vec2::new(-10.0, -10.0),
                max: Vec2::new(10.0, 10.0),
                height: 0.2,
            },
            surface: 2.0,
            depth: 4.0,
        });
        let mut player = Player::new(Vec3::new(-5.0, 1.3, 0.0));
        let mut movement = FootMove {
            dir: Vec3::X,
            sprint: false,
            jump: false,
            descend: false,
        };
        for _ in 0..60 {
            player.update_foot(1.0 / 60.0, &mut world, &movement, &[]);
        }
        assert!(player.swimming);
        let horizontal = player.pos.x + 5.0;
        assert!(horizontal > 2.0 && horizontal < 2.75);

        movement.dir = Vec3::ZERO;
        player.vy = 0.0;
        let before = player.pos.y;
        movement.jump = true;
        player.update_foot(0.1, &mut world, &movement, &[]);
        assert!(player.pos.y > before);

        movement.jump = false;
        movement.descend = true;
        player.vy = 0.0;
        let before = player.pos.y;
        player.update_foot(0.1, &mut world, &movement, &[]);
        assert!(player.pos.y < before);
    }

    #[test]
    fn starvation_damages_only_after_hunger_reaches_zero() {
        let mut player = Player::new(Vec3::ZERO);
        player.hunger = 0.0;
        player.update_needs(2.0, false, false);
        assert_eq!(player.hp, 94.0);
        player.update_needs(100.0, true, false);
        assert!(player.dead);
    }
}
