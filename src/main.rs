// FGA — Fake Grand Auto. Open-world crime sandbox on wgpu + winit, single exe.

mod assets;
mod assets_loader;
mod game;
mod gfx;
mod ui_menu;
mod vehicle_radio;

use std::collections::{BTreeMap, HashSet};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;
use std::time::Instant;

use glam::{Mat4, Vec2, Vec3, Vec3Swizzles};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use assets::Assets;
use game::car::{self, Car, CarMeshes, DoorSide, Driver, KIND_POLICE, KIND_SEDAN, KIND_SPORT, KIND_SUV, KIND_VAN};
use game::cheats::{CheatEffect, CheatState};
use game::controls::{Action, Bindings};
use game::interiors::{Interior, InteriorCatalog, InteriorNpcState};
use game::fx::Fx;
use game::peds::{self, Appearance, CharacterAction, CharacterBatch, CharacterPose, Ped, PedMeshes, PED_CAT, PED_CIV, PED_DOG, PED_GANG, TOP_HOODIE, TOP_TEE};
use game::jobs::{CarId, JobBoard, JobCar, JobKind, JobStatus, SavedJob, SavedJobState};
use game::places::{Place, PlaceKind, PlaceRegistry};
use game::player::{Bullet, FootMove, Grenade, Player, WEAPONS, WEAPON_SLOTS, W_RPG};
use game::police::{self, AirMeshes, Police};
use game::shops::{self, ClothingSlot, Outfit, Profile, ShopKind, Wardrobe, WeaponAction, WEAPONS_CATALOG};
use game::world::{self, Rng, World, N};
use game::world_map::{MapView, Marker, MarkerKind};
use vehicle_radio::{AudioMixer, Effect};
use gfx::mesh::MeshBuilder;
use gfx::renderer::{Atmosphere, Camera, DrawData, Instance, Renderer};
use gfx::ui::{self, Align, UiRenderer, FONT_BOLD, FONT_UI};

const VERSION: &str = "1.1 BETA";
const CITIES: [&str; 4] = ["ЛАЙМ-СИТИ", "ПОРТ-ФЕЙК", "СТАЛЬНОЙ БЕРЕГ", "НЬЮ-КОСТ"];
const WEEKDAYS: [&str; 7] = ["ПН", "ВТ", "СР", "ЧТ", "ПТ", "СБ", "ВС"];
const WEATHER: [&str; 4] = ["ЯСНО", "ОБЛАЧНО", "ДОЖДЬ", "ТУМАН"];
const MENU_ITEMS: usize = 8;
const PAUSE_ITEMS: usize = 9;
const SET_ITEMS: usize = 9;
const MAP_DESTINATIONS: [(PlaceKind, &str); 5] = [
    (PlaceKind::WeaponShop, "ОРУЖИЕ"),
    (PlaceKind::ClothingShop, "ОДЕЖДА"),
    (PlaceKind::GroceryShop, "ПРОДУКТЫ"),
    (PlaceKind::Restaurant, "РЕСТОРАН"),
    (PlaceKind::BusStop, "АВТОБУС"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Menu,
    Play,
    Pause,
    Settings,
    Controls,
    Wanted,
    Dead,
    Intro,
    Map,
    Shop(ShopKind),
    Slots,
    ConfirmSlot,
    Character,
    Cheats,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub preset: usize,
    pub renderscale: f32,
    pub fullscreen: bool,
    pub vsync: bool,
    pub sens: f32,
    pub volumes: [f32; 3],
    pub bindings: Bindings,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { preset: 2, renderscale: 0.85, fullscreen: false, vsync: true, sens: 0.0022, volumes: [0.35, 0.55, 0.65], bindings: Bindings::default() }
    }
}

#[derive(Clone, Default)]
pub struct Stats {
    pub missions: u32,
    pub failed: u32,
    pub killed_peds: u32,
    pub killed_cops: u32,
    pub jacked: u32,
    pub earned: u32,
    pub play_time: f32,
    pub distance: f32,
}

pub struct Pickup {
    pub pos: Vec3,
    pub kind: u8,
    pub cd: f32,
    pub phase: f32,
}

pub struct Hit {
    pub screen: u8,
    pub idx: usize,
    pub rect: [f32; 4],
}

pub struct Rocket {
    pub pos: Vec3,
    pub vel: Vec3,
    pub life: f32,
}

pub struct VehicleEntry {
    pub car: usize,
    pub time: f32,
    pub from: Vec3,
    pub exiting: bool,
}

#[derive(Clone, Copy)]
pub struct CamState {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov: f32,
}

#[derive(Default)]
pub struct Input {
    pub keys: HashSet<KeyCode>,
    pub dx: f32,
    pub dy: f32,
    pub lmb: bool,
    pub lmb_edge: bool,
    pub rmb: bool,
    pub pointer: Vec2,
    pub wheel: f32,
}

impl Input {
    pub fn down(&self, k: KeyCode) -> bool {
        self.keys.contains(&k)
    }
}

pub struct Game {
    pub world: World,
    pub places: PlaceRegistry,
    pub cars: Vec<Car>,
    base_cars: Vec<Car>,
    pub cm: CarMeshes,
    pub pm: PedMeshes,
    pub fx: Fx,
    pub peds: Vec<Ped>,
    base_peds: Vec<Ped>,
    pub player: Player,
    pub police: Police,
    pub air_meshes: AirMeshes,
    pub bullets: Vec<Bullet>,
    pub rockets: Vec<Rocket>,
    pub grenades: Vec<Grenade>,
    pub pickups: Vec<Pickup>,
    pub cop_ids: Vec<usize>,
    pub mode: Mode,
    pub overlay_from: Mode,
    pub settings: Settings,
    pub stats: Stats,
    pub cam: CamState,
    pub cam_yaw: f32,
    pub cam_pitch: f32,
    pub time: f32,
    pub minutes: f32,
    pub day: u32,
    pub weather: usize,
    pub toast: String,
    pub toast_t: f32,
    pub flash: f32,
    pub alarm: f32,
    pub intro_t: f32,
    pub started: bool,
    pub city: &'static str,
    pub quit: bool,
    pub menu_time: f32,
    pub menu_sel: usize,
    pub pause_sel: usize,
    pub set_sel: usize,
    pub hits: Vec<Hit>,
    pub pointer: Vec2,
    pub glow_flat: u32,
    pub pickup_meshes: [u32; 2],
    pub micro_box: u32,
    pub face_uv: [f32; 4],
    pub cat_uv: [f32; 4],
    pub dog_uv: [f32; 4],
    pub micro_uv: [f32; 4],
    pub sports_uv: [f32; 4],
    pub suv_uv: [f32; 4],
    pub cop_spawn_cd: f32,
    pub traffic_cd: f32,
    pub calm_t: f32,
    pub fps: f32,
    pub smoke_cd: f32,
    pub rng: Rng,
    pub earned_popup: f32,
    jobs: JobBoard,
    map: MapView,
    route_cd: f32,
    wardrobe: Wardrobe,
    owned_cars: Vec<usize>,
    player_car_deal: Option<usize>,
    interior_catalog: InteriorCatalog,
    interior: Option<Interior>,
    interior_return: Vec3,
    interior_states: BTreeMap<usize, Vec<InteriorNpcState>>,
    collected_secrets: BTreeMap<usize, bool>,
    cheats: CheatState,
    pool_admitted: bool,
    shop_sel: usize,
    nuclear_target: Option<usize>,
    preview_yaw: f32,
    preview_drag: bool,
    preview_pointer_x: f32,
    audio: Option<AudioMixer>,
    profile_enabled: bool,
    has_profile: bool,
    current_slot: Option<u8>,
    slots: Vec<shops::SlotInfo>,
    slot_sel: usize,
    slot_new: bool,
    pending_slot: Option<u8>,
    player_name: String,
    name_edit: String,
    rebinding: Option<Action>,
    skin_sel: usize,
    hair_sel: usize,
    horror_cd: f32,
    cheat_input: String,
    save_cd: f32,
    last_saved: Vec<u8>,
    headlights: bool,
    manual_siren: bool,
    last_seen: Vec3,
    jobs_car: Option<usize>,
    last_mode: Mode,
    mode_t: f32,
    footstep_cd: f32,
    footstep_phase: bool,
    vehicle_entry: Option<VehicleEntry>,
    active_bus: Option<usize>,
    bus_destination: Option<Place>,
    ride_time: f32,
    ride_origin: Vec3,
}

fn quad_mesh(tex: f32, w: f32, h: f32, uv: [f32; 4]) -> MeshBuilder {
    let mut m = MeshBuilder::new();
    m.quad(
        Vec3::new(-w * 0.5, -h * 0.5, 0.0),
        Vec3::new(w * 0.5, -h * 0.5, 0.0),
        Vec3::new(w * 0.5, h * 0.5, 0.0),
        Vec3::new(-w * 0.5, h * 0.5, 0.0),
        Vec3::Z,
        [[uv[0], uv[3]], [uv[2], uv[3]], [uv[2], uv[1]], [uv[0], uv[1]]],
        [1.0, 1.0, 1.0, 0.0],
        tex,
    );
    m
}

impl Game {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, r: &mut Renderer, assets: &Assets, seed: u32) -> Game {
        let mut world = world::build(r, device, assets);
        let places = PlaceRegistry::build(&world);
        r.ui.set_map(device, queue, world.map_dim, world.map_dim, &world.map);
        let cm = car::build_meshes(r, device, assets.uv(assets::TEX_WHEEL));
        let air_meshes = police::build_air_meshes(r, device);
        let pm = peds::build_meshes(r, device);
        let interior_catalog = game::interiors::InteriorCatalog::new(r, device);
        let fx = Fx::new(r, device);

        let mut glow_flat_b = MeshBuilder::new();
        glow_flat_b.ground_quad(Vec3::ZERO, 1.0, 1.0, 0.0, assets::TEX_GLOW, [1.0, 1.0], [1.0, 1.0, 1.0, 0.0]);
        let glow_flat = r.add_mesh(device, &glow_flat_b);

        let face_uv = assets.uv(assets::TEX_FACE);
        let cat_uv = assets.uv(assets::TEX_CAT);
        let dog_uv = assets.uv(assets::TEX_DOG);
        let micro_uv = assets.uv(assets::TEX_MICRO);
        let sports_uv = assets.uv(assets::TEX_SPORTS);
        let suv_uv = assets.uv(assets::TEX_SUV);

        let cat_bill = quad_mesh(assets::TEX_CAT, 0.95, 1.0, cat_uv);
        let dog_bill = quad_mesh(assets::TEX_DOG, 1.5, 1.15, dog_uv);
        let pickup_meshes = [r.add_mesh(device, &cat_bill), r.add_mesh(device, &dog_bill)];
        let mut mb = MeshBuilder::new();
        mb.box3(Vec3::new(0.0, 0.0, 0.0), Vec3::splat(0.5), assets::TEX_MICRO, 1.0, [1.0, 1.0, 1.0, 0.0]);
        let micro_box = r.add_mesh(device, &mb);

        let mut rng = Rng::new(seed);
        let mut cars: Vec<Car> = Vec::new();

        // parked cars from world
        for (i, (p, yaw)) in world.parked.iter().enumerate() {
            if i >= 24 {
                break;
            }
            let kind = match rng.next() % 8 {
                0 => KIND_SUV,
                1 => KIND_VAN,
                2 => KIND_SPORT,
                3 => car::KIND_LUXURY,
                4 => car::KIND_CLASSIC,
                _ => KIND_SEDAN,
            };
            let col = car::palette_color(&mut rng, kind);
            cars.push(Car::new(kind, *p, *yaw, col));
        }
        // showroom duo near the garage
        let g = world.garage;
        cars.push(Car::new(KIND_SPORT, g + Vec3::new(4.5, 0.0, 3.0), FRAC_PI_2, car::hex_color(0x1d5fbf)));
        cars.push(Car::new(KIND_SUV, g + Vec3::new(8.0, 0.0, -1.5), FRAC_PI_2, car::hex_color(0xb8bcc4)));
        // police cruiser parked at the station
        let mut cruiser = Car::new(KIND_POLICE, world.police_station + Vec3::new(0.0, 0.0, 9.0), FRAC_PI_2, car::hex_color(0x141821));
        cruiser.driver = Driver::None;
        cars.push(cruiser);

        let traffic_avoid = world.start;
        for _ in 0..68 {
            if let Some(car) = car::spawn_traffic_car(&mut rng, &mut world, &cars, traffic_avoid) {
                cars.push(car);
            }
        }

        let mut peds: Vec<Ped> = Vec::new();
        for i in 0..176 {
            let p = if i < 112 { world.any_sidewalk_near(&mut rng, world.start, 135.0) } else { world.any_sidewalk(&mut rng) };
            peds.push(Ped::new(PED_CIV, p, &mut rng));
        }
        for place in places.places.iter().filter(|place| place.kind == PlaceKind::Apartment).take(28) {
            for _ in 0..2 {
                if let Some(building) = place.building {
                    if let Some(resident) = Ped::new_at_apartment_door(PED_CIV, building, &world, &mut rng) {
                        peds.push(resident);
                    }
                }
            }
        }
        for place in places.places.iter().filter(|place| matches!(place.kind, PlaceKind::Pool | PlaceKind::Amusement)) {
            for i in 0..18 {
                let mut spawned = false;
                for attempt in 0..8 {
                    let angle = i as f32 * 2.399 + attempt as f32 * 0.47;
                    let radius = 5.0 + (i % 4) as f32 * 3.5 + attempt as f32 * 0.6;
                    let mut pos = Vec3::new(place.pos.x + angle.cos() * radius, 0.0, place.pos.y + angle.sin() * radius);
                    pos.y = world.ground_height(pos.x, pos.z);
                    if world.water_at(pos.xz()).is_some() || world.collide_circle(&mut pos, 0.4).is_some() {
                        continue;
                    }
                    peds.push(Ped::new(PED_CIV, pos, &mut rng));
                    spawned = true;
                    break;
                }
                if !spawned {
                    break;
                }
            }
        }
        if let Some(gang) = places.nearest(Vec2::new(-352.0, -352.0), |kind| kind == PlaceKind::Gang) {
            for i in 0..12 {
                let angle = i as f32 * TAU / 12.0;
                let pos = Vec3::new(gang.pos.x + angle.cos() * 7.0, 0.0, gang.pos.y + angle.sin() * 7.0);
                let mut member = Ped::new(PED_GANG, pos, &mut rng);
                member.color = [0.18, 0.025, 0.035, 1.0];
                member.home = Some(pos);
                peds.push(member);
            }
        }
        for _ in 0..4 {
            let p = world.any_sidewalk(&mut rng);
            peds.push(Ped::new(PED_CAT, p + Vec3::new(1.5, 0.0, 1.0), &mut rng));
        }
        for _ in 0..4 {
            let p = world.any_sidewalk(&mut rng);
            peds.push(Ped::new(PED_DOG, p - Vec3::new(1.5, 0.0, 1.0), &mut rng));
        }

        let mut pickups: Vec<Pickup> = Vec::new();
        for (i, p) in world.micro_spots.iter().enumerate() {
            pickups.push(Pickup { pos: *p, kind: (i % 3) as u8, cd: 0.0, phase: rng.range(0.0, 6.0) });
        }

        let player = Player::new(world.start + Vec3::new(0.0, 0.0, -6.0));
        let cam = CamState { eye: Vec3::new(120.0, 90.0, 170.0), target: Vec3::new(0.0, 8.0, 0.0), fov: 55.0 };
        let city_idx = (seed as usize) % CITIES.len();
        let jobs = JobBoard::new(&world);
        let map_extent = world.map_extent;
        let danger_zone = world.danger_zone;
        let mut map = MapView::new(map_extent);
        map.set_danger_zone(Some([
            danger_zone.min.x,
            danger_zone.min.y,
            danger_zone.max.x,
            danger_zone.max.y,
        ]));
        let last_seen = player.pos;

        let base_cars = cars.clone();
        let base_peds = peds.clone();
        let mut game = Game {
            world,
            places,
            cars,
            base_cars,
            cm,
            pm,
            fx,
            peds,
            base_peds,
            player,
            police: Police::new(),
            air_meshes,
            bullets: Vec::new(),
            rockets: Vec::new(),
            grenades: Vec::new(),
            pickups,
            cop_ids: Vec::new(),
            mode: Mode::Menu,
            overlay_from: Mode::Menu,
            settings: Settings::default(),
            stats: Stats::default(),
            cam,
            cam_yaw: 0.0,
            cam_pitch: -0.06,
            time: 0.0,
            minutes: 17.0 * 60.0 + 42.0,
            day: 3,
            weather: 0,
            toast: String::new(),
            toast_t: 0.0,
            flash: 0.0,
            alarm: 0.0,
            intro_t: 0.0,
            started: false,
            city: CITIES[city_idx],
            quit: false,
            menu_time: 0.0,
            menu_sel: 0,
            pause_sel: 0,
            set_sel: 0,
            hits: Vec::new(),
            pointer: Vec2::new(-100.0, -100.0),
            glow_flat,
            pickup_meshes,
            micro_box,
            face_uv,
            cat_uv,
            dog_uv,
            micro_uv,
            sports_uv,
            suv_uv,
            cop_spawn_cd: 4.0,
            traffic_cd: 2.0,
            calm_t: 0.0,
            fps: 60.0,
            smoke_cd: 0.0,
            rng,
            earned_popup: 0.0,
            jobs,
            map,
            route_cd: 0.0,
            wardrobe: Wardrobe::default(),
            owned_cars: Vec::new(),
            player_car_deal: None,
            interior_catalog,
            interior: None,
            interior_return: Vec3::ZERO,
            interior_states: BTreeMap::new(),
            collected_secrets: BTreeMap::new(),
            cheats: CheatState::default(),
            pool_admitted: false,
            shop_sel: 0,
            nuclear_target: None,
            preview_yaw: 0.0,
            preview_drag: false,
            preview_pointer_x: 0.0,
            audio: Some(AudioMixer::new()),
            profile_enabled: false,
            has_profile: false,
            current_slot: None,
            slots: (1..=shops::SAVE_SLOTS as u8).map(shops::slot_info).collect(),
            slot_sel: 0,
            slot_new: false,
            pending_slot: None,
            player_name: "КАРЛ ДЖОНСОН".to_owned(),
            name_edit: String::new(),
            rebinding: None,
            skin_sel: 0,
            hair_sel: 0,
            horror_cd: 0.0,
            cheat_input: String::new(),
            save_cd: 0.0,
            last_saved: Vec::new(),
            headlights: true,
            manual_siren: false,
            last_mode: Mode::Menu,
            mode_t: 0.0,
            footstep_cd: 0.0,
            footstep_phase: false,
            vehicle_entry: None,
            active_bus: None,
            bus_destination: None,
            ride_time: 0.0,
            ride_origin: Vec3::ZERO,
            last_seen,
            jobs_car: None,
        };
        if let Ok((slot, profile)) = shops::first_save() {
            game.has_profile = true;
            game.current_slot = Some(slot);
            game.apply_profile(&profile);
            game.restore_session(&profile);
            game.last_saved = serde_json::to_vec(&profile).unwrap_or_default();
        }
        game
    }

    fn update_footsteps(&mut self, dt: f32, moved: f32, sprinting: bool) {
        self.footstep_cd = (self.footstep_cd - dt).max(0.0);
        if moved < 0.002 || !self.player.on_ground || self.footstep_cd > 0.0 { return; }
        self.footstep_phase = !self.footstep_phase;
        self.footstep_cd = if sprinting { 0.27 } else { 0.41 };
        if let Some(audio) = &self.audio {
            audio.play_variant(Effect::Step, if self.footstep_phase { 0.92 } else { 1.08 });
        }
    }

    fn damage_player(&mut self, amount: f32) -> bool {
        if self.cheats.infinite_health { return false; }
        let died = self.player.damage(amount);
        if let Some(audio) = &self.audio { audio.play(Effect::Hit); }
        died
    }

    fn toast(&mut self, s: &str) {
        self.toast = s.to_string();
        self.toast_t = 4.0;
    }

    fn navigate_to(&mut self, place: Place) {
        let target = if place.building.is_some() {
            Vec3::new(place.door.x, 0.12, place.door.y + 2.5)
        } else {
            Vec3::new(place.pos.x, 0.12, place.pos.y)
        };
        self.map.set_waypoint(target);
        let points = self.places.route_to(Vec2::new(self.player.pos.x, self.player.pos.z), place)
            .into_iter().map(|p| Vec3::new(p.x, 0.15, p.y)).collect();
        self.map.set_route(points, Some(place.id));
        self.route_cd = 2.0;
        self.toast(&format!("Маршрут: {}", place.name));
    }

    fn refresh_route(&mut self, dt: f32) {
        self.route_cd -= dt;
        let target = if let Some(id) = self.map.route_place() {
            self.places.get(id).map(|place| if place.building.is_some() { Vec3::new(place.door.x, 0.12, place.door.y + 2.5) } else { Vec3::new(place.pos.x, 0.12, place.pos.y) })
        } else {
            self.map.waypoint()
        };
        let Some(target) = target else { return };
        let stale = self.map.route().last().map(|p| p.distance(target) > 2.0).unwrap_or(true);
        if stale || self.route_cd <= 0.0 {
            let from = Vec2::new(self.player.pos.x, self.player.pos.z);
            let route = if let Some(id) = self.map.route_place() {
                self.places.get(id).map(|place| self.places.route_to(from, place))
            } else {
                Some(self.places.roads.route(from, Vec2::new(target.x, target.z)))
            };
            if let Some(route) = route {
                self.map.set_route(route.into_iter().map(|p| Vec3::new(p.x, 0.15, p.y)).collect(), self.map.route_place());
            }
            self.route_cd = 2.0;
        }
    }

    fn enter_building(&mut self) -> bool {
        if self.player.car.is_some() { return false; }
        let pos = Vec2::new(self.player.pos.x, self.player.pos.z);
        let place = self.places.places.iter().copied()
            .filter(|place| place.building.is_some() && place.kind.is_enterable())
            .filter(|place| place.building.map(|index| !self.world.building_is_destroyed(index)).unwrap_or(false))
            .min_by(|a, b| a.door.distance_squared(pos).partial_cmp(&b.door.distance_squared(pos)).unwrap_or(std::cmp::Ordering::Equal));
        let Some(place) = place else { return false };
        if place.door.distance(pos) > 3.4 { return false; }
        let states = self.interior_states.get(&place.id).map(Vec::as_slice).unwrap_or(&[]);
        let Some(interior) = self.interior_catalog.enter(place, &self.collected_secrets, states) else { return false };
        self.interior_return = Vec3::new(place.door.x, self.world.ground_height(place.door.x, place.door.y), place.door.y + 3.0);
        self.player.pos = Vec3::new(0.0, 0.0, 6.7);
        self.player.vel = Vec3::ZERO;
        self.player.yaw = PI;
        self.cam_yaw = PI;
        self.cam_pitch = 0.0;
        self.cam.eye = self.player.pos + Vec3::Y * 1.6;
        self.cam.target = self.cam.eye + Vec3::NEG_Z;
        self.interior = Some(interior);
        if let Some(audio) = &self.audio { audio.play(Effect::Door); }
        self.toast(&format!("Вход: {}", place.name));
        true
    }

    fn sync_interior_state(&mut self) {
        let Some(interior) = self.interior.as_ref() else { return };
        self.interior_states.insert(interior.place.id, interior.npc_states());
    }

    fn leave_interior(&mut self) {
        if self.interior.is_none() { return; }
        self.sync_interior_state();
        self.player.pos = self.interior_return;
        self.player.vel = Vec3::ZERO;
        self.player.yaw = 0.0;
        self.cam_yaw = 0.0;
        self.cam_pitch = -0.06;
        self.interior = None;
        if let Some(audio) = &self.audio { audio.play(Effect::Door); }
        self.save_cd = 0.0;
    }

    fn activate_cheat(&mut self, effect: CheatEffect) {
        effect.apply(&mut self.cheats);
        if effect == CheatEffect::AllWeapons {
            self.player.owned = [true; WEAPON_SLOTS];
            self.player.magazine = [WEAPONS[0].capacity, 120, 240, 80, 180, 8];
            self.player.ammo = [0, 600, 1200, 400, 900, 80];
        }
        if effect == CheatEffect::InfiniteHealth {
            self.player.hp = self.player.hp.max(100.0);
        }
        if effect == CheatEffect::FlyingCars {
            for car in &mut self.cars {
                if car.alive && !car.wrecked { car.flying = true; }
            }
            let up = short_key(&self.settings.bindings.label(Action::Jump));
            let down = short_key(&self.settings.bindings.label(Action::FlyDown));
            self.toast(&format!("Полёт машин: {up} — выше, {down} — ниже"));
        }
        self.toast(&format!("Чит активирован: {}", effect.name()));
        self.save_cd = 0.0;
    }

    fn interior_interact(&mut self) {
        let Some(interior) = self.interior.as_ref() else { return };
        if planar_distance(self.player.pos, interior.exit) < 2.2 {
            self.leave_interior();
            return;
        }
        if interior.is_horror_house() && planar_distance(self.player.pos, interior.template.secret) < 2.2 {
            let place_id = interior.place.id;
            let reward = self.interior.as_mut().and_then(Interior::claim_reward);
            if let Some(reward) = reward {
                self.collected_secrets.insert(place_id, true);
                self.player.money = self.player.money.saturating_add(reward);
                self.stats.earned = self.stats.earned.saturating_add(reward);
                self.sync_interior_state();
                self.toast(&format!("Тайник особняка: +${}", money(reward)));
                self.save_cd = 0.0;
            } else {
                self.toast("Тайник уже обыскан");
            }
            return;
        }
        if interior.secret_available && !interior.secret_collected && planar_distance(self.player.pos, interior.template.secret) < 2.2 {
            let collected = self.collected_secrets.values().filter(|collected| **collected).count();
            let effect = CheatEffect::ALL.into_iter().find(|candidate| !candidate.enabled(&self.cheats))
                .unwrap_or(CheatEffect::ALL[collected % CheatEffect::ALL.len()]);
            let code = effect.code();
            let id = interior.place.id;
            self.collected_secrets.insert(id, true);
            if let Some(current) = self.interior.as_mut() { current.secret_collected = true; }
            self.activate_cheat(effect);
            self.toast(&format!("Найден код {} — {}", code, effect.name()));
            return;
        }
        if let Some(counter) = interior.template.counter {
            if planar_distance(self.player.pos, counter) < 2.8 {
                match interior.place.kind {
                    PlaceKind::WeaponShop => { self.shop_sel = 0; self.mode = Mode::Shop(ShopKind::Weapons); }
                    PlaceKind::ClothingShop => { self.shop_sel = 0; self.mode = Mode::Shop(ShopKind::Clothes); }
                    PlaceKind::Restaurant => { self.shop_sel = 0; self.mode = Mode::Shop(ShopKind::Restaurant); }
                    PlaceKind::CarDealership => { self.shop_sel = 0; self.mode = Mode::Shop(ShopKind::Dealership); }
                    PlaceKind::NuclearSite => { self.shop_sel = 0; self.nuclear_target = None; self.mode = Mode::Shop(ShopKind::Nuclear); }
                    PlaceKind::GroceryShop => {
                        if self.player.money >= 25 {
                            self.player.money -= 25;
                            self.player.hp = (self.player.hp + 40.0).min(100.0);
                            let eaten = self.player.eat(35.0);
                            self.toast(&format!("Еда и вода: +{} сытости, +40 здоровья за $25", eaten as u32));
                            self.save_cd = 0.0;
                        } else { self.toast("Нужно $25"); }
                    }
                    _ => {}
                }
                return;
            }
        }
        let npc = interior.npcs.iter().enumerate()
            .filter(|(_, npc)| !npc.dead && !npc.robbed)
            .min_by(|(_, a), (_, b)| planar_distance(self.player.pos, a.pos).partial_cmp(&planar_distance(self.player.pos, b.pos)).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i);
        if let Some(index) = npc {
            let distance = planar_distance(self.player.pos, interior.npcs[index].pos);
            if distance < 2.3 {
                let reward = self.rng.irange(35, 130) as u32;
                if let Some(current) = self.interior.as_mut() { current.npcs[index].robbed = true; }
                self.sync_interior_state();
                self.player.money = self.player.money.saturating_add(reward);
                self.stats.earned = self.stats.earned.saturating_add(reward);
                self.player.crime(0.85);
                self.toast(&format!("Ограбление: +${}", money(reward)));
                self.save_cd = 0.0;
                return;
            }
        }
        self.toast("Рядом нет человека или предмета");
    }

    fn interior_prompt(&self) -> Option<String> {
        let interior = self.interior.as_ref()?;
        let key = short_key(&self.settings.bindings.label(Action::Interact));
        if planar_distance(self.player.pos, interior.exit) < 2.2 { return Some(format!("{key} — выйти из здания")); }
        if interior.is_horror_house() && planar_distance(self.player.pos, interior.template.secret) < 2.2 {
            return Some(format!("{key} — забрать $1000 из тайника"));
        }
        if interior.secret_available && !interior.secret_collected && planar_distance(self.player.pos, interior.template.secret) < 2.2 {
            return Some(format!("{key} — забрать секретный чит-код"));
        }
        let at_counter = interior.template.counter.map(|p| planar_distance(self.player.pos, p) < 2.8).unwrap_or(false);
        if !at_counter && interior.npcs.iter().any(|npc| !npc.dead && !npc.robbed && planar_distance(self.player.pos, npc.pos) < 2.3) {
            return Some(format!("{key} — ограбить человека"));
        }
        if interior.template.counter.map(|p| planar_distance(self.player.pos, p) < 2.8).unwrap_or(false) {
            return Some(match interior.place.kind {
                PlaceKind::GroceryShop => format!("{key} — купить еду за $25"),
                PlaceKind::WeaponShop => format!("{key} — открыть оружейный магазин"),
                PlaceKind::ClothingShop => format!("{key} — открыть магазин одежды"),
                PlaceKind::Restaurant => format!("{key} — заказать еду"),
                PlaceKind::CarDealership => format!("{key} — купить или продать автомобиль"),
                PlaceKind::NuclearSite => format!("{key} — открыть ядерный терминал"),
                _ => format!("{key} — взаимодействовать"),
            });
        }
        None
    }

    fn world_prompt(&self) -> Option<String> {
        if self.player.car.is_some() || self.interior.is_some() { return None; }
        let pos = Vec2::new(self.player.pos.x, self.player.pos.z);
        let place = self.places.nearest_access(pos, |kind| matches!(kind, PlaceKind::BusStop | PlaceKind::Pool | PlaceKind::Amusement))?;
        let target = place.access_point();
        let distance = (pos - target).length();
        if distance >= 6.0 { return None; }
        let key = short_key(&self.settings.bindings.label(Action::Interact));
        Some(match place.kind {
            PlaceKind::BusStop => format!("{key} — вызвать автобус и сесть · $12"),
            PlaceKind::Pool if self.pool_admitted => format!("{key} — билет уже куплен · пройти в бассейн"),
            PlaceKind::Pool => format!("{key} — купить билет в бассейн · $15"),
            PlaceKind::Amusement => format!("{key} — прокатиться на колесе обозрения · $20"),
            _ => String::new(),
        })
    }

    fn action_down(&self, input: &Input, action: Action) -> bool {
        input.down(self.settings.bindings.key(action))
    }

    fn update_interior(&mut self, dt: f32, input: &Input) {
        self.player.update_needs(dt, false, false);
        self.cam_yaw = wrap_angle(self.cam_yaw - input.dx * self.settings.sens);
        self.cam_pitch = (self.cam_pitch - input.dy * self.settings.sens).clamp(-0.85, 0.55);
        self.player.update_weapon(dt);
        self.player.aiming = input.rmb && self.player.weapon > 0;
        if self.player.melee_t >= 0.0 {
            self.player.melee_t += dt / 0.42;
            if self.player.melee_t > 1.0 { self.player.melee_t = -1.0; }
        }
        let forward = (self.action_down(input, Action::Forward) as i32 - self.action_down(input, Action::Back) as i32) as f32;
        let side = (self.action_down(input, Action::Right) as i32 - self.action_down(input, Action::Left) as i32) as f32;
        let fwd = Vec3::new(self.cam_yaw.sin(), 0.0, self.cam_yaw.cos());
        let right = Vec3::new(self.cam_yaw.cos(), 0.0, -self.cam_yaw.sin());
        let mut direction = fwd * forward + right * side;
        if direction.length_squared() > 1.0 { direction = direction.normalize(); }
        let speed = if self.action_down(input, Action::Sprint) { 6.7 } else { 4.1 };
        self.player.vel = direction * speed;
        let previous = self.player.pos;
        let delta = self.player.vel * dt;
        if let Some(interior) = self.interior.as_mut() {
            interior.move_circle(&mut self.player.pos, delta, 0.36);
        }
        let moved = Vec3::new(self.player.pos.x - previous.x, 0.0, self.player.pos.z - previous.z).length();
        self.player.gait_phase = peds::advance_gait(self.player.gait_phase, moved, self.player.vel.length());
        self.update_footsteps(dt, moved, self.action_down(input, Action::Sprint));
        if direction.length_squared() > 0.01 {
            self.player.yaw = wrap_angle(self.player.yaw + wrap_angle(self.cam_yaw - self.player.yaw) * (dt * 12.0).min(1.0));
        }
        self.handle_shoot(input);
        self.horror_cd = (self.horror_cd - dt).max(0.0);
        let horror_hit = if let Some(interior) = self.interior.as_mut() {
            interior.update_horror(dt, self.player.pos);
            let hit = interior.is_horror_house() && self.horror_cd <= 0.0
                && interior.stalker.and_then(|index| interior.npcs.get(index))
                    .map(|stalker| !stalker.dead && stalker.pos.distance(self.player.pos) < 1.15)
                    .unwrap_or(false);
            for npc in &mut interior.npcs {
                if npc.dead { npc.death_time += dt; }
            }
            hit
        } else {
            false
        };
        if horror_hit {
            self.horror_cd = 0.8;
            if self.damage_player(22.0) {
                self.player.shake = 0.9;
            }
        }
        if self.cheats.infinite_health { self.player.hp = 100.0; }
        if self.player.hp <= 0.0 {
            self.player.hp = 0.0;
            self.player.dead = true;
            self.sync_interior_state();
            self.interior = None;
            self.interior_return = Vec3::ZERO;
            self.mode = Mode::Dead;
        }
    }

    fn apply_profile(&mut self, profile: &Profile) {
        self.player.money = profile.money;
        self.player.owned = profile.weapon_owned;
        self.player.magazine = profile.mag;
        self.player.ammo = profile.reserve;
        self.player.hunger = if profile.hunger.is_finite() { profile.hunger.clamp(0.0, 100.0) } else { 100.0 };
        self.player.breath = if profile.breath.is_finite() { profile.breath.clamp(0.0, 100.0) } else { 100.0 };
        self.owned_cars = profile.owned_cars.iter().copied().filter(|id| shops::car_deal(*id).is_some()).collect();
        self.player_car_deal = profile.player_car_deal.filter(|id| self.owned_cars.contains(id));
        self.wardrobe = profile.wardrobe.clone();
        self.player_name = if profile.player_name.trim().is_empty() { "ИГРОК".to_owned() } else { profile.player_name.chars().take(24).collect() };
        self.collected_secrets = profile.collected_secrets.clone();
        self.interior_states = profile.interior_states.clone();
        self.cheats = profile.cheats;
        self.pool_admitted = profile.pool_admitted;
        for car in &mut self.cars {
            car.flying = self.cheats.flying_cars;
        }
        self.settings = Settings {
            preset: profile.settings.preset.min(3),
            renderscale: if profile.settings.renderscale.is_finite() { profile.settings.renderscale.clamp(0.4, 1.0) } else { 0.85 },
            fullscreen: profile.settings.fullscreen,
            vsync: profile.settings.vsync,
            sens: if profile.settings.sens.is_finite() { profile.settings.sens.clamp(0.0005, 0.01) } else { 0.0022 },
            volumes: profile.settings.volumes.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }),
            bindings: profile.settings.bindings.clone(),
        };
        self.profile_enabled = true;
        self.stats.missions = profile.levels.get("jobs_completed").copied().unwrap_or(0);
        self.stats.failed = profile.levels.get("jobs_failed").copied().unwrap_or(0);
        self.stats.earned = profile.levels.get("earned").copied().unwrap_or(0);
        self.stats.jacked = profile.levels.get("jacked").copied().unwrap_or(0);
        self.stats.killed_peds = profile.levels.get("killed_peds").copied().unwrap_or(0);
        self.stats.killed_cops = profile.levels.get("killed_cops").copied().unwrap_or(0);
        self.stats.distance = profile.levels.get("distance_meters").copied().unwrap_or(0) as f32;
        self.stats.play_time = if profile.play_time.is_finite() && profile.play_time > 0.0 {
            profile.play_time
        } else {
            profile.levels.get("play_time_seconds").copied().unwrap_or(0) as f32
        };
        if let Some(audio) = &mut self.audio {
            if let Some(station) = profile.radio_station {
                audio.select_station(station);
                audio.set_enabled(true);
            } else {
                audio.set_enabled(false);
            }
        }
    }

    fn profile(&self) -> Profile {
        Profile {
            money: self.player.money,
            weapon_owned: self.player.owned,
            mag: self.player.magazine,
            reserve: self.player.ammo,
            wardrobe: self.wardrobe.clone(),
            radio_station: self.audio.as_ref().and_then(AudioMixer::station),
            pool_admitted: self.pool_admitted,
            levels: std::collections::BTreeMap::from([
                ("jobs_completed".to_owned(), self.stats.missions),
                ("jobs_failed".to_owned(), self.stats.failed),
                ("earned".to_owned(), self.stats.earned),
                ("jacked".to_owned(), self.stats.jacked),
                ("killed_peds".to_owned(), self.stats.killed_peds),
                ("killed_cops".to_owned(), self.stats.killed_cops),
                ("distance_meters".to_owned(), self.stats.distance.max(0.0) as u32),
                ("play_time_seconds".to_owned(), (self.stats.play_time.max(0.0) as u32).min(4_000_000_000)),
            ]),
            settings: self.saved_settings(),
            player_name: self.player_name.clone(),
            health: if self.player.hp.is_finite() { self.player.hp.clamp(0.0, 100.0) } else { 100.0 },
            armor: if self.player.armor.is_finite() { self.player.armor.clamp(0.0, 100.0) } else { 0.0 },
            hunger: if self.player.hunger.is_finite() { self.player.hunger.clamp(0.0, 100.0) } else { 100.0 },
            breath: if self.player.breath.is_finite() { self.player.breath.clamp(0.0, 100.0) } else { 100.0 },
            play_time: self.stats.play_time.max(0.0),
            owned_cars: self.owned_cars.clone(),
            player_car_deal: self.player.car.and_then(|index| self.cars.get(index)).and_then(|car| car.deal_id),
            destroyed_buildings: self.world.destroyed_buildings().collect(),
            position: if self.interior.is_some() && self.interior_return != Vec3::ZERO { self.interior_return } else { self.player.pos }.to_array(),
            yaw: self.player.yaw,
            interior_place: self.interior.as_ref().map(|interior| interior.place.id),
            interior_position: self.interior.as_ref().map(|_| self.player.pos.to_array()).unwrap_or([0.0; 3]),
            saved_job: self.jobs.snapshot(),
            wanted: self.player.wanted.snapshot(),
            cheats: self.cheats,
            collected_secrets: self.collected_secrets.clone(),
            interior_states: self.interior_states.clone(),
            saved_at: shops::timestamp(),
        }
    }

    fn saved_settings(&self) -> shops::SavedSettings {
        shops::SavedSettings {
            preset: self.settings.preset,
            renderscale: self.settings.renderscale,
            fullscreen: self.settings.fullscreen,
            vsync: self.settings.vsync,
            sens: self.settings.sens,
            volumes: self.settings.volumes,
            bindings: self.settings.bindings.clone(),
        }
    }

    fn save_profile(&mut self) {
        self.sync_interior_state();
        let Some(slot) = self.current_slot else { return };
        if !self.profile_enabled { return; }
        let mut profile = self.profile();
        profile.saved_at = shops::timestamp();
        let Ok(bytes) = serde_json::to_vec(&profile) else { return };
        if bytes == self.last_saved { return; }
        if shops::save_slot(slot, &profile).is_ok() {
            self.last_saved = bytes;
            self.slots = (1..=shops::SAVE_SLOTS as u8).map(shops::slot_info).collect();
            self.has_profile = true;
        } else {
            self.toast("Не удалось записать слот сохранения");
        }
    }

    fn refresh_slots(&mut self) {
        self.slots = (1..=shops::SAVE_SLOTS as u8).map(shops::slot_info).collect();
        self.slot_sel = self.slot_sel.min(self.slots.len().saturating_sub(1));
    }

    fn open_slots(&mut self, new_game: bool) {
        self.refresh_slots();
        self.slot_new = new_game;
        self.pending_slot = None;
        self.slot_sel = if new_game {
            self.slots.iter().position(|slot| !slot.occupied)
        } else {
            self.slots.iter().position(|slot| slot.occupied)
        }.unwrap_or(0);
        self.overlay_from = self.mode;
        self.mode = Mode::Slots;
    }

    fn choose_slot(&mut self) {
        let Some(info) = self.slots.get(self.slot_sel).cloned() else { return };
        if self.slot_new && info.occupied {
            self.pending_slot = Some(info.slot);
            self.mode = Mode::ConfirmSlot;
            return;
        }
        if self.slot_new {
            self.begin_new_slot(info.slot);
        } else if info.occupied {
            self.load_game_slot(info.slot);
        } else {
            self.toast("Этот слот пуст — выберите «Новая игра»");
        }
    }

    fn begin_new_slot(&mut self, slot: u8) {
        let mut profile = Profile::default();
        profile.settings = self.saved_settings();
        profile.player_name = self.player_name.clone();
        self.current_slot = Some(slot);
        self.profile_enabled = true;
        self.interior = None;
        self.interior_return = Vec3::ZERO;
        self.interior_states.clear();
        self.apply_profile(&profile);
        self.start_new();
        self.save_profile();
        self.refresh_slots();
    }

    fn load_game_slot(&mut self, slot: u8) {
        let Ok(profile) = shops::load_slot(slot) else {
            self.toast("Не удалось прочитать слот сохранения");
            return;
        };
        let bytes = serde_json::to_vec(&profile).unwrap_or_default();
        self.current_slot = Some(slot);
        self.profile_enabled = true;
        self.start_new();
        self.apply_profile(&profile);
        self.restore_session(&profile);
        self.last_saved = bytes;
        self.refresh_slots();
        self.toast(&format!("Загружен слот {}", slot));
    }

    fn restore_session(&mut self, profile: &Profile) {
        self.world.restore_destroyed_buildings(&profile.destroyed_buildings);
        self.interior = None;
        self.interior_return = Vec3::ZERO;
        if let Some(place_id) = profile.interior_place {
            if let Some(place) = self.places.get(place_id).filter(|place| {
                place.kind.is_enterable()
                    && place.building.map(|index| !self.world.building_is_destroyed(index)).unwrap_or(false)
            }) {
                let states = self.interior_states.get(&place.id).map(Vec::as_slice).unwrap_or(&[]);
                if let Some(interior) = self.interior_catalog.enter(place, &self.collected_secrets, states) {
                    self.interior_return = Vec3::new(place.door.x, self.world.ground_height(place.door.x, place.door.y), place.door.y + 3.0);
                    let mut restored = Vec3::from_array(profile.interior_position);
                    if !restored.is_finite() { restored = interior.spawn_position(); }
                    interior.collide(&mut restored, 0.36);
                    self.player.pos = restored;
                    self.interior = Some(interior);
                }
            }
        }
        if self.interior.is_none() {
            let position = Vec3::from_array(profile.position);
            if position.is_finite() {
                let mut restored = Vec3::new(position.x, position.y.max(0.0), position.z);
                self.world.clamp_point(&mut restored);
                restored.y = self.world.ground_height(restored.x, restored.z) + 0.02;
                self.player.pos = restored;
            }
        }
        let owned_cars = self.owned_cars.clone();
        for (index, id) in owned_cars.iter().copied().enumerate() {
            let Some(deal) = shops::car_deal(id) else { continue };
            let offset = Vec3::new((index % 4) as f32 * 5.0 - 8.0, 0.0, (index / 4) as f32 * 7.0 + 8.0);
            let mut pos = self.world.garage + offset;
            self.world.collide_circle(&mut pos, 1.7);
            pos.y = self.world.ground_height(pos.x, pos.z);
            let mut car = Car::new(deal.kind, pos, FRAC_PI_2, car::hex_color(if id == 0 { 0xd8b21c } else { 0x8b98a8 }));
            car.deal_id = Some(id);
            car.driver = Driver::None;
            self.add_car(car);
        }
        if self.interior.is_none() {
            if let Some(deal_id) = self.player_car_deal {
                if let Some(index) = self.cars.iter().position(|car| car.alive && car.deal_id == Some(deal_id)) {
                    self.player.car = Some(index);
                    if let Some(car) = self.cars.get_mut(index) {
                        car.driver = Driver::Player;
                        car.wanted_car = false;
                    }
                    self.player.pos = self.cars[index].pos + Vec3::Y * 0.6;
                }
            }
        }
        self.player.hp = if profile.health.is_finite() { profile.health.clamp(1.0, 100.0) } else { 100.0 };
        self.player.armor = if profile.armor.is_finite() { profile.armor.clamp(0.0, 100.0) } else { 0.0 };
        self.player.yaw = if profile.yaw.is_finite() { profile.yaw } else { 0.0 };
        self.player.wanted.restore(profile.wanted);
        self.restore_saved_job(profile.saved_job.clone());
        if self.player.car.is_none()
            && self.interior.is_none()
            && !self.pool_admitted
            && self.world.water_at(self.player.pos.xz()) == Some(world::WaterKind::Pool)
        {
            if let Some(entry) = self.pool_entry_position() {
                self.player.pos = entry;
                self.player.vel = Vec3::ZERO;
                self.player.vy = 0.0;
                self.player.swimming = false;
                self.player.on_ground = true;
                self.toast("Для входа в бассейн нужен билет · $15");
            }
        }
        self.last_seen = self.player.pos;
        self.cam.eye = self.player.pos + Vec3::new(0.0, 1.6, 0.0);
        self.cam.target = self.cam.eye + Vec3::new(self.player.yaw.sin(), 0.0, self.player.yaw.cos());
    }

    fn restore_saved_job(&mut self, mut saved: Option<SavedJob>) {
        if let Some(job) = saved.as_mut() {
            let kind = match job.kind {
                JobKind::Taxi => Some(KIND_SEDAN),
                JobKind::Police => Some(KIND_POLICE),
                JobKind::Paramedic => Some(KIND_VAN),
                JobKind::Courier | JobKind::Transfer => None,
            };
            if let Some(kind) = kind {
                if let Some(index) = self.spawn_job_vehicle(kind, self.jobs.site(job.kind)) {
                    self.jobs_car = Some(index);
                    self.player.car = Some(index);
                    if let Some(car) = self.cars.get_mut(index) {
                        car.driver = Driver::Player;
                        car.wanted_car = false;
                        car.cops_out = false;
                    }
                    let replacement = self.car_id(index);
                    match &mut job.state {
                        SavedJobState::Taxi { car: slot, .. }
                        | SavedJobState::Police { car: slot, .. }
                        | SavedJobState::Paramedic { car: slot, .. } => {
                            if let Some(replacement) = replacement {
                                *slot = replacement;
                            }
                        }
                        SavedJobState::Courier { .. } | SavedJobState::Transfer { .. } => {}
                    }
                }
            }
        }
        if let Some(old) = self.jobs.restore(saved) {
            self.release_job_car(old);
        }
    }

    fn spawn_job_vehicle(&mut self, kind: usize, base: Vec3) -> Option<usize> {
        for radius in [0.0, 5.0, -5.0, 10.0, -10.0] {
            let mut pos = base + Vec3::new(radius, 0.0, 5.0);
            if self.world.collide_circle(&mut pos, 1.7).is_some() { continue; }
            pos.y = self.world.ground_height(pos.x, pos.z);
            if self.cars.iter().filter(|car| car.alive).all(|car| car.pos.distance(pos) > 4.0) {
                let mut car = Car::new(kind, pos, PI * 0.5, car::hex_color(if kind == KIND_POLICE { 0x141821 } else { 0xd8dde5 }));
                car.driver = Driver::None;
                return Some(self.add_car(car));
            }
        }
        None
    }

    fn quit_game(&mut self) {
        self.save_profile();
        self.quit = true;
    }

    fn detach_player_car(&mut self) {
        if let Some(index) = self.player.car {
            if let Some(car) = self.cars.get_mut(index).filter(|car| car.driver == Driver::Player) {
                car.driver = if car.wanted_car { Driver::Traffic } else { Driver::None };
                car.steer = 0.0;
            }
        }
    }

    fn reset_runtime_session(&mut self) {
        self.cars = self.base_cars.clone();
        self.peds = self.base_peds.clone();
        self.player = Player::new(self.world.start + Vec3::new(0.0, 0.0, -6.0));
        self.jobs = JobBoard::new(&self.world);
        self.jobs_car = None;
        self.owned_cars.clear();
        self.player_car_deal = None;
        self.interior = None;
        self.interior_return = Vec3::ZERO;
        self.interior_states.clear();
        self.collected_secrets.clear();
        self.cheats = CheatState::default();
        self.pool_admitted = false;
        self.police.clear();
        self.cop_ids.clear();
        self.bullets.clear();
        self.rockets.clear();
        self.grenades.clear();
        self.active_bus = None;
        self.bus_destination = None;
        self.vehicle_entry = None;
        self.nuclear_target = None;
        self.headlights = true;
        self.manual_siren = false;
        self.horror_cd = 0.0;
        self.cop_spawn_cd = 4.0;
        self.traffic_cd = 2.0;
        self.last_seen = self.player.pos;
        for pickup in &mut self.pickups {
            pickup.cd = 0.0;
        }
    }

    pub fn start_new(&mut self) {
        self.world.reset_destroyed_buildings();
        self.sync_interior_state();
        let profile = self.profile();
        self.reset_runtime_session();
        self.world.restore_destroyed_buildings(&profile.destroyed_buildings);
        self.stats = Stats::default();
        self.started = true;
        self.interior = None;
        self.interior_return = Vec3::ZERO;
        self.mode = Mode::Intro;
        self.intro_t = 0.0;
        let start = self.world.start + Vec3::new(0.0, 0.0, -6.0);
        self.player = Player::new(start);
        self.apply_profile(&profile);
        if let Some(id) = self.jobs.reset() {
            self.release_job_car(id);
        }
        if let Some(index) = self.jobs_car.take() {
            if let Some(id) = self.car_id(index) { self.release_job_car(id); }
        }
        self.active_bus = None;
        self.bus_destination = None;
        self.vehicle_entry = None;
        self.ride_time = 0.0;
        self.ride_origin = Vec3::ZERO;
        self.map.clear_route();
        self.cam_yaw = 0.0;
        self.cam_pitch = -0.06;
        self.minutes = 17.0 * 60.0 + 42.0;
        self.day = 3;
        self.weather = 0;
        self.bullets.clear();
        self.rockets.clear();
        self.grenades.clear();
        self.police.clear();
        self.cop_ids.clear();
        for c in &mut self.cars {
            if c.driver == Driver::Cop {
                c.alive = false;
                c.driver = Driver::None;
            }
        }
        for p in &mut self.pickups {
            p.cd = 0.0;
        }
        self.cam.eye = self.player.pos + Vec3::new(0.0, 24.0, 26.0);
        self.cam.target = self.player.pos;
        if let Some(home) = self.places.home(&self.world) {
            self.player.pos = Vec3::new(home.door.x, self.world.ground_height(home.door.x, home.door.y), home.door.y + 3.0);
            let _ = self.enter_building();
            self.cam.eye = self.player.pos + Vec3::Y * 1.6;
            self.cam.target = self.cam.eye + Vec3::NEG_Z;
        }
        self.toast(&format!("Добро пожаловать в {}", self.city));
    }

    pub fn respawn(&mut self) {
        let hos = self.world.hospital;
        self.detach_player_car();
        self.sync_interior_state();
        self.interior = None;
        self.interior_return = Vec3::ZERO;
        self.active_bus = None;
        self.bus_destination = None;
        self.vehicle_entry = None;
        self.ride_time = 0.0;
        self.ride_origin = Vec3::ZERO;
        self.player.dead = false;
        self.player.dead_t = 0.0;
        self.player.pos = hos + Vec3::new(0.0, 0.0, 6.0);
        self.player.hp = 100.0;
        self.player.armor = 0.0;
        self.player.vel = Vec3::ZERO;
        self.player.vy = 0.0;
        self.player.car = None;
        self.player.wanted = game::wanted_system::Wanted::default();
        self.player.money = self.player.money.saturating_sub(100);
        if let Some(id) = self.jobs.reset() {
            self.release_job_car(id);
        }
        if let Some(index) = self.jobs_car.take() {
            if let Some(id) = self.car_id(index) { self.release_job_car(id); }
        }
        self.police.clear();
        for &i in &self.cop_ids {
            self.cars[i].alive = false;
            self.cars[i].driver = Driver::None;
        }
        self.cop_ids.clear();
        self.bullets.clear();
        self.rockets.clear();
        self.mode = Mode::Play;
        self.cam.eye = self.player.pos + Vec3::new(0.0, 4.0, 8.0);
        self.toast("Счёт за лечение: $100");
    }

    pub fn car_name(&self, kind: usize) -> &'static str {
        car::SPECS[kind].name
    }
}

impl Game {
    pub fn key(&mut self, code: KeyCode, pressed: bool) {
        if !pressed {
            return;
        }
        if let Some(action) = self.rebinding.take() {
            if code != KeyCode::Escape {
                self.settings.bindings.set(action, code);
                self.save_cd = 0.0;
            }
            return;
        }
        match self.mode {
            Mode::Menu => match code {
                KeyCode::ArrowUp | KeyCode::KeyW => {
                    self.menu_sel = (self.menu_sel + MENU_ITEMS - 1) % MENU_ITEMS;
                }
                KeyCode::ArrowDown | KeyCode::KeyS => {
                    self.menu_sel = (self.menu_sel + 1) % MENU_ITEMS;
                }
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => self.activate_menu(),
                _ => {}
            },
            Mode::Intro => {
                if matches!(code, KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space | KeyCode::Escape) {
                    self.mode = Mode::Play;
                }
            }
            Mode::Pause => match code {
                KeyCode::ArrowUp | KeyCode::KeyW => {
                    self.pause_sel = (self.pause_sel + PAUSE_ITEMS - 1) % PAUSE_ITEMS;
                }
                KeyCode::ArrowDown | KeyCode::KeyS => {
                    self.pause_sel = (self.pause_sel + 1) % PAUSE_ITEMS;
                }
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => self.activate_pause(),
                KeyCode::Escape => self.mode = Mode::Play,
                _ => {}
            },
            Mode::Settings => match code {
                KeyCode::ArrowUp | KeyCode::KeyW => {
                    self.set_sel = (self.set_sel + SET_ITEMS - 1) % SET_ITEMS;
                }
                KeyCode::ArrowDown | KeyCode::KeyS => {
                    self.set_sel = (self.set_sel + 1) % SET_ITEMS;
                }
                KeyCode::ArrowLeft | KeyCode::KeyA => self.adjust_setting(-1),
                KeyCode::ArrowRight | KeyCode::KeyD => self.adjust_setting(1),
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                    if self.set_sel == SET_ITEMS - 1 {
                        self.mode = self.overlay_from;
                    } else {
                        self.adjust_setting(1);
                    }
                }
                KeyCode::Escape => self.mode = self.overlay_from,
                _ => {}
            },
            Mode::Controls | Mode::Wanted => {
                if matches!(code, KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space) {
                    self.mode = self.overlay_from;
                }
            }
            Mode::Slots => match code {
                KeyCode::ArrowUp | KeyCode::KeyW => self.slot_sel = (self.slot_sel + self.slots.len().saturating_sub(1)) % self.slots.len().max(1),
                KeyCode::ArrowDown | KeyCode::KeyS => self.slot_sel = (self.slot_sel + 1) % self.slots.len().max(1),
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => self.choose_slot(),
                KeyCode::Escape => self.mode = self.overlay_from,
                _ => {}
            },
            Mode::ConfirmSlot => match code {
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::KeyY => {
                    if let Some(slot) = self.pending_slot.take() { self.begin_new_slot(slot); }
                }
                KeyCode::Escape | KeyCode::KeyN => {
                    self.pending_slot = None;
                    self.mode = Mode::Slots;
                }
                _ => {}
            },
            Mode::Character => match code {
                KeyCode::Backspace => { self.name_edit.pop(); }
                KeyCode::ArrowLeft | KeyCode::KeyA => self.cycle_hair(-1),
                KeyCode::ArrowRight | KeyCode::KeyD => self.cycle_hair(1),
                KeyCode::Enter | KeyCode::NumpadEnter => self.finish_name(),
                KeyCode::Escape => self.mode = self.overlay_from,
                _ => {}
            },
            Mode::Cheats => match code {
                KeyCode::Backspace => { self.cheat_input.pop(); }
                KeyCode::Enter | KeyCode::NumpadEnter => self.submit_cheat(),
                KeyCode::Escape => self.mode = self.overlay_from,
                _ => {}
            },
            Mode::Dead => match code {
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => self.respawn(),
                KeyCode::Escape => self.mode = Mode::Menu,
                _ => {}
            },
            Mode::Play => {
                let bindings = self.settings.bindings.clone();
                match code {
                    KeyCode::Escape => {
                        self.mode = Mode::Pause;
                        self.pause_sel = 0;
                    }
                    KeyCode::Tab if code != bindings.key(Action::Map) => {
                        self.overlay_from = Mode::Play;
                        self.mode = Mode::Map;
                        self.map.reset_view();
                    }
                    _ if code == bindings.key(Action::Map) => {
                        self.overlay_from = Mode::Play;
                        self.mode = Mode::Map;
                        self.map.reset_view();
                    }
                    _ if code == bindings.key(Action::Vehicle) => self.toggle_car(),
                    _ if code == bindings.key(Action::Interact) => self.interact(),
                    _ if code == bindings.key(Action::Grenade) => self.throw_grenade_key(),
                    _ if code == bindings.key(Action::Reload) => {
                        self.player.start_reload();
                        if self.player.reload_cd > 0.0 {
                            if let Some(audio) = &self.audio { audio.play(Effect::Reload); }
                        }
                    }
                    KeyCode::Digit1 => { self.player.select_weapon(0); }
                    KeyCode::Digit2 | KeyCode::Digit3 | KeyCode::Digit4 | KeyCode::Digit5 | KeyCode::Digit6 => {
                        let slot = match code { KeyCode::Digit2 => 1, KeyCode::Digit3 => 2, KeyCode::Digit4 => 3, KeyCode::Digit5 => 4, _ => 5 };
                        if !self.player.select_weapon(slot) { self.toast("Это оружие ещё не куплено"); }
                    }
                    _ if code == bindings.key(Action::RadioNext) => self.cycle_radio(1),
                    _ if code == bindings.key(Action::RadioPrev) => self.cycle_radio(-1),
                    KeyCode::KeyL => {
                        if let Some(audio) = &mut self.audio { audio.toggle(); }
                        self.toast(if self.audio.as_ref().and_then(AudioMixer::station).is_some() { "Радио включено" } else { "Радио выключено" });
                    }
                    _ if code == bindings.key(Action::Headlights) => {
                        self.headlights = !self.headlights;
                        self.toast(if self.headlights { "Фары включены" } else { "Фары выключены" });
                    }
                    _ if code == bindings.key(Action::Horn) => {
                        if self.player.car.is_some() {
                            if let Some(audio) = &self.audio { audio.play(Effect::Horn); }
                        }
                    }
                    _ if code == bindings.key(Action::Siren) => {
                        self.manual_siren = !self.manual_siren;
                        self.toast(if self.manual_siren { "Сирена включена" } else { "Сирена выключена" });
                    }
                    KeyCode::F11 => self.settings.fullscreen = !self.settings.fullscreen,
                    _ => {}
                }
            }
            Mode::Map => {
                let map_key = self.settings.bindings.key(Action::Map);
                if matches!(code, KeyCode::Escape | KeyCode::Tab | KeyCode::Enter | KeyCode::NumpadEnter) || code == map_key {
                    self.mode = self.overlay_from;
                }
            }
            Mode::Shop(_) => match code {
                KeyCode::Escape => self.mode = Mode::Play,
                KeyCode::ArrowUp | KeyCode::KeyW => {
                    let count = self.shop_item_count();
                    self.shop_sel = (self.shop_sel + count - 1) % count;
                }
                KeyCode::ArrowDown | KeyCode::KeyS => {
                    let count = self.shop_item_count();
                    self.shop_sel = (self.shop_sel + 1) % count;
                }
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => self.buy_selected(),
                KeyCode::ArrowLeft | KeyCode::KeyA => self.preview_yaw -= 0.35,
                KeyCode::ArrowRight | KeyCode::KeyD => self.preview_yaw += 0.35,
                _ => {}
            },
        }
    }

    pub fn scroll(&mut self, d: f32) {
        let up = d > 0.0;
        match self.mode {
            Mode::Menu => {
                self.menu_sel = if up { (self.menu_sel + MENU_ITEMS - 1) % MENU_ITEMS } else { (self.menu_sel + 1) % MENU_ITEMS };
            }
            Mode::Pause => {
                self.pause_sel = if up { (self.pause_sel + PAUSE_ITEMS - 1) % PAUSE_ITEMS } else { (self.pause_sel + 1) % PAUSE_ITEMS };
            }
            Mode::Settings => {
                self.set_sel = if up { (self.set_sel + SET_ITEMS - 1) % SET_ITEMS } else { (self.set_sel + 1) % SET_ITEMS };
            }
            Mode::Slots => {
                self.slot_sel = if up { (self.slot_sel + self.slots.len().saturating_sub(1)) % self.slots.len().max(1) } else { (self.slot_sel + 1) % self.slots.len().max(1) };
            }
            Mode::Character => { self.cycle_skin(); }
            Mode::Play => {
                if self.player.car.is_some() {
                    self.cycle_radio(if up { 1 } else { -1 });
                } else if up {
                    let slot = (0..WEAPONS.len()).rev().find(|&i| i != self.player.weapon && self.player.owned[i]).unwrap_or(self.player.weapon);
                    self.player.select_weapon(slot);
                } else {
                    let slot = (1..WEAPONS.len()).find(|&i| i != self.player.weapon && self.player.owned[i]).or_else(|| (1..WEAPONS.len()).find(|&i| self.player.owned[i])).unwrap_or(self.player.weapon);
                    self.player.select_weapon(slot);
                }
            }
            Mode::Shop(_) => {
                let count = self.shop_item_count();
                self.shop_sel = if up { (self.shop_sel + count - 1) % count } else { (self.shop_sel + 1) % count };
            }
            _ => {}
        }
    }

    pub fn click(&mut self, p: Vec2) {
        let mut action: Option<(u8, usize)> = None;
        for h in &self.hits {
            let r = h.rect;
            if p.x >= r[0] && p.x <= r[0] + r[2] && p.y >= r[1] && p.y <= r[1] + r[3] {
                action = Some((h.screen, h.idx));
                break;
            }
        }
        if let Some((screen, idx)) = action {
            match screen {
                0 => {
                    self.menu_sel = idx;
                    self.activate_menu();
                }
                1 => {
                    self.pause_sel = idx;
                    self.activate_pause();
                }
                2 => {
                    self.set_sel = idx;
                    if idx == SET_ITEMS - 1 {
                        self.mode = self.overlay_from;
                    } else {
                        self.adjust_setting(1);
                    }
                }
                3 => {
                    self.mode = self.overlay_from;
                }
                4 => self.respawn(),
                5 => {
                    self.mode = Mode::Menu;
                    self.menu_sel = 1;
                }
                6 | 7 => self.shop_sel = idx,
                8 => {
                    if matches!(self.mode, Mode::Shop(ShopKind::Nuclear)) {
                        if let Some(target) = self.nuclear_target { self.launch_nuclear(target); } else { self.buy_selected(); }
                    } else {
                        self.buy_selected();
                    }
                }
                11 => {
                    if let Some(action) = Action::ALL.get(idx).copied() { self.rebinding = Some(action); }
                }
                12 => {
                    if idx == 0 { self.settings.bindings.reset(); } else { self.mode = self.overlay_from; }
                    self.save_cd = 0.0;
                }
                13 => { self.slot_sel = idx; self.choose_slot(); }
                14 => {
                    if idx == 0 {
                        if let Some(slot) = self.pending_slot.take() { self.begin_new_slot(slot); }
                    } else {
                        self.pending_slot = None;
                        self.mode = Mode::Slots;
                    }
                }
                15 => {
                    if idx == 0 { self.cycle_skin(); } else { self.finish_name(); }
                }
                16 => {
                    if idx == 0 { self.submit_cheat(); } else { self.mode = self.overlay_from; }
                }
                17 => { self.skin_sel = idx.min(4); self.select_skin(); }
                18 => { self.hair_sel = idx.min(3); self.select_hair(); }
                9 => self.mode = Mode::Play,
                10 => {
                    if let Some((kind, _)) = MAP_DESTINATIONS.get(idx).copied() {
                        if let Some(place) = self.places.nearest(Vec2::new(self.player.pos.x, self.player.pos.z), |candidate| candidate == kind) {
                            self.navigate_to(place);
                        }
                    }
                }
                _ => {}
            }
        } else if matches!(self.mode, Mode::Shop(ShopKind::Clothes)) && p.x > 530.0 {
            self.preview_drag = true;
            self.preview_pointer_x = p.x;
        }
    }

    fn finish_name(&mut self) {
        let name: String = self.name_edit.trim().chars().take(24).collect();
        if name.is_empty() {
            self.toast("Имя не может быть пустым");
            return;
        }
        self.player_name = name;
        self.save_cd = 0.0;
        self.mode = self.overlay_from;
        self.toast("Имя персонажа сохранено");
    }

    fn character_text(&mut self, text: &str) {
        if self.mode != Mode::Character || self.rebinding.is_some() { return; }
        for ch in text.chars() {
            if ch.is_control() { continue; }
            if self.name_edit.chars().count() < 24 { self.name_edit.push(ch); }
        }
    }

    fn cheat_text(&mut self, text: &str) {
        if self.mode != Mode::Cheats { return; }
        for ch in text.chars() {
            if ch.is_control() { continue; }
            if self.cheat_input.len() < 32 { self.cheat_input.push(ch.to_ascii_uppercase()); }
        }
    }

    fn submit_cheat(&mut self) {
        let Some(effect) = CheatEffect::parse(&self.cheat_input) else {
            self.toast("Неверный чит-код");
            return;
        };
        self.activate_cheat(effect);
        self.cheat_input.clear();
    }

    fn cycle_skin(&mut self) {
        self.skin_sel = (self.skin_sel + 1) % 5;
        self.select_skin();
    }

    fn select_skin(&mut self) {
        const SKINS: [shops::ClothingItem; 5] = [
            shops::ClothingItem::SkinPorcelain, shops::ClothingItem::SkinPeach,
            shops::ClothingItem::SkinTan, shops::ClothingItem::SkinUmber,
            shops::ClothingItem::SkinEbony,
        ];
        let skin = SKINS[self.skin_sel.min(4)];
        self.wardrobe.grant(skin);
        let _ = self.wardrobe.equip(skin);
        self.save_cd = 0.0;
    }

    fn cycle_hair(&mut self, direction: i32) {
        self.hair_sel = (self.hair_sel + 3 + direction as usize) % 4;
        self.select_hair();
    }

    fn select_hair(&mut self) {
        const COLORS: [[f32; 4]; 4] = [
            [0.08, 0.055, 0.035, 1.0],
            [0.42, 0.25, 0.10, 1.0],
            [0.72, 0.64, 0.42, 1.0],
            [0.55, 0.08, 0.16, 1.0],
        ];
        self.wardrobe.set_hair(self.hair_sel as u8, COLORS[self.hair_sel.min(3)]);
        self.save_cd = 0.0;
    }

    fn activate_menu(&mut self) {
        match self.menu_sel {
            0 => self.open_slots(true),
            1 => self.open_slots(false),
            2 => {
                self.overlay_from = Mode::Menu;
                self.mode = Mode::Settings;
                self.set_sel = 0;
            }
            3 => {
                self.overlay_from = Mode::Menu;
                self.mode = Mode::Controls;
            }
            4 => {
                self.overlay_from = Mode::Menu;
                self.mode = Mode::Map;
                self.map.reset_view();
            }
            5 => {
                self.name_edit = self.player_name.clone();
                self.skin_sel = shops::CLOTHES_CATALOG.iter().position(|offer| offer.item == self.wardrobe.equipped().skin).unwrap_or(14).saturating_sub(13).min(4);
                self.hair_sel = self.wardrobe.equipped().hair_style as usize;
                self.overlay_from = Mode::Menu;
                self.mode = Mode::Character;
            }
            6 => {
                self.cheat_input.clear();
                self.overlay_from = Mode::Menu;
                self.mode = Mode::Cheats;
            }
            7 => self.quit_game(),
            _ => {}
        }
    }

    fn activate_pause(&mut self) {
        match self.pause_sel {
            0 => self.mode = Mode::Play,
            1 => {
                self.overlay_from = Mode::Pause;
                self.mode = Mode::Map;
                self.map.reset_view();
            }
            2 => {
                self.overlay_from = Mode::Pause;
                self.mode = Mode::Settings;
                self.set_sel = 0;
            }
            3 => {
                self.overlay_from = Mode::Pause;
                self.mode = Mode::Controls;
            }
            4 => self.open_slots(false),
            5 => {
                self.cheat_input.clear();
                self.overlay_from = Mode::Pause;
                self.mode = Mode::Cheats;
            }
            6 => {
                self.save_profile();
                self.mode = Mode::Menu;
                self.menu_sel = 1;
            }
            7 => {
                if let Some(event) = self.jobs.cancel() {
                    self.apply_job_event(event);
                } else {
                    self.toast("Активного заказа нет");
                }
            }
            8 => self.quit_game(),
            _ => {}
        }
    }

    fn adjust_setting(&mut self, dir: i32) {
        match self.set_sel {
            0 => {
                let presets = [0.5f32, 0.65, 0.85, 1.0];
                let next = (self.settings.preset as i32 + dir).clamp(0, 3) as usize;
                self.settings.preset = next;
                self.settings.renderscale = presets[next];
            }
            1 => {
                self.settings.renderscale = (self.settings.renderscale + 0.05 * dir as f32).clamp(0.4, 1.0);
            }
            2 => self.settings.fullscreen = !self.settings.fullscreen,
            3 => self.settings.vsync = !self.settings.vsync,
            4 => self.settings.sens = (self.settings.sens + 0.0002 * dir as f32).clamp(0.0005, 0.01),
            5 | 6 | 7 => {
                let i = self.set_sel - 5;
                self.settings.volumes[i] = (self.settings.volumes[i] + 0.05 * dir as f32).clamp(0.0, 1.0);
            }
            _ => {}
        }
        self.save_cd = 0.0;
    }

    pub fn update(&mut self, dt: f32, input: &Input) {
        self.time += dt;
        self.menu_time += dt;
        if self.mode != self.last_mode {
            self.last_mode = self.mode;
            self.mode_t = 0.0;
        } else {
            self.mode_t += dt;
        }
        if self.mode == Mode::Map {
            self.map.update(input.pointer, input.lmb, input.wheel);
        }
        self.refresh_route(dt);
        if matches!(self.mode, Mode::Shop(_)) {
            if self.preview_drag && input.lmb {
                self.preview_yaw += (input.pointer.x - self.preview_pointer_x) * 0.012;
            }
            self.preview_drag = self.preview_drag && input.lmb;
            self.preview_pointer_x = input.pointer.x;
            self.preview_yaw += dt * if self.preview_drag { 0.0 } else { 0.35 };
        } else {
            self.preview_drag = false;
        }
        self.save_cd -= dt;
        if self.started && self.save_cd <= 0.0 {
            self.save_profile();
            self.save_cd = 3.0;
        }
        if self.toast_t > 0.0 {
            self.toast_t -= dt;
        }
        if self.flash > 0.0 {
            self.flash = (self.flash - dt * 2.2).max(0.0);
        }
        if self.alarm > 0.0 {
            self.alarm -= dt;
        }
        if self.earned_popup > 0.0 {
            self.earned_popup -= dt;
        }
        if matches!(self.mode, Mode::Play | Mode::Intro) {
            self.stats.play_time += dt;
            self.minutes += dt * 0.4;
            if self.minutes >= 1440.0 {
                self.minutes -= 1440.0;
                self.day = (self.day + 1) % 7;
            }
        }
        self.weather = if self.time < 70.0 { 0 } else { ((self.time / 150.0) as usize + 1) % 4 };
        self.fx.update(dt, &self.world);
        for car in &mut self.cars {
            if car.alive { car.update_doors(dt); }
        }
        self.pointer = input.pointer;
        self.smoke_cd -= dt;

        match self.mode {
            Mode::Play => self.update_play(dt, input),
            Mode::Intro => {
                self.intro_t += dt;
                if self.intro_t > 2.8 {
                    self.mode = Mode::Play;
                }
            }
            Mode::Dead => {
                self.player.dead_t += dt;
            }
            _ => {}
        }
        let speed = self.player.car.and_then(|i| self.cars.get(i)).map_or_else(|| self.player.vel.length(), |c| c.vel.length());
        let siren = if self.player.car.is_some() && (self.manual_siren || self.player.wanted.stars() > 0) { 0.7 } else { 0.0 };
        if let Some(audio) = &mut self.audio {
            audio.set_menu(matches!(self.mode, Mode::Menu | Mode::Pause | Mode::Settings | Mode::Controls | Mode::Map | Mode::Shop(_) | Mode::Wanted | Mode::Slots | Mode::Character | Mode::Cheats | Mode::ConfirmSlot));
            audio.update(dt, self.player.car.is_some(), !matches!(self.mode, Mode::Play | Mode::Intro), speed, siren, self.settings.volumes);
        }
        self.player.shake = (self.player.shake - dt * 1.8).max(0.0);
        self.camera(dt);
    }

    fn update_play(&mut self, dt: f32, input: &Input) {
        if self.vehicle_entry.is_some() {
            self.update_vehicle_entry(dt);
            return;
        }
        if self.ride_time > 0.0 {
            self.update_ride(dt);
            return;
        }
        if self.player.dead {
            self.sync_interior_state();
            self.interior = None;
            self.interior_return = Vec3::ZERO;
            self.mode = Mode::Dead;
            self.player.dead_t = 0.0;
            return;
        }
        if self.interior.is_some() {
            self.update_interior(dt, input);
            return;
        }
        if self.cheats.infinite_health { self.player.hp = 100.0; }
        if self.player.car.is_none() {
            self.cam_yaw = wrap_angle(self.cam_yaw - input.dx * self.settings.sens);
            self.cam_pitch = (self.cam_pitch - input.dy * self.settings.sens).clamp(-0.85, 0.55);
        }

        let previous_pos = self.player.pos;
        self.player.update_weapon(dt);
        self.player.aiming = input.rmb && self.player.car.is_none() && self.player.weapon > 0;
        if self.player.melee_t >= 0.0 {
            self.player.melee_t += dt / 0.42;
            if self.player.melee_t > 1.0 { self.player.melee_t = -1.0; }
        }
        if let Some(ci) = self.player.car {
            self.drive_car(dt, input, ci);
        } else {
            self.walk(dt, input);
            if !self.pool_admitted && self.world.water_at(self.player.pos.xz()) == Some(world::WaterKind::Pool) {
                self.player.pos = previous_pos;
                self.player.vel = Vec3::ZERO;
                self.player.vy = 0.0;
                self.player.swimming = false;
                self.player.on_ground = true;
                if self.toast_t <= 0.0 {
                    self.toast("Для входа в бассейн купите билет у кассы · $15");
                }
            }
        }
        self.handle_shoot(input);
        let in_water = self.world.in_water(self.player.pos);
        self.player.update_needs(dt, false, in_water);
        let moved = Vec3::new(self.player.pos.x - previous_pos.x, 0.0, self.player.pos.z - previous_pos.z).length();
        self.player.gait_phase = peds::advance_gait(self.player.gait_phase, moved, self.player.vel.length());
        if self.player.car.is_none() { self.update_footsteps(dt, moved, self.action_down(input, Action::Sprint)); }

        let pp = self.player.pos;
        let police_target = if self.player.wanted.searching() { self.last_seen } else { pp };
        car::update_ai_cars(&mut self.cars, dt, &mut self.world, self.time, &self.peds, Some(police_target));
        if let Some(index) = self.active_bus {
            if self.player.car != Some(index) { self.update_bus_car(dt, index); }
        }
        self.car_collisions();
        self.update_bullets(dt);
        self.update_rockets(dt);
        self.update_grenades(dt);
        self.update_police(dt);
        self.update_peds(dt);
        self.update_pickups(dt);
        self.update_jobs(dt);
        if self.alarm > 0.0 {
            self.jobs.raise_alarm(self.player.pos);
        }
        self.update_wanted(dt);
        self.maintain_traffic(dt);
        self.update_burn(dt);

        // distance stat
        let sp = if let Some(ci) = self.player.car {
            self.cars[ci].vel.length()
        } else {
            self.player.vel.length()
        };
        self.stats.distance += sp * dt;

        // rain
        if self.weather == 2 {
            for _ in 0..3 {
                let a = self.rng.range(0.0, TAU);
                let r = self.rng.range(2.0, 26.0);
                let p = self.player.pos + Vec3::new(a.cos() * r, self.rng.range(8.0, 17.0), a.sin() * r);
                self.fx.parts.push(game::fx::Particle {
                    pos: p,
                    vel: Vec3::new(1.2, -27.0, 0.6),
                    life: 0.6,
                    max: 0.6,
                    s0: 0.045,
                    s1: 0.045,
                    c0: [0.36, 0.4, 0.5],
                    c1: [0.3, 0.34, 0.45],
                    grav: 0.0,
                    drag: 0.0,
                    add: true,
                    a0: 0.8,
                });
            }
        }
    }

    fn ride_center(&self) -> Vec3 {
        self.places.places.iter().find(|place| place.kind == PlaceKind::Amusement)
            .map_or_else(|| Vec3::new(world::block_center(7), 0.0, world::block_center(3) + 7.0), |place| Vec3::new(place.pos.x, 0.0, place.pos.y + 7.0))
    }

    fn update_ride(&mut self, dt: f32) {
        self.ride_time += dt;
        let angle = self.ride_time * 0.42;
        let center = self.ride_center();
        self.player.pos = center + Vec3::new(angle.cos() * 12.0, 5.0 + angle.sin() * 6.0, angle.sin() * 12.0);
        self.player.vel = Vec3::ZERO;
        self.cam.eye = center + Vec3::new(angle.cos() * 24.0, 13.0 + angle.sin() * 3.0, angle.sin() * 24.0);
        self.cam.target = center + Vec3::Y * 8.0;
        self.cam.fov = 62.0;
        if self.ride_time >= TAU / 0.42 {
            self.ride_time = 0.0;
            self.player.pos = self.ride_origin;
            self.player.pos.y = self.world.ground_height(self.player.pos.x, self.player.pos.z);
            self.toast("Поездка завершена");
        }
    }

    fn update_vehicle_entry(&mut self, dt: f32) {
        let Some(mut entry) = self.vehicle_entry.take() else { return };
        entry.time = (entry.time + dt / 0.85).min(1.0);
        let Some(car) = self.cars.get_mut(entry.car) else { self.vehicle_entry = None; return };
        if !car.alive {
            self.vehicle_entry = None;
            return;
        }
        let right = Vec3::new(car.yaw.cos(), 0.0, -car.yaw.sin());
        let side = car.door_side(entry.from);
        car.open_door(side, true);
        let door = car.pos - car.forward() * car.spec().len * 0.18 + right * (side.sign() * (car.spec().width * 0.5 + 0.35)) + Vec3::Y * 0.55;
        let seat = car.pos + Vec3::Y * 0.62;
        let smooth = entry.time * entry.time * (3.0 - 2.0 * entry.time);
        if entry.exiting {
            self.player.pos = seat.lerp(door, (smooth * 1.6).min(1.0));
            if smooth > 0.62 {
                let outside = door + right * side.sign() * 0.9;
                self.player.pos = door.lerp(outside, ((smooth - 0.62) / 0.38).clamp(0.0, 1.0));
            }
        } else {
            self.player.pos = entry.from.lerp(door, (smooth * 1.7).min(1.0));
            if smooth > 0.58 {
                self.player.pos = door.lerp(seat, ((smooth - 0.58) / 0.42).clamp(0.0, 1.0));
            }
        }
        self.player.yaw = car.yaw;
        self.player.vel = Vec3::ZERO;
        self.player.anim += dt * 7.0;
        self.cam.eye = self.player.pos + Vec3::Y * 1.3 + car.forward() * 5.0 + right * 2.0;
        self.cam.target = self.player.pos + Vec3::Y * 0.9;
        self.cam.fov = 55.0;
        if entry.time >= 1.0 {
            car.open_door(side, false);
            if entry.exiting {
                let mut outside = car.pos + right * side.sign() * (car.spec().width * 0.5 + 1.1);
                self.world.collide_circle(&mut outside, 0.4);
                outside.y = self.world.ground_height(outside.x, outside.z);
                self.player.pos = outside;
            } else {
                self.player.car = Some(entry.car);
                self.player.pos = seat;
            }
            self.vehicle_entry = None;
        } else {
            self.vehicle_entry = Some(entry);
        }
    }

    fn walk(&mut self, dt: f32, input: &Input) {
        let f = (self.action_down(input, Action::Forward) as i32 - self.action_down(input, Action::Back) as i32) as f32;
        let s = (self.action_down(input, Action::Right) as i32 - self.action_down(input, Action::Left) as i32) as f32;
        let fwd = Vec3::new(self.cam_yaw.sin(), 0.0, self.cam_yaw.cos());
        let right = Vec3::new(self.cam_yaw.cos(), 0.0, -self.cam_yaw.sin());
        let mut dir = fwd * f + right * s;
        if dir.length_squared() > 1.0 {
            dir = dir.normalize();
        }
        let mv = FootMove {
            dir,
            sprint: self.action_down(input, Action::Sprint),
            jump: self.action_down(input, Action::Jump),
            descend: self.action_down(input, Action::FlyDown),
        };
        self.player.update_foot(dt, &mut self.world, &mv, &self.cars);
        if dir.length_squared() > 0.01 {
            self.player.yaw = wrap_angle(self.player.yaw + wrap_angle(self.cam_yaw - self.player.yaw) * (dt * 10.0).min(1.0));
        }
        if input.lmb {
            self.player.yaw = self.cam_yaw;
        }
    }

    fn drive_car(&mut self, dt: f32, input: &Input, ci: usize) {
        if !self.cars[ci].alive {
            self.player.car = None;
            return;
        }
        if self.active_bus == Some(ci) {
            self.update_bus_car(dt, ci);
            return;
        }
        let throttle = (self.action_down(input, Action::Forward) as i32 - self.action_down(input, Action::Back) as i32) as f32;
        let steer = (self.action_down(input, Action::Right) as i32 - self.action_down(input, Action::Left) as i32) as f32;
        let hb = self.action_down(input, Action::Handbrake);
        let rise = self.action_down(input, Action::Jump) as i32 as f32 - self.action_down(input, Action::FlyDown) as i32 as f32;
        {
            let world = &mut self.world;
            let car = &mut self.cars[ci];
            if car.flying {
                car.drive_flying(dt, throttle, steer, rise, world);
            } else {
                car.drive(dt, throttle, steer, hb, world);
            }
            if hb && car.vel.length() > 6.0 && self.smoke_cd <= 0.0 {
                let f = car.forward();
                let r = Vec3::new(f.z, 0.0, -f.x);
                for sx in [-1.0f32, 1.0] {
                    let p = car.pos - f * (car.spec().len * 0.42) + r * (sx * car.spec().width * 0.42);
                    self.fx.skid(p, car.yaw, 0.24);
                }
                self.fx.dust(car.pos - f * 2.0, 1);
            }
        }
        if self.manual_siren { self.cars[ci].siren += dt * 7.0; }
        if self.cars[ci].wrecked {
            self.car_explode(ci);
            return;
        }
        let c = &self.cars[ci];
        self.player.pos = c.pos + Vec3::Y * 0.6;
        self.player.yaw = c.yaw;
        self.player.vel = c.vel;
    }

    fn handle_shoot(&mut self, input: &Input) {
        if self.player.car.is_some() {
            return;
        }
        let wi = self.player.weapon;
        let spec = &WEAPONS[wi];
        let want = if spec.auto { input.lmb } else { input.lmb_edge };
        if !want || self.player.fire_cd > 0.0 || self.player.reload_cd > 0.0 {
            return;
        }
        if wi == 0 {
            self.player.fire_cd = spec.rate;
            self.player.melee_t = 0.0;
            self.melee();
            return;
        }
        if !self.cheats.infinite_ammo && self.player.magazine[wi] == 0 {
            if self.player.ammo[wi] > 0 {
                self.player.start_reload();
                self.toast("Перезарядка...");
            } else if input.lmb_edge {
                self.toast("Патроны кончились! Купите боеприпасы в магазине");
                self.player.fire_cd = 0.3;
            }
            return;
        }
        if !self.cheats.infinite_ammo { self.player.magazine[wi] -= 1; }
        self.player.fire_cd = spec.rate;
        self.player.recoil = (self.player.recoil + spec.recoil).min(1.0);
        self.cam_pitch = (self.cam_pitch + spec.recoil * 0.32).clamp(-0.85, 0.55);
        self.player.yaw = self.cam_yaw;
        let origin = self.cam.eye;
        let base = (self.cam.target - self.cam.eye).normalize_or_zero();
        let sp = spec.spread * if self.player.aiming { 0.45 } else { 1.0 };
        if wi == W_RPG && self.interior.is_none() {
            let jitter = Vec3::new(self.rng.range(-sp, sp), self.rng.range(-sp, sp), self.rng.range(-sp, sp));
            let direction = (base + jitter).normalize_or_zero();
            self.rockets.push(Rocket { pos: origin + base * 0.7, vel: direction * 62.0, life: spec.range / 62.0 });
        } else {
            for _ in 0..spec.pellets {
                let jitter = Vec3::new(self.rng.range(-sp, sp), self.rng.range(-sp, sp), self.rng.range(-sp, sp));
                let dir = (base + jitter).normalize_or_zero();
                self.shoot_hitscan(origin, dir, spec.range, spec.dmg);
            }
        }
        let hand = self.player.pos + Vec3::Y * 1.35 + base * 0.55 + Vec3::new(self.cam_yaw.cos(), 0.0, -self.cam_yaw.sin()) * 0.18;
        self.fx.muzzle(hand, base);
        if let Some(audio) = &self.audio { audio.play(Effect::Shot); }
        self.player.anim += 0.4;
        self.alarm = 1.2;
        for p in &mut self.peds {
            if p.pos.distance(self.player.pos) < 34.0 {
                p.panic_now();
            }
        }
        self.player.crime(if wi == 2 { 0.35 } else { 0.55 });
    }

    fn melee(&mut self) {
        if let Some(audio) = &self.audio { audio.play_variant(Effect::Punch, 0.92 + (self.rng.next() % 20) as f32 * 0.01); }
        if let Some(interior) = &self.interior {
            let origin = self.player.pos + Vec3::Y * 1.2;
            let dir = Vec3::new(self.cam_yaw.sin(), 0.0, self.cam_yaw.cos());
            if let Some((index, _)) = interior.npcs.iter().enumerate()
                .filter(|(_, npc)| !npc.dead)
                .filter(|(_, npc)| {
                    let to = npc.pos - origin;
                    let flat = Vec2::new(to.x, to.z);
                    flat.length() < 2.1 && flat.normalize_or_zero().dot(Vec2::new(dir.x, dir.z)) > 0.35
                })
                .min_by(|(_, a), (_, b)| a.pos.distance_squared(origin).partial_cmp(&b.pos.distance_squared(origin)).unwrap_or(std::cmp::Ordering::Equal)) {
                let pos = interior.npcs[index].pos;
                let killed = {
                    let current = self.interior.as_mut().and_then(|scene| scene.npcs.get_mut(index));
                    let Some(npc) = current else { return };
                    npc.health -= 35.0;
                    if npc.health <= 0.0 { npc.dead = true; npc.death_time = 0.0; true } else { false }
                };
                self.fx.blood(pos + Vec3::Y, dir);
                self.sync_interior_state();
                if killed { self.player.crime(1.4); self.stats.killed_peds += 1; }
            }
            return;
        }
        let origin = self.player.pos + Vec3::Y * 1.3;
        let dir = Vec3::new(self.cam_yaw.sin(), 0.0, self.cam_yaw.cos());
        self.alarm = 0.8;
        for p in &mut self.peds {
            if p.dead {
                continue;
            }
            let to = p.pos - origin;
            let d = Vec3::new(to.x, 0.0, to.z);
            if d.length() < 2.1 && d.normalize_or_zero().dot(dir) > 0.4 {
                let killed = p.damage(26.0);
                self.fx.blood(p.pos + Vec3::Y * 1.1, dir);
                if killed {
                    self.player.crime(1.4);
                    self.stats.killed_peds += 1;
                }
                return;
            }
        }
        if let Some(i) = self.police.nearest_officer(origin, 2.2) {
            let killed = self.police.damage_officer(i, 30.0);
            self.fx.blood(self.police.officers[i].pos + Vec3::Y * 1.2, dir);
            if killed {
                self.player.crime(2.4);
                self.stats.killed_cops += 1;
            }
            return;
        }
        // punch a car
        let mut best: Option<(usize, f32)> = None;
        for (i, c) in self.cars.iter().enumerate() {
            if !c.alive {
                continue;
            }
            let d = c.pos.distance(origin);
            if d < 2.4 + c.spec().radius && best.map(|b| d < b.1).unwrap_or(true) {
                best = Some((i, d));
            }
        }
        if let Some((i, _)) = best {
            self.cars[i].damage(4.0);
            self.fx.sparks(origin + dir * 0.8, dir, 3);
        }
    }

    fn throw_grenade_key(&mut self) {
        if self.player.grenades == 0 {
            self.toast("Нет микроволновок");
            return;
        }
        if self.player.throw_cd > 0.0 {
            return;
        }
        self.player.grenades -= 1;
        self.player.throw_cd = 0.8;
        let dir = (self.cam.target - self.cam.eye).normalize_or_zero();
        let pos = self.player.pos + Vec3::Y * 1.5 + dir * 0.6;
        self.grenades.push(Grenade { pos, vel: dir * 16.0 + Vec3::Y * 3.2, fuse: 2.3, spin: 0.0 });
        self.alarm = 1.0;
    }

    fn shoot_interior(&mut self, origin: Vec3, dir: Vec3, range: f32, damage: f32) {
        let Some(interior) = self.interior.as_ref() else { return };
        let mut best_t = interior.raycast(origin, dir, range).unwrap_or(range);
        let mut hit = None;
        for (index, npc) in interior.npcs.iter().enumerate() {
            if npc.dead { continue; }
            let center = npc.pos + Vec3::Y * 1.0;
            let offset = center - origin;
            let t = offset.dot(dir);
            if t > 0.0 && t < best_t && (origin + dir * t).distance(center) < 0.48 {
                best_t = t;
                hit = Some(index);
            }
        }
        if let Some(index) = hit {
            let pos = interior.npcs[index].pos;
            let killed = {
                let npc = self.interior.as_mut().and_then(|scene| scene.npcs.get_mut(index));
                let Some(npc) = npc else { return };
                npc.health -= damage;
                if npc.health <= 0.0 { npc.dead = true; npc.death_time = 0.0; true } else { false }
            };
            self.fx.blood(pos + Vec3::Y, dir);
            self.sync_interior_state();
            if killed { self.player.crime(1.4); self.stats.killed_peds += 1; }
        } else if best_t < range {
            self.fx.sparks(origin + dir * best_t, Vec3::Y, 4);
        }
    }

    fn shoot_hitscan(&mut self, origin: Vec3, dir: Vec3, range: f32, dmg: f32) {
        if self.interior.is_some() {
            self.shoot_interior(origin, dir, range, dmg);
            return;
        }
        let mut best_t = range;
        let mut hit_kind = 0u8; // 0 none, 1 world, 2 car, 3 ped, 4 cop
        let mut hit_idx = 0usize;
        if let Some(t) = self.world.raycast_solid(origin, dir, range) {
            best_t = t;
            hit_kind = 1;
        }
        for (i, c) in self.cars.iter().enumerate() {
            if !c.alive {
                continue;
            }
            if let Some(t) = ray_car(origin, dir, c) {
                if t < best_t {
                    best_t = t;
                    hit_kind = 2;
                    hit_idx = i;
                }
            }
        }
        for (i, p) in self.peds.iter().enumerate() {
            if p.dead { continue; }
            if let Some(t) = ray_person(origin, dir, p.pos, if p.kind == PED_CIV || p.kind == PED_GANG { 1.78 } else { 0.7 }) {
                if t < best_t {
                    best_t = t;
                    hit_kind = 3;
                    hit_idx = i;
                }
            }
        }
        for (i, o) in self.police.officers.iter().enumerate() {
            if o.dead { continue; }
            if let Some(t) = ray_person(origin, dir, o.pos, 1.82) {
                if t < best_t {
                    best_t = t;
                    hit_kind = 4;
                    hit_idx = i;
                }
            }
        }
        let point = origin + dir * best_t;
        self.fx.tracer(origin, point);
        match hit_kind {
            1 => self.fx.sparks(point, Vec3::Y, 4),
            2 => {
                let cop = self.cars[hit_idx].driver == Driver::Cop;
                self.cars[hit_idx].damage(dmg * 0.6);
                self.fx.sparks(point, Vec3::Y, 5);
                if cop {
                    self.player.crime(0.4);
                }
            }
            3 => {
                let headshot = point.y > self.peds[hit_idx].pos.y + 1.48 && self.peds[hit_idx].kind != PED_CAT && self.peds[hit_idx].kind != PED_DOG;
                let killed = self.peds[hit_idx].damage(dmg * if headshot { 2.2 } else { 1.0 });
                self.fx.blood(self.peds[hit_idx].pos + Vec3::Y, dir);
                if killed && self.peds[hit_idx].kind == PED_CIV {
                    self.player.crime(1.4);
                    self.stats.killed_peds += 1;
                }
            }
            4 => {
                let headshot = point.y > self.police.officers[hit_idx].pos.y + 1.5;
                let killed = self.police.damage_officer(hit_idx, dmg * if headshot { 2.2 } else { 1.0 });
                self.fx.blood(self.police.officers[hit_idx].pos + Vec3::Y * 1.2, dir);
                if killed {
                    self.player.crime(2.4);
                    self.stats.killed_cops += 1;
                    self.player.ammo[1] += 8;
                    self.player.money += 80;
                    self.stats.earned += 80;
                }
            }
            _ => {}
        }
    }

    fn toggle_car(&mut self) {
        let up = short_key(&self.settings.bindings.label(Action::Jump));
        let down = short_key(&self.settings.bindings.label(Action::FlyDown));
        if let Some(ci) = self.player.car {
            let car = &self.cars[ci];
            if car.flying && car.pos.y > self.world.ground_height(car.pos.x, car.pos.z) + 2.5 {
                self.toast(&format!("Приземлитесь: {up} — выше, {down} — ниже"));
                return;
            }
            if car.vel.length() > 10.0 {
                self.toast("Слишком быстро — притормозите");
                return;
            }
            let side = car.door_side(self.cam.eye);
            let from = car.pos + Vec3::Y * 0.62;
            self.player.car = None;
            self.player.vel = Vec3::ZERO;
            self.cars[ci].driver = if self.cars[ci].wanted_car { Driver::Traffic } else { Driver::None };
            self.cars[ci].steer = 0.0;
            self.cars[ci].open_door(side, true);
            self.vehicle_entry = Some(VehicleEntry { car: ci, time: 0.0, from, exiting: true });
            if let Some(audio) = &self.audio { audio.play(Effect::Door); }
            return;
        }
        let ppos = self.player.pos;
        let mut best: Option<(usize, f32)> = None;
        for (i, c) in self.cars.iter().enumerate() {
            if !c.alive || c.wrecked || c.vel.length() > 12.0 || c.driver == Driver::Player || c.driver == Driver::Bus {
                continue;
            }
            let d = Vec3::new(c.pos.x - ppos.x, 0.0, c.pos.z - ppos.z).length();
            if d < 3.9 && best.map(|b| d < b.1).unwrap_or(true) {
                best = Some((i, d));
            }
        }
        if let Some((i, _)) = best {
            let was = self.cars[i].driver;
            let witnessed = self.cop_ids.iter().any(|&ci| self.cars[ci].alive
                && game::combat_ai::has_sight(&self.world, self.cars[ci].pos + Vec3::Y * 1.3, self.player.eye(), 65.0))
                || self.police.officers.iter().any(|o| !o.dead
                    && game::combat_ai::has_sight(&self.world, o.pos + Vec3::Y * 1.55, self.player.eye(), 45.0));
            self.cars[i].driver = Driver::Player;
            self.cars[i].ai.brake_for = 0.0;
            self.vehicle_entry = Some(VehicleEntry { car: i, time: 0.0, from: self.player.pos, exiting: false });
            if let Some(audio) = &self.audio { audio.play(Effect::Door); }
            self.cam_pitch = -0.05;
            if was == Driver::Cop {
                if witnessed { self.player.crime(1.6); }
                self.toast("Угнан полицейский круизер");
            } else if was == Driver::Traffic {
                self.cars[i].wanted_car = true;
                if witnessed { self.player.crime(0.7); }
                self.stats.jacked += 1;
                self.toast(&format!("Угнан {}", self.car_name(self.cars[i].kind)));
            } else {
                self.toast(&format!("Вы сели в {}", self.car_name(self.cars[i].kind)));
            }
        } else {
            self.toast("Рядом нет машины");
        }
    }

    fn cycle_radio(&mut self, direction: i32) {
        if let Some(audio) = &mut self.audio {
            audio.cycle(direction);
            let now = audio.now_playing().map(|(station, track)| (station.to_owned(), track.to_owned()));
            if let Some((station, track)) = now {
                self.toast(&format!("{station} — {track}"));
            }
        }
    }

    fn board_bus(&mut self, stop: Place) {
        if self.player.car.is_some() { return; }
        if self.player.money < 12 {
            self.toast("Проезд стоит $12");
            return;
        }
        let destination = if let Some(id) = self.map.route_place() {
            self.places.get(id).filter(|place| place.kind.is_bus_destination())
        } else {
            self.map.waypoint().and_then(|target| {
                let target = Vec2::new(target.x, target.z);
                self.places.nearest(target, |kind| kind.is_bus_destination())
                    .filter(|place| place.pos.distance(target) <= 45.0)
            })
        };
        let Some(destination) = destination else {
            self.toast("Сначала отметьте магазин или другое место на карте");
            return;
        };
        let bus_index = if let Some(index) = self.active_bus.filter(|&i| self.cars.get(i).is_some_and(|car| car.alive)) {
            let distance = self.cars[index].pos.distance(self.player.pos);
            if distance > 10.0 {
                self.toast("Автобус уже выполняет рейс");
                return;
            }
            index
        } else {
            let start = Vec3::new(stop.pos.x + world::ROAD_W * 0.25, 0.12, stop.pos.y);
            let mut bus = Car::new(car::KIND_BUS, start, 0.0, car::hex_color(0xd8a62d));
            bus.driver = Driver::Bus;
            self.add_car(bus)
        };
        let target = match destination.kind {
            PlaceKind::Pool => destination.pos + Vec2::new(-8.0, 0.0),
            PlaceKind::Amusement => destination.pos + Vec2::new(0.0, -8.0),
            PlaceKind::BusStop => destination.pos,
            _ => destination.building.map(|index| {
                let center = self.world.building_center(index);
                let door = self.world.door_position(index);
                door + (door - center).normalize_or_zero() * 6.0
            }).unwrap_or(destination.pos),
        };
        let points = self.places.roads.route(Vec2::new(self.cars[bus_index].pos.x, self.cars[bus_index].pos.z), target);
        if points.len() < 2 {
            self.toast("Маршрут до этой точки недоступен");
            return;
        }
        self.player.money -= 12;
        self.cars[bus_index].bus_route = points.into_iter().map(|p| Vec3::new(p.x, 0.12, p.y)).collect();
        self.cars[bus_index].bus_target = 1;
        self.active_bus = Some(bus_index);
        self.bus_destination = Some(destination);
        self.player.car = Some(bus_index);
        self.player.pos = self.cars[bus_index].pos + Vec3::Y * 0.65;
        self.player.vel = Vec3::ZERO;
        self.navigate_to(destination);
        if let Some(audio) = &self.audio { audio.play(Effect::Door); }
        self.toast(&format!("Автобус: {} · $12", destination.name));
    }

    fn update_bus_car(&mut self, dt: f32, index: usize) {
        let Some(target) = self.cars[index].bus_route.get(self.cars[index].bus_target).copied() else {
            self.finish_bus_route(index);
            return;
        };
        let distance = Vec3::new(target.x - self.cars[index].pos.x, 0.0, target.z - self.cars[index].pos.z).length();
        if distance < 6.5 {
            self.cars[index].bus_target += 1;
        }
        let target = self.cars[index].bus_route.get(self.cars[index].bus_target).copied().unwrap_or(target);
        self.cars[index].ai_drive(dt, &mut self.world, Some(target));
        if self.cars[index].bus_target >= self.cars[index].bus_route.len().saturating_sub(1)
            && Vec3::new(target.x - self.cars[index].pos.x, 0.0, target.z - self.cars[index].pos.z).length() < 8.0 {
            self.finish_bus_route(index);
            return;
        }
        if self.player.car == Some(index) {
            let car = &self.cars[index];
            self.player.pos = car.pos + Vec3::Y * 0.65;
            self.player.yaw = car.yaw;
            self.player.vel = car.vel;
        }
    }

    fn finish_bus_route(&mut self, index: usize) {
        let name = self.bus_destination.map(|place| place.name).unwrap_or("ОСТАНОВКА");
        self.active_bus = None;
        self.bus_destination = None;
        self.cars[index].bus_route.clear();
        self.cars[index].driver = Driver::None;
        self.cars[index].vel = Vec3::ZERO;
        if self.player.car == Some(index) {
            let car = &self.cars[index];
            let right = Vec3::new(car.yaw.cos(), 0.0, -car.yaw.sin());
            let mut pos = car.pos + right * 3.2;
            self.world.collide_circle(&mut pos, 0.4);
            pos.y = self.world.ground_height(pos.x, pos.z);
            self.player.pos = pos;
            self.player.vel = Vec3::ZERO;
            self.player.car = None;
        }
        if let Some(audio) = &self.audio { audio.play(Effect::Door); }
        self.toast(&format!("Прибыли: {}", name));
    }

    fn pool_entry_position(&self) -> Option<Vec3> {
        let zone = self.world.water.iter().find(|zone| zone.kind == world::WaterKind::Pool)?;
        let mut pos = Vec3::new(
            (zone.bb.min.x + zone.bb.max.x) * 0.5,
            0.0,
            zone.bb.min.y - 2.0,
        );
        self.world.collide_circle(&mut pos, 0.36);
        pos.y = self.world.ground_height(pos.x, pos.z) + 0.02;
        Some(pos)
    }

    fn use_ticket_attraction(&mut self, place: Place) {
        let price = if place.kind == PlaceKind::Pool { 15 } else { 20 };
        if place.kind == PlaceKind::Pool && self.pool_admitted {
            self.toast("Билет в бассейн уже куплен");
            return;
        }
        if self.player.money < price {
            self.toast(&format!("Нужно ${}", price));
            return;
        }
        self.player.money -= price;
        if place.kind == PlaceKind::Pool {
            self.pool_admitted = true;
            if let Some(entry) = self.pool_entry_position() {
                self.player.pos = entry;
            }
            self.player.vel = Vec3::ZERO;
            self.player.vy = 0.0;
            self.player.swimming = false;
            self.toast("Билет в бассейн оформлен · $15");
        } else {
            self.ride_origin = self.player.pos;
            self.ride_time = 0.001;
            self.toast("Колесо обозрения · $20");
        }
        self.save_cd = 0.0;
    }

    fn interact(&mut self) {
        if self.interior.is_some() {
            self.interior_interact();
            return;
        }
        if self.enter_building() { return; }
        if let Some(place) = self.places.nearest_access(Vec2::new(self.player.pos.x, self.player.pos.z), |kind| {
            matches!(kind, PlaceKind::BusStop | PlaceKind::Pool | PlaceKind::Amusement)
        }) {
            let target = place.access_point();
            let distance = planar_distance(self.player.pos, Vec3::new(target.x, self.player.pos.y, target.y));
            if distance < 6.0 {
                match place.kind {
                    PlaceKind::BusStop => self.board_bus(place),
                    PlaceKind::Pool | PlaceKind::Amusement => self.use_ticket_attraction(place),
                    _ => {}
                }
                return;
            }
        }
        for (kind, pos) in shops::sites(&self.world) {
            if planar_distance(self.player.pos, pos) < 3.2 {
                self.shop_sel = 0;
                self.mode = Mode::Shop(kind);
                return;
            }
        }
        let Some(kind) = self.jobs.nearest(self.player.pos, 4.0) else {
            self.toast("Рядом нет магазина или точки работы");
            return;
        };
        if self.jobs.active_info().is_some() {
            self.toast(game::jobs::JobStartError::Busy.message());
            return;
        }
        let mut driver = self.player.car.and_then(|i| self.car_snapshot(i));
        let mut transfer = None;
        let mut reserved_job_car = false;
        if matches!(kind, JobKind::Police | JobKind::Paramedic) {
            if self.player.car.is_some() {
                self.toast("Выйдите из машины и заберите служебный транспорт");
                return;
            }
            let car_kind = if kind == JobKind::Police { KIND_POLICE } else { KIND_VAN };
            let Some(index) = self.spawn_job_vehicle(car_kind, self.jobs.site(kind)) else {
                self.toast("Не удалось выделить служебную машину — место занято");
                return;
            };
            self.jobs_car = Some(index);
            self.player.car = Some(index);
            if let Some(car) = self.cars.get_mut(index) {
                car.driver = Driver::Player;
                car.wanted_car = false;
                car.cops_out = false;
            }
            driver = self.car_snapshot(index);
            reserved_job_car = true;
        }
        if kind == JobKind::Transfer {
            let Some(index) = self.spawn_transfer_car() else {
                self.toast("Не удалось выделить машину — место занято");
                return;
            };
            transfer = self.car_snapshot(index);
            reserved_job_car = true;
        }
        match self.jobs.start(kind, driver, transfer) {
            Ok(event) => self.apply_job_event(event),
            Err(error) => {
                if reserved_job_car {
                    if let Some(id) = self.jobs_car.take().and_then(|i| self.car_id(i)) {
                        self.release_job_car(id);
                        if let Some(car) = self.cars.get_mut(id.index).filter(|car| car.generation == id.generation) {
                            if self.player.car == Some(id.index) {
                                self.player.car = None;
                            }
                            car.driver = Driver::None;
                        }
                    }
                }
                self.toast(error.message());
            }
        }
    }

    fn spawn_transfer_car(&mut self) -> Option<usize> {
        let base = self.jobs.transfer_pickup();
        let mut pos = None;
        for radius in [0.0, 4.0, -4.0, 8.0, -8.0] {
            let mut candidate = base + Vec3::new(radius, 0.0, 0.0);
            if self.world.collide_circle(&mut candidate, 1.7).is_some() { continue; }
            candidate.y = self.world.ground_height(candidate.x, candidate.z);
            if self.cars.iter().filter(|c| c.alive).all(|c| c.pos.distance(candidate) > 5.0) {
                pos = Some(candidate);
                break;
            }
        }
        let pos = pos?;
        let mut car = Car::new(KIND_SPORT, pos, PI * 0.5, car::hex_color(0x7b3fa0));
        car.driver = Driver::Target;
        car.ai.node = (2, 3);
        let index = self.add_car(car);
        self.jobs_car = Some(index);
        Some(index)
    }

    fn car_id(&self, index: usize) -> Option<CarId> {
        self.cars.get(index).map(|car| CarId { index, generation: car.generation })
    }

    fn car_snapshot(&self, index: usize) -> Option<JobCar> {
        let car = self.cars.get(index)?;
        JobCar::from_car(CarId { index, generation: car.generation }, car)
    }

    fn release_job_car(&mut self, id: CarId) {
        if let Some(car) = self.cars.get_mut(id.index).filter(|car| car.generation == id.generation) {
            if car.driver == Driver::Target { car.driver = Driver::None; }
        }
        if self.jobs_car.and_then(|i| self.car_id(i)) == Some(id) {
            self.jobs_car = None;
        }
    }

    fn apply_job_event(&mut self, event: game::jobs::JobEvent) {
        if let Some(id) = event.release_car { self.release_job_car(id); }
        if event.reward > 0 {
            self.player.money = self.player.money.saturating_add(event.reward);
            self.stats.earned = self.stats.earned.saturating_add(event.reward);
            self.earned_popup = 3.0;
        }
        if event.extra_heat > 0.0 { self.player.crime(event.extra_heat); }
        match event.status {
            JobStatus::Completed => self.stats.missions = self.stats.missions.saturating_add(1),
            JobStatus::Failed | JobStatus::Cancelled => self.stats.failed = self.stats.failed.saturating_add(1),
            _ => {}
        }
        if event.reward > 0 {
            self.toast(&format!("{} +${}", event.toast, money(event.reward)));
        } else {
            self.toast(event.toast);
        }
        self.save_cd = 0.0;
    }

    fn update_jobs(&mut self, dt: f32) {
        if self.jobs.active_info().is_none() { return; }
        let target_id = self.jobs.transfer_car_id();
        let mut target = target_id.and_then(|id| {
            (self.jobs_car.and_then(|i| self.car_id(i)) == Some(id))
                .then(|| self.car_snapshot(id.index)).flatten()
        });
        if target_id.is_some() && target.is_none() {
            if let Some(old) = target_id { self.release_job_car(old); }
            if let Some(index) = self.spawn_transfer_car() {
                if let Some(replacement) = self.car_snapshot(index) {
                    if self.jobs.replace_transfer_car(replacement) {
                        target = Some(replacement);
                    } else if let Some(id) = self.car_id(index) {
                        self.release_job_car(id);
                    }
                }
            }
        }
        let driver = self.player.car.and_then(|i| self.car_snapshot(i));
        if let Some(event) = self.jobs.tick(dt, self.player.pos, driver, target) {
            self.apply_job_event(event);
        }
    }

    fn shop_item_count(&self) -> usize {
        match self.mode {
            Mode::Shop(ShopKind::Weapons) => WEAPONS_CATALOG.len(),
            Mode::Shop(ShopKind::Clothes) => shops::CLOTHES_CATALOG.len(),
            Mode::Shop(ShopKind::Restaurant) => shops::FOOD_CATALOG.len(),
            Mode::Shop(ShopKind::Dealership) => shops::CAR_DEALS.len(),
            Mode::Shop(ShopKind::Nuclear) => 5,
            _ => 1,
        }
    }

    fn buy_selected(&mut self) {
        match self.mode {
            Mode::Shop(ShopKind::Weapons) => {
                let action = WEAPONS_CATALOG[self.shop_sel].action;
                let equipped = game::shops::WeaponId::from_index(self.player.weapon);
                let mut state = shops::WeaponShopState {
                    owned: &mut self.player.owned, mag: &mut self.player.magazine,
                    reserve: &mut self.player.ammo, armor: &mut self.player.armor,
                    equipped, mag_capacity: WEAPONS[self.player.weapon].capacity, reserve_capacity: 180,
                };
                match shops::buy_weapon(action, &mut self.player.money, &mut state) {
                    Ok(()) => {
                        if let WeaponAction::Unlock(weapon) = action { self.player.select_weapon(weapon.index()); }
                        self.toast("Покупка оформлена");
                        self.save_cd = 0.0;
                    }
                    Err(shops::PurchaseError::AlreadyOwned) => {
                        if let WeaponAction::Unlock(weapon) = action {
                            if self.player.select_weapon(weapon.index()) {
                                self.toast("Оружие экипировано");
                            }
                        } else {
                            self.toast(shops::PurchaseError::AlreadyOwned.message());
                        }
                    }
                    Err(error) => self.toast(error.message()),
                }
            }
            Mode::Shop(ShopKind::Clothes) => {
                let item = shops::CLOTHES_CATALOG[self.shop_sel].item;
                if self.wardrobe.owns(item) {
                    if self.wardrobe.equip(item).is_ok() {
                        self.toast("Одежда надета");
                        self.save_cd = 0.0;
                    }
                } else {
                    match self.wardrobe.buy(item, &mut self.player.money) {
                        Ok(()) => {
                            let _ = self.wardrobe.equip(item);
                            self.toast("Куплено и надето");
                            self.save_cd = 0.0;
                        }
                        Err(error) => self.toast(error.message()),
                    }
                }
            }
            Mode::Shop(ShopKind::Restaurant) => {
                let Some(offer) = shops::food_offer(self.shop_sel) else { return };
                if self.player.hunger >= 100.0 && self.player.hp >= 100.0 {
                    self.toast("Вы полностью сыты и здоровы");
                    return;
                }
                if self.player.money < offer.price {
                    self.toast(shops::PurchaseError::InsufficientFunds { price: offer.price, available: self.player.money }.message());
                    return;
                }
                self.player.money -= offer.price;
                let restored = self.player.eat(offer.satiety);
                self.player.hp = (self.player.hp + 8.0).min(100.0);
                self.toast(&format!("{}: +{} сытости", offer.name, restored as u32));
                self.save_cd = 0.0;
            }
            Mode::Shop(ShopKind::Dealership) => {
                let id = self.shop_sel;
                if self.owned_cars.contains(&id) {
                    match shops::sell_car(id, &mut self.player.money, &mut self.owned_cars) {
                        Ok(deal) => {
                            if let Some(index) = self.cars.iter().rposition(|car| car.alive && car.deal_id == Some(id)) {
                                self.cars[index].alive = false;
                                self.cars[index].driver = Driver::None;
                            }
                            self.toast(&format!("{} продан за ${}", deal.name, money(deal.sell_price)));
                            self.save_cd = 0.0;
                        }
                        Err(error) => self.toast(error.message()),
                    }
                } else {
                    match shops::buy_car(id, &mut self.player.money, &mut self.owned_cars) {
                        Ok(deal) => {
                            let mut pos = self.world.garage + Vec3::new(4.0 + (self.owned_cars.len() % 4) as f32 * 5.0, 0.0, 14.0);
                            self.world.collide_circle(&mut pos, 1.7);
                            pos.y = self.world.ground_height(pos.x, pos.z);
                            let mut car = Car::new(deal.kind, pos, FRAC_PI_2, car::hex_color(if id == 0 { 0xd8b21c } else { 0x8b98a8 }));
                            car.deal_id = Some(id);
                            car.driver = Driver::None;
                            self.add_car(car);
                            self.toast(&format!("{} куплен и ждёт у гаража", deal.name));
                            self.save_cd = 0.0;
                        }
                        Err(error) => self.toast(error.message()),
                    }
                }
            }
            Mode::Shop(ShopKind::Nuclear) => {
                if self.shop_sel < 4 {
                    self.nuclear_target = Some(self.shop_sel);
                    self.toast("Цель выбрана. Нажмите «ЗАПУСТИТЬ» для подтверждения.");
                } else if let Some(index) = self.nuclear_target {
                    self.launch_nuclear(index);
                } else {
                    self.toast("Сначала выберите цель");
                }
            }
            _ => {}
        }
    }

    fn launch_nuclear(&mut self, target_index: usize) {
        let target = match target_index {
            0 => Vec3::ZERO,
            1 => self.world.police_station,
            2 => self.world.hospital,
            _ => self.places.nearest(Vec2::new(-352.0, -352.0), |kind| kind == PlaceKind::Gang)
                .map(|place| Vec3::new(place.pos.x, 0.0, place.pos.y))
                .unwrap_or(Vec3::new(-352.0, 0.0, -352.0)),
        };
        let ground = self.world.ground_height(target.x, target.z);
        let impact = Vec3::new(target.x, ground + 1.0, target.z);
        self.world.destroy_buildings(target.xz(), 95.0);
        self.fx.explosion(impact);
        self.blast(impact, 145.0, 520.0);
        self.flash = 1.0;
        self.player.shake = 1.0;
        self.player.crime(50.0);
        self.alarm = 8.0;
        for ped in &mut self.peds {
            if ped.pos.distance(impact) < 220.0 { ped.panic_now(); }
        }
        self.nuclear_target = None;
        self.mode = Mode::Play;
        self.save_cd = 0.0;
        self.toast("ЯДЕРНЫЙ УДАР: район уничтожен");
    }

    fn update_bullets(&mut self, dt: f32) {
        let mut keep: Vec<Bullet> = Vec::new();
        let mut pending = std::mem::take(&mut self.bullets);
        for mut b in pending.drain(..) {
            b.life -= dt;
            if b.life <= 0.0 {
                continue;
            }
            let step = b.vel * dt;
            let start = b.pos;
            b.pos += step;
            let dir = b.vel.normalize_or_zero();
            if let Some(t) = self.world.raycast_solid(start, dir, step.length() + 0.4) {
                self.fx.sparks(start + dir * t, Vec3::Y, 3);
                continue;
            }
            let mut consumed = false;
            if !b.from_player {
                let eye = self.player.eye();
                let closest = closest_on_seg(start, b.pos, eye);
                if closest.distance(eye) < 0.55 && self.player.car.is_none() {
                    self.damage_player(b.dmg);
                    self.flash = (self.flash + 0.55).min(1.0);
                    consumed = true;
                } else if let Some(ci) = self.player.car {
                    if ray_car(start, dir, &self.cars[ci]).map(|t| t < step.length() + 0.6).unwrap_or(false) {
                        self.cars[ci].damage(b.dmg);
                        self.fx.sparks(b.pos, Vec3::Y, 3);
                        consumed = true;
                    }
                }
            } else {
                for c in &mut self.cars {
                    if !c.alive {
                        continue;
                    }
                    if let Some(t) = ray_car(start, dir, c) {
                        if t < step.length() + 0.8 {
                            c.damage(b.dmg * 0.5);
                            self.fx.sparks(b.pos, Vec3::Y, 4);
                            consumed = true;
                            break;
                        }
                    }
                }
                if !consumed {
                    for p in &mut self.peds {
                        if p.dead {
                            continue;
                        }
                        let center = p.pos + Vec3::Y * if p.kind == PED_CIV { 1.0 } else { 0.35 };
                        if closest_on_seg(start, b.pos, center).distance(center) < if p.kind == PED_CIV { 0.7 } else { 0.45 } {
                            let killed = p.damage(b.dmg);
                            self.fx.blood(center, dir);
                            if killed && p.kind == PED_CIV {
                                self.player.crime(1.3);
                                self.stats.killed_peds += 1;
                            }
                            consumed = true;
                            break;
                        }
                    }
                }
                if !consumed {
                    for i in 0..self.police.officers.len() {
                        if self.police.officers[i].dead {
                            continue;
                        }
                        let c = self.police.officers[i].pos + Vec3::Y * 1.15;
                        if closest_on_seg(start, b.pos, c).distance(c) < 0.55 {
                            let killed = self.police.damage_officer(i, b.dmg);
                            self.fx.blood(c, dir);
                            if killed {
                                self.player.crime(2.4);
                                self.stats.killed_cops += 1;
                                self.player.money += 80;
                                self.player.ammo[1] += 8;
                                self.stats.earned += 80;
                            }
                            consumed = true;
                            break;
                        }
                    }
                }
            }
            if !consumed {
                keep.push(b);
            }
        }
        self.bullets = keep;
    }

    fn update_rockets(&mut self, dt: f32) {
        let mut keep = Vec::new();
        for mut rocket in std::mem::take(&mut self.rockets) {
            rocket.life -= dt;
            let start = rocket.pos;
            let step = rocket.vel * dt;
            let dir = rocket.vel.normalize_or_zero();
            rocket.pos += step;
            self.fx.smoke(rocket.pos - dir * 0.4, 1, 0.22, 0.35);
            let mut impact = None;
            if let Some(distance) = self.world.raycast_solid(start, dir, step.length() + 0.25) {
                impact = Some(start + dir * distance);
            } else if rocket.pos.y <= self.world.ground_height(rocket.pos.x, rocket.pos.z) + 0.15 {
                impact = Some(rocket.pos);
            } else {
                for car in &self.cars {
                    if car.alive && ray_car(start, dir, car).map(|distance| distance < step.length() + 0.7).unwrap_or(false) {
                        impact = Some(rocket.pos);
                        break;
                    }
                }
                if impact.is_none() {
                    for ped in &self.peds {
                        if ped.dead { continue; }
                        let center = ped.pos + Vec3::Y * 0.9;
                        if closest_on_seg(start, rocket.pos, center).distance(center) < 0.85 {
                            impact = Some(rocket.pos);
                            break;
                        }
                    }
                }
                if impact.is_none() {
                    for officer in &self.police.officers {
                        if officer.dead { continue; }
                        let center = officer.pos + Vec3::Y * 1.0;
                        if closest_on_seg(start, rocket.pos, center).distance(center) < 0.8 {
                            impact = Some(rocket.pos);
                            break;
                        }
                    }
                }
            }
            if impact.is_none() && rocket.life <= 0.0 { impact = Some(rocket.pos); }
            if let Some(pos) = impact {
                self.fx.explosion(pos);
                self.blast(pos, 11.0, 220.0);
                self.flash = (self.flash + 0.45).min(1.0);
                self.player.shake = (self.player.shake + 0.65).min(1.0);
                self.player.crime(1.8);
            } else {
                keep.push(rocket);
            }
        }
        self.rockets = keep;
    }

    fn update_grenades(&mut self, dt: f32) {
        let mut keep: Vec<Grenade> = Vec::new();
        let mut pending = std::mem::take(&mut self.grenades);
        for mut g in pending.drain(..) {
            g.fuse -= dt;
            g.spin += dt * 9.0;
            g.vel.y -= 20.0 * dt;
            g.pos += g.vel * dt;
            if g.pos.y < 0.3 {
                g.pos.y = 0.3;
                g.vel.y = -g.vel.y * 0.35;
                g.vel.x *= 0.65;
                g.vel.z *= 0.65;
            }
            if g.fuse <= 0.0 {
                self.fx.explosion(g.pos);
                self.blast(g.pos, 7.0, 60.0);
                self.player.crime(2.6);
                self.flash = (self.flash + 0.7).min(1.0);
                self.player.shake = 0.8;
                for p in &mut self.peds {
                    if p.pos.distance(g.pos) < 32.0 {
                        p.panic_now();
                    }
                }
            } else {
                keep.push(g);
            }
        }
        self.grenades = keep;
    }

    fn blast(&mut self, pos: Vec3, radius: f32, dmg: f32) {
        for c in &mut self.cars {
            if !c.alive || c.wrecked {
                continue;
            }
            let d = c.pos.distance(pos);
            if d < radius {
                let f = 1.0 - (d / radius).clamp(0.0, 1.0);
                c.damage(dmg * 1.5 * f);
                c.vel += (c.pos - pos).normalize_or_zero() * f * 9.0;
            }
        }
        for p in &mut self.peds {
            let d = p.pos.distance(pos);
            if d < radius {
                let f = 1.0 - (d / radius).clamp(0.0, 1.0);
                if p.damage(dmg * 1.4 * f) && p.kind == PED_CIV {
                    self.stats.killed_peds += 1;
                }
            }
        }
        for i in 0..self.police.officers.len() {
            let d = self.police.officers[i].pos.distance(pos);
            if d < radius {
                let killed = self.police.damage_officer(i, dmg * 1.3 * (1.0 - (d / radius).clamp(0.0, 1.0)));
                if killed {
                    self.stats.killed_cops += 1;
                }
            }
        }
        let d = self.player.pos.distance(pos);
        if d < radius {
            self.damage_player(dmg * (1.0 - (d / radius).clamp(0.0, 1.0)));
            self.player.shake = (self.player.shake + 0.7).min(1.0);
        }
    }

    fn update_police(&mut self, dt: f32) {
        {
            let cars = &self.cars;
            self.cop_ids.retain(|&i| cars[i].alive && cars[i].driver == Driver::Cop);
        }
        let stars = self.player.wanted.stars();
        let ppos = self.player.pos;
        let police_target = if self.player.wanted.searching() { self.last_seen } else { ppos };
        let in_car = self.player.car.is_some();
        self.police.reconcile_air(stars, police_target);
        let air_attacks = self.police.update_air(dt, &self.world, police_target, self.player.wanted.searching());
        for (origin, direction) in air_attacks {
            for shot in 0..3 {
                let spread = (shot - 1) as f32 * 0.018;
                let side = Vec3::new(direction.z, 0.0, -direction.x) * spread;
                let aim = (direction + side).normalize_or_zero();
                self.bullets.push(Bullet::new(origin, aim * 95.0, if in_car { 10.0 } else { 16.0 }, false));
                self.fx.muzzle(origin, aim);
            }
            if let Some(audio) = &self.audio { audio.play_variant(Effect::Shot, 0.7); }
        }
        if stars > 0 {
            self.calm_t = 0.0;
            self.cop_spawn_cd -= dt;
            let want = self.player.wanted.desired_ground_units();
            if self.cop_ids.len() < want && self.cop_spawn_cd <= 0.0 {
                self.spawn_cop();
                self.cop_spawn_cd = (4.2 - stars as f32 * 0.45).max(1.5);
            }
        } else {
            self.calm_t += dt;
            if self.calm_t > 2.5 {
                let calm = self.calm_t;
                let mut drop: Vec<usize> = Vec::new();
                for &i in &self.cop_ids {
                    if self.cars[i].pos.distance(ppos) > 70.0 || calm > 14.0 {
                        drop.push(i);
                    }
                }
                for i in drop {
                    self.cars[i].alive = false;
                    self.cars[i].driver = Driver::None;
                }
                {
                    let cars = &self.cars;
                    self.cop_ids.retain(|&i| cars[i].alive && cars[i].driver == Driver::Cop);
                }
                if calm > 9.0 {
                    self.police.clear();
                }
            }
        }
        for &i in &self.cop_ids {
            self.cars[i].siren += dt * 7.0;
        }
        if self.player.car.is_none() {
            for &i in &self.cop_ids {
                if !self.cars[i].alive || self.cars[i].cops_out || self.cars[i].wrecked {
                    continue;
                }
                let d = self.cars[i].pos.distance(if self.player.wanted.searching() { self.last_seen } else { ppos });
                if d < 26.0 && self.cars[i].vel.length() < 6.5 {
                    self.cars[i].cops_out = true;
                    let (p, y) = (self.cars[i].pos, self.cars[i].yaw);
                    self.police.spawn_pair(p, y, i);
                }
            }
        }
        let police_target = if self.player.wanted.searching() { self.last_seen } else { ppos };
        let bullets_before = self.bullets.len();
        self.police.update(dt, &self.world, self.player.wanted.stars(), police_target, police_target + Vec3::Y * 1.55, in_car, &mut self.bullets, &mut self.fx);
        if self.bullets.len() > bullets_before {
            if let Some(audio) = &self.audio { audio.play_variant(Effect::Shot, 0.82); }
        }
    }

    fn spawn_cop(&mut self) {
        let mut pos = None;
        for _ in 0..50 {
            let k = self.rng.irange(0, N);
            let l = self.rng.irange(0, N);
            let p = Vec3::new(world::road_center(k), 0.0, world::road_center(l));
            let d = p.distance(self.player.pos);
            if d > 85.0 && d < 195.0 {
                pos = Some((p, k, l));
                break;
            }
        }
        let (p, k, l) = pos.unwrap_or((Vec3::new(world::road_center(0), 0.0, world::road_center(N - 2)), 0, N - 2));
        let dir = (self.player.pos - p).normalize_or_zero();
        let yaw = dir.x.atan2(dir.z);
        let mut c = Car::new(KIND_POLICE, p, yaw, car::hex_color(0x141821));
        c.driver = Driver::Cop;
        c.ai.node = (k, l);
        c.ai.dir = Vec3::Z;
        let i = self.add_car(c);
        self.cop_ids.push(i);
    }

    fn add_car(&mut self, mut car: Car) -> usize {
        car.flying = car.flying || self.cheats.flying_cars;
        if let Some(i) = self.cars.iter().position(|c| !c.alive && c.driver == Driver::None) {
            let generation = self.cars[i].generation.saturating_add(1);
            self.cars[i] = car;
            self.cars[i].generation = generation;
            i
        } else {
            self.cars.push(car);
            self.cars.len() - 1
        }
    }

    fn car_collisions(&mut self) {
        let n = self.cars.len();
        for i in 0..n {
            if !self.cars[i].alive {
                continue;
            }
            let (a, b) = self.cars.split_at_mut(i + 1);
            let c1 = &mut a[i];
            for j in (i + 1)..n {
                let c2 = &mut b[j - i - 1];
                if !c2.alive {
                    continue;
                }
                let reach = c1.spec().radius + c2.spec().radius;
                if c1.pos.distance_squared(c2.pos) > reach * reach {
                    continue;
                }
                if let Some(closing) = car::resolve_car_pair(c1, c2) {
                    if closing > 6.0 {
                        let mid = (c1.pos + c2.pos) * 0.5 + Vec3::Y * 0.8;
                        self.fx.sparks(mid, Vec3::Y, 5);
                        if self.player.car == Some(i) || self.player.car == Some(j) {
                            self.player.shake = (self.player.shake + 0.25).min(0.8);
                        }
                    }
                }
            }
        }
        for car in &mut self.cars {
            if car.alive {
                car.resolve_world_collisions(&mut self.world);
            }
        }
    }

    fn update_peds(&mut self, dt: f32) {
        let threat = if self.alarm > 0.0 || self.peds.iter().any(|p| !p.dead && (p.hostile || p.gang_alert)) {
            Some(self.player.pos)
        } else {
            None
        };
        for p in &mut self.peds {
            p.sim_time = self.time;
            p.refresh_danger_stance(&self.world);
            p.update(dt, &mut self.world, threat, &mut self.rng);
            let far = p.pos.distance(self.player.pos) > 360.0;
            let old_dead = p.dead && p.dead_t > 25.0 && p.pos.distance(self.player.pos) > 70.0;
            if p.kind == PED_CIV && (old_dead || (far && p.home_building.is_none())) {
                let replacement = p.home_building.and_then(|building| {
                    Ped::new_at_apartment_door(PED_CIV, building, &self.world, &mut self.rng)
                }).unwrap_or_else(|| Ped::new(PED_CIV, self.world.any_sidewalk_near(&mut self.rng, self.player.pos, 95.0), &mut self.rng));
                *p = replacement;
            }
        }
        for i in 0..self.peds.len() {
            if self.peds[i].dead || !self.peds[i].hostile || self.player.car.is_some() {
                continue;
            }
            let distance = self.peds[i].pos.distance(self.player.pos);
            if distance > 32.0 {
                continue;
            }
            let origin = self.peds[i].eye();
            let target = self.player.pos + Vec3::Y * 1.15;
            if !game::combat_ai::has_sight(&self.world, origin, target, 34.0) {
                continue;
            }
            if self.peds[i].armed && self.peds[i].fire_cooldown > 0.39 {
                let direction = (target - origin).normalize_or_zero();
                let damage = if self.peds[i].kind == PED_GANG { 12.0 } else { 8.0 };
                self.bullets.push(Bullet::new(origin + direction * 0.45, direction * 72.0, damage, false));
                if let Some(audio) = &self.audio { audio.play_variant(Effect::Shot, 0.82); }
            } else if self.peds[i].melee_cooldown > 0.58 && distance < 1.85 {
                let away = (self.player.pos - self.peds[i].pos).normalize_or_zero();
                let damage = if self.peds[i].kind == PED_GANG { 16.0 } else { 10.0 };
                if self.damage_player(damage) {
                    continue;
                }
                self.player.vel += away * 3.0 + Vec3::Y * 1.5;
                self.fx.blood(self.player.pos + Vec3::Y, -away);
                if let Some(audio) = &self.audio { audio.play_variant(Effect::Punch, 0.88); }
            }
        }
        self.update_gangs(dt);
        // car run-overs
        let player_car = self.player.car;
        for ci in 0..self.cars.len() {
            if !self.cars[ci].alive {
                continue;
            }
            let speed = self.cars[ci].vel.length();
            if speed < 6.0 {
                continue;
            }
            let cpos = self.cars[ci].pos;
            let yaw = self.cars[ci].yaw;
            let half = self.cars[ci].spec().len * 0.5 + 0.15;
            let f = Vec3::new(yaw.sin(), 0.0, yaw.cos());
            let r = Vec3::new(f.z, 0.0, -f.x);
            for p in &mut self.peds {
                if p.dead {
                    continue;
                }
                let d = p.pos - cpos;
                if d.dot(f).abs() < half && d.dot(r).abs() < 1.05 {
                    p.run_over();
                    self.fx.blood(p.pos + Vec3::Y * if p.kind == PED_CIV { 0.6 } else { 0.25 }, f);
                    if Some(ci) == player_car && p.kind == PED_CIV {
                        self.player.crime(0.9);
                        self.stats.killed_peds += 1;
                    }
                }
            }
        }
    }

    fn update_gangs(&mut self, _dt: f32) {
        let Some(territory) = self.places.places.iter().find(|place| place.kind == PlaceKind::Gang) else { return };
        let territory_pos = Vec3::new(territory.pos.x, 0.0, territory.pos.y);
        let player = self.player.pos;
        let player_in_zone = Vec3::new(player.x - territory_pos.x, 0.0, player.z - territory_pos.z).length() < 82.0;
        for index in 0..self.peds.len() {
            if self.peds[index].kind != PED_GANG { continue; }
            let player_distance = Vec3::new(self.peds[index].pos.x - player.x, 0.0, self.peds[index].pos.z - player.z).length();
            if self.peds[index].dead {
                if self.peds[index].dead_t > 18.0 && player_distance > 130.0 {
                    let spawn = (0..16).find_map(|attempt| {
                        let angle = index as f32 * 2.399 + attempt as f32 * 0.73;
                        let radius = 18.0 + (index % 4) as f32 * 6.0 + attempt as f32 * 1.5;
                        let candidate = territory_pos + Vec3::new(angle.cos() * radius, 0.0, angle.sin() * radius);
                        self.world.building_at(Vec2::new(candidate.x, candidate.z)).is_none().then_some(candidate)
                    }).unwrap_or(territory_pos + Vec3::new(38.0, 0.0, 38.0));
                    let mut replacement = Ped::new(PED_GANG, spawn, &mut self.rng);
                    replacement.home = Some(territory_pos);
                    replacement.target = territory_pos;
                    self.peds[index] = replacement;
                }
                continue;
            }
            let territory_distance = Vec3::new(self.peds[index].pos.x - territory_pos.x, 0.0, self.peds[index].pos.z - territory_pos.z).length();
            if (player_in_zone && player_distance < 72.0) || (self.alarm > 0.0 && player_distance < 55.0) {
                self.peds[index].gang_alert = true;
            }
            if !player_in_zone && player_distance > 90.0 {
                self.peds[index].gang_alert = false;
            }
            if !self.peds[index].gang_alert { continue; }
            self.peds[index].hostile = true;
            self.peds[index].aggression = self.peds[index].aggression.max(0.85);
            self.peds[index].home = Some(territory_pos);
            if territory_distance > 100.0 {
                self.peds[index].gang_alert = false;
                self.peds[index].hostile = false;
                self.peds[index].target = territory_pos;
            }
        }
    }

    fn update_pickups(&mut self, dt: f32) {
        let ppos = self.player.pos;
        let on_foot = self.player.car.is_none();
        let mut msg: Option<String> = None;
        let grenade_key = short_key(&self.settings.bindings.label(Action::Grenade));
        for p in &mut self.pickups {
            if p.cd > 0.0 {
                p.cd -= dt;
                continue;
            }
            p.phase += dt;
            if on_foot && p.pos.distance(ppos) < 1.9 {
                match p.kind {
                    0 => {
                        if self.player.heal(40.0) {
                            p.cd = 40.0;
                            msg = Some("Кот-аптечка: +40 здоровья".to_owned());
                        }
                    }
                    1 => {
                        if self.player.add_armor(50.0) {
                            p.cd = 40.0;
                            msg = Some("Пёс-охранник: +50 брони".to_owned());
                        }
                    }
                    _ => {
                        self.player.grenades += 1;
                        p.cd = 45.0;
                        msg = Some(format!("Микроволновка-граната +1 ({grenade_key} — бросок)"));
                    }
                }
            }
        }
        if let Some(m) = msg {
            if let Some(audio) = &self.audio { audio.play(Effect::Pickup); }
            self.toast(&m);
        }
    }

    fn update_wanted(&mut self, dt: f32) {
        let ppos = self.player.pos;
        let peye = self.player.eye();
        let mut seen = false;
        for &i in &self.cop_ids {
            let c = &self.cars[i];
            if c.alive && !c.cops_out && game::combat_ai::has_sight(&self.world, c.pos + Vec3::Y * 1.3, peye, 80.0) {
                seen = true;
                break;
            }
        }
        if !seen {
            seen = self.police.officers.iter().any(|o| !o.dead
                && game::combat_ai::has_sight(&self.world, o.pos + Vec3::Y * 1.55, peye, 55.0));
        }
        if seen { self.last_seen = ppos; }
        self.player.wanted.update(dt, seen);
    }

    fn maintain_traffic(&mut self, dt: f32) {
        self.traffic_cd -= dt;
        let alive = self.cars.iter().filter(|c| c.alive && c.driver == Driver::Traffic).count();
        if alive < 64 && self.traffic_cd <= 0.0 {
            self.traffic_cd = 0.75;
            for _ in 0..8 {
                if let Some(c) = car::spawn_traffic_car(&mut self.rng, &mut self.world, &self.cars, self.player.pos) {
                    if c.pos.distance(self.player.pos) > 70.0 {
                        self.add_car(c);
                        break;
                    }
                }
            }
        }
        let ppos = self.player.pos;
        for c in &mut self.cars {
            if !c.alive {
                continue;
            }
            if c.driver == Driver::Traffic && c.pos.distance(ppos) > 340.0 {
                c.alive = false;
                c.driver = Driver::None;
            }
            if c.wrecked && c.burn > 26.0 && c.pos.distance(ppos) > 50.0 {
                c.alive = false;
                c.driver = Driver::None;
            }
        }
    }

    fn update_burn(&mut self, dt: f32) {
        let due = self.smoke_cd <= 0.0;
        if due {
            self.smoke_cd = 0.13;
        }
        for i in 0..self.cars.len() {
            let (pos, alive, wrecked, burn) = {
                let c = &self.cars[i];
                (c.pos, c.alive, c.wrecked, c.burn)
            };
            if !alive {
                continue;
            }
            if wrecked && burn <= 0.0 {
                self.car_explode(i);
                continue;
            }
            if wrecked {
                self.cars[i].burn += dt;
                if due {
                    self.fx.smoke(pos + Vec3::Y * 0.9, 1, 1.1, 0.1);
                    self.fx.small_glow(pos + Vec3::Y * 0.8, [1.7, 0.65, 0.12], 0.28, 1.6);
                }
            }
        }
    }

    fn car_explode(&mut self, ci: usize) {
        if !self.cars[ci].alive || self.cars[ci].burn > 0.0 {
            return;
        }
        self.cars[ci].burn = 0.0001;
        let pos = self.cars[ci].pos;
        let is_player = self.cars[ci].driver == Driver::Player;
        self.fx.explosion(pos + Vec3::Y * 0.8);
        if let Some(audio) = &self.audio { audio.play(Effect::Explosion); }
        self.blast(pos + Vec3::Y * 0.5, 7.0, 55.0);
        self.flash = (self.flash + 0.5).min(1.0);
        self.player.shake = (self.player.shake + 0.6).min(1.0);
        if is_player {
            self.player.car = None;
            self.damage_player(40.0);
            let right = Vec3::new(self.cars[ci].yaw.cos(), 0.0, -self.cars[ci].yaw.sin());
            self.player.pos = pos + right * 2.6 + Vec3::Y * 0.1;
            self.cars[ci].driver = Driver::None;
            self.toast("Машина уничтожена!");
        }
    }

    fn camera(&mut self, dt: f32) {
        match self.mode {
            Mode::Menu | Mode::Intro | Mode::Wanted => {
                let t = self.menu_time;
                let a = 0.9 + t * 0.026;
                let r = 148.0;
                self.cam.eye = Vec3::new(a.cos() * r, 46.0 + (t * 0.17).sin() * 5.0, a.sin() * r);
                self.cam.target = Vec3::new(0.0, 14.0, 0.0);
                self.cam.fov = 58.0;
            }
            Mode::Dead => {
                let t = self.time;
                self.cam.eye = self.player.pos + Vec3::new((t * 0.4).sin() * 7.0, 9.0, (t * 0.4).cos() * 7.0);
                self.cam.target = self.player.pos + Vec3::Y;
                self.cam.fov = 50.0;
            }
            Mode::Play => {
                if self.ride_time > 0.0 {
                    let angle = self.ride_time * 0.42;
                    let center = self.ride_center();
                    self.cam.eye = center + Vec3::new(angle.cos() * 24.0, 13.0 + angle.sin() * 3.0, angle.sin() * 24.0);
                    self.cam.target = center + Vec3::Y * 8.0;
                    self.cam.fov = 62.0;
                } else if self.vehicle_entry.is_some() {
                    if let Some(entry) = self.vehicle_entry.as_ref().and_then(|entry| self.cars.get(entry.car)) {
                        let right = Vec3::new(entry.yaw.cos(), 0.0, -entry.yaw.sin());
                        self.cam.eye = self.player.pos + Vec3::Y * 1.4 + entry.forward() * 5.2 + right * 2.2;
                        self.cam.target = self.player.pos + Vec3::Y * 0.9;
                        self.cam.fov = 55.0;
                    }
                } else if self.interior.is_some() {
                    let cp = self.cam_pitch.cos();
                    let dir = Vec3::new(self.cam_yaw.sin() * cp, self.cam_pitch.sin(), self.cam_yaw.cos() * cp);
                    self.cam.eye = self.player.pos + Vec3::Y * 1.6;
                    self.cam.target = self.cam.eye + dir * 25.0;
                    self.cam.fov = 68.0;
                } else if let Some(ci) = self.player.car {
                    let c = &self.cars[ci];
                    let f = c.forward();
                    let speed = c.vel.length();
                    let desired_eye = c.pos - f * (8.4 + speed * 0.06) + Vec3::Y * (3.5 + speed * 0.02);
                    let desired_target = c.pos + f * 12.0 + Vec3::Y * 1.4;
                    let k = 1.0 - (-dt * 9.0).exp();
                    self.cam.eye = self.cam.eye.lerp(desired_eye, k);
                    self.cam.target = self.cam.target.lerp(desired_target, k);
                    let fov = 60.0 + speed * 0.35;
                    self.cam.fov += (fov - self.cam.fov) * (dt * 4.0).min(1.0);
                } else {
                    let cp = self.cam_pitch.cos();
                    let dir = Vec3::new(self.cam_yaw.sin() * cp, self.cam_pitch.sin(), self.cam_yaw.cos() * cp);
                    let right = Vec3::new(self.cam_yaw.cos(), 0.0, -self.cam_yaw.sin());
                    let head = self.player.pos + Vec3::Y * 1.6;
                    let mut dist = 3.9;
                    if let Some(t) = self.world.raycast_solid(head, -dir, dist + 0.4) {
                        dist = (t - 0.35).max(0.7);
                    }
                    let desired_eye = head - dir * dist + right * 0.55;
                    let desired_target = desired_eye + dir * 30.0;
                    let k = 1.0 - (-dt * 18.0).exp();
                    self.cam.eye = self.cam.eye.lerp(desired_eye, k);
                    self.cam.target = self.cam.target.lerp(desired_target, k);
                    self.cam.fov += (70.0 - self.cam.fov) * (dt * 5.0).min(1.0);
                }
                let sh = self.player.shake;
                if sh > 0.0 {
                    let t = self.time;
                    let off = Vec3::new((t * 61.3).sin(), (t * 47.1).sin() * 0.7, (t * 71.7).cos()) * sh * 0.22;
                    self.cam.eye += off;
                    self.cam.target += off;
                }
            }
            _ => {}
        }
    }
}

pub fn wrap_angle(mut a: f32) -> f32 {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

fn closest_on_seg(a: Vec3, b: Vec3, p: Vec3) -> Vec3 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-6 {
        return a;
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    a + ab * t
}

fn ray_sphere(origin: Vec3, dir: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let offset = origin - center;
    let b = offset.dot(dir);
    let c = offset.length_squared() - radius * radius;
    let discriminant = b * b - c;
    if discriminant < 0.0 { return None; }
    let root = discriminant.sqrt();
    let near = -b - root;
    let far = -b + root;
    if near > 0.0 { Some(near) } else if far > 0.0 { Some(far) } else { None }
}

fn ray_person(origin: Vec3, dir: Vec3, feet: Vec3, height: f32) -> Option<f32> {
    let human = height > 1.0;
    let mut best = f32::INFINITY;
    for (y, radius) in [
        (height * 0.17, if human { 0.25 } else { 0.25 }),
        (height * 0.48, if human { 0.31 } else { 0.3 }),
        (height * 0.76, if human { 0.34 } else { 0.28 }),
        (if human { height * 0.93 } else { height * 0.72 }, if human { 0.2 } else { 0.2 }),
    ] {
        if let Some(t) = ray_sphere(origin, dir, feet + Vec3::Y * y, radius) {
            best = best.min(t);
        }
    }
    best.is_finite().then_some(best)
}

fn ray_car(origin: Vec3, dir: Vec3, car: &Car) -> Option<f32> {
    let m = Mat4::from_rotation_y(-car.yaw);
    let o = m.transform_vector3(origin - car.pos);
    let d = m.transform_vector3(dir);
    let spec = car.spec();
    let half = Vec3::new(spec.width * 0.5, 0.0, spec.len * 0.5);
    let (min_y, max_y) = (0.2, 1.85);
    let mut tmin = 0.0f32;
    let mut tmax = 1e9f32;
    let axes = [(o.x, d.x, -half.x, half.x), (o.y, d.y, min_y, max_y), (o.z, d.z, -half.z, half.z)];
    for (oi, di, lo, hi) in axes {
        if di.abs() < 1e-5 {
            if oi < lo || oi > hi {
                return None;
            }
        } else {
            let mut t1 = (lo - oi) / di;
            let mut t2 = (hi - oi) / di;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    if tmax < 0.0 {
        None
    } else {
        Some(tmin.max(0.0))
    }
}

fn outfit_appearance(outfit: Outfit) -> Appearance {
    let color = |item: shops::ClothingItem| item.offer().srgb.map(|hex| {
        let c = car::hex_color(hex);
        [c[0], c[1], c[2], 1.0]
    });
    let top = color(outfit.top).unwrap_or([0.3, 0.4, 0.6, 1.0]);
    let bottom = color(outfit.bottom).unwrap_or([0.05, 0.08, 0.14, 1.0]);
    let skin = color(outfit.skin).unwrap_or([0.66, 0.43, 0.30, 1.0]);
    Appearance {
        top, bottom, skin, hat: color(outfit.hat),
        hair_style: outfit.hair_style,
        hair_color: outfit.hair_color,
        top_style: if outfit.top.offer().style == shops::ClothingStyle::Hoodie { TOP_HOODIE } else { TOP_TEE },
        bottom_style: if outfit.bottom.offer().style == shops::ClothingStyle::Cargo { 1 } else { 0 },
        ..Appearance::default()
    }
}

fn weapon_icon_stem(action: WeaponAction) -> &'static str {
    match action {
        WeaponAction::Unlock(shops::WeaponId::Pistol) => "weapon_pistol",
        WeaponAction::Unlock(shops::WeaponId::Smg) => "weapon_smg",
        WeaponAction::Unlock(shops::WeaponId::Shotgun) => "weapon_shotgun",
        WeaponAction::Unlock(shops::WeaponId::Rifle) => "weapon_rifle",
        WeaponAction::Unlock(shops::WeaponId::Rpg) => "weapon_rpg",
        WeaponAction::RefillAmmo => "ammo_refill",
        WeaponAction::Armor => "armor",
    }
}

fn clothing_icon_stem(item: shops::ClothingItem) -> &'static str {
    match item {
        shops::ClothingItem::TeeBlue => "tee_blue",
        shops::ClothingItem::TeeCream => "tee_cream",
        shops::ClothingItem::HoodieCharcoal => "hoodie_charcoal",
        shops::ClothingItem::HoodieWine => "hoodie_wine",
        shops::ClothingItem::JeansIndigo => "jeans_indigo",
        shops::ClothingItem::JeansBlack => "jeans_black",
        shops::ClothingItem::CargoOlive => "cargo_olive",
        shops::ClothingItem::CargoSand => "cargo_sand",
        shops::ClothingItem::NoHat => "no_hat",
        shops::ClothingItem::BaseballCapRed => "cap_red",
        shops::ClothingItem::BaseballCapNavy => "cap_navy",
        shops::ClothingItem::FlatCapBrown => "flatcap_brown",
        shops::ClothingItem::FlatCapGray => "flatcap_gray",
        shops::ClothingItem::SkinPorcelain => "skin_porcelain",
        shops::ClothingItem::SkinPeach => "skin_peach",
        shops::ClothingItem::SkinTan => "skin_tan",
        shops::ClothingItem::SkinUmber => "skin_umber",
        shops::ClothingItem::SkinEbony => "skin_ebony",
    }
}

fn planar_distance(a: Vec3, b: Vec3) -> f32 {
    Vec2::new(a.x - b.x, a.z - b.z).length()
}

fn short_key(label: &str) -> String {
    match label {
        "Space" => "SPACE".to_owned(),
        "ShiftLeft" | "ShiftRight" => "SHIFT".to_owned(),
        "ControlLeft" | "ControlRight" => "CTRL".to_owned(),
        "AltLeft" | "AltRight" => "ALT".to_owned(),
        "Enter" | "NumpadEnter" => "ENTER".to_owned(),
        "ArrowUp" => "↑".to_owned(),
        "ArrowDown" => "↓".to_owned(),
        "ArrowLeft" => "←".to_owned(),
        "ArrowRight" => "→".to_owned(),
        _ => label.trim_start_matches("Key").trim_start_matches("Digit").to_owned(),
    }
}

fn money(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(*c);
    }
    out
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t]
}

fn billboard(eye: Vec3, pos: Vec3, size: f32, spin: f32) -> Mat4 {
    let dir = (eye - pos).normalize_or_zero();
    let mut right = Vec3::Y.cross(dir).normalize_or_zero();
    let mut up = dir.cross(right).normalize_or_zero();
    if spin != 0.0 {
        let (s, c) = spin.sin_cos();
        let r2 = right * c + up * s;
        let u2 = up * c - right * s;
        right = r2;
        up = u2;
    }
    Mat4::from_cols((right * size).extend(0.0), (up * size).extend(0.0), (dir * size).extend(0.0), pos.extend(1.0))
}

impl Game {
    fn preview_outfit(&self) -> Outfit {
        let mut outfit = self.wardrobe.equipped();
        let offer = &shops::CLOTHES_CATALOG[self.shop_sel];
        if self.wardrobe.owns(offer.item) {
            match offer.style.slot() {
                ClothingSlot::Top => outfit.top = offer.item,
                ClothingSlot::Bottom => outfit.bottom = offer.item,
                ClothingSlot::Hat => outfit.hat = offer.item,
                ClothingSlot::Skin => outfit.skin = offer.item,
            }
        }
        outfit
    }

    fn build_preview(&self, aspect: f32, atmo: Atmosphere) -> DrawData {
        let center_x = -0.78 * (aspect / 1.7778);
        let cam = Camera {
            eye: Vec3::new(center_x, 1.38, 3.45),
            target: Vec3::new(center_x, 0.98, 0.0),
            fov_y: 0.67,
            aspect,
            near: 0.05,
            far: 30.0,
        };
        let mut studio = atmo;
        studio.sun_dir = Vec3::new(-0.35, 0.7, 0.62).normalize();
        studio.sun_col = Vec3::new(0.72, 0.84, 1.0);
        studio.sun_intensity = 1.15;
        studio.amb_col = Vec3::new(0.22, 0.32, 0.52);
        studio.amb_intensity = 0.62;
        studio.fog_col = Vec3::new(0.012, 0.022, 0.04);
        studio.fog_density = 0.006;
        let mut draw = DrawData::new(cam, studio);
        let platform = Mat4::from_translation(Vec3::new(0.0, 0.008, 0.0))
            * Mat4::from_scale(Vec3::new(1.55, 1.0, 1.55));
        draw.push_decal(self.fx.flat_white, vec![Instance::decal(platform, [0.055, 0.08, 0.12, 1.0])]);
        let mut characters = CharacterBatch::default();
        characters.push(CharacterPose {
            pos: Vec3::new(0.0, 0.02, 0.0),
            yaw: self.preview_yaw,
            velocity: Vec3::ZERO,
            gait_phase: 0.0,
            idle_time: self.time,
            airborne: None,
            action: CharacterAction::None,
            death_time: None,
        }, outfit_appearance(self.preview_outfit()));
        characters.draw(&self.pm, &mut draw);
        draw
    }

    fn build_interior_draw(&self, aspect: f32, mut atmo: Atmosphere) -> DrawData {
        atmo.sun_dir = Vec3::new(-0.3, 0.8, 0.5).normalize();
        atmo.sun_intensity = 0.55;
        atmo.amb_col = Vec3::new(0.48, 0.43, 0.36);
        atmo.amb_intensity = 0.7;
        atmo.fog_density = 0.0;
        let cam = Camera { eye: self.cam.eye, target: self.cam.target, fov_y: 68.0 * PI / 180.0, aspect, near: 0.05, far: 60.0 };
        let mut draw = DrawData::new(cam, atmo);
        let Some(interior) = &self.interior else { return draw };
        interior.draw(&mut draw);
        if (interior.secret_available && !interior.secret_collected) || (interior.is_horror_house() && !interior.reward_claimed) {
            let secret = interior.template.secret + Vec3::Y * 0.55;
            let rotation = Mat4::from_translation(secret) * Mat4::from_rotation_y(self.time * 1.8) * Mat4::from_scale(Vec3::splat(0.8));
            let color = if interior.is_horror_house() { [2.0, 1.25, 0.2, 1.0] } else { [0.35, 1.8, 0.75, 1.0] };
            draw.push_opaque(self.micro_box, vec![Instance::unlit(rotation, color)]);
            draw.push_add(self.fx.bill, vec![Instance::unlit(billboard(self.cam.eye, secret, 1.0, 0.0) * Mat4::from_scale(Vec3::new(1.8, 1.8, 1.8)), color)]);
        }
        let mut characters = CharacterBatch::default();
        for npc in &interior.npcs {
            characters.push(CharacterPose {
                pos: npc.pos, yaw: npc.yaw, velocity: Vec3::ZERO, gait_phase: 0.0,
                idle_time: self.time + npc.pos.x, airborne: None, action: CharacterAction::None,
                death_time: npc.dead.then_some(npc.death_time),
            }, npc.appearance);
            if !npc.dead {
                let shadow = Mat4::from_translation(npc.pos + Vec3::Y * 0.015) * Mat4::from_scale(Vec3::new(1.0, 1.0, 0.65));
                draw.push_decal(self.fx.flat_white, vec![Instance::decal(shadow, [0.0, 0.0, 0.0, 0.5])]);
            }
        }
        characters.draw(&self.pm, &mut draw);
        draw
    }

    pub fn build_draw(&mut self, aspect: f32) -> DrawData {
        let hour = self.minutes / 60.0;
        let day = smoothstep(5.6, 7.6, hour) * (1.0 - smoothstep(17.4, 19.6, hour));
        let dusk = ((1.0 - ((hour - 18.4).abs() / 1.6).min(1.0)).max(0.0)
            + (1.0 - ((hour - 6.4).abs() / 1.6).min(1.0)).max(0.0))
            * day.max(0.15);
        let ang = ((hour - 6.0) / 12.0).clamp(0.0, 1.0) * PI;
        let sun_dir = Vec3::new(ang.cos() * 0.72, ang.sin().max(0.05), -0.62).normalize();
        let sun_col = Vec3::new(1.0, 0.74, 0.47).lerp(Vec3::new(0.32, 0.42, 0.78), 1.0 - day);
        let sun_int = 0.16 + 1.12 * day + dusk * 0.22;
        let amb_col = Vec3::new(0.46, 0.48, 0.58).lerp(Vec3::new(0.11, 0.14, 0.25), 1.0 - day);
        let amb_int = 0.34 + 0.56 * day;
        let mut fog_col = Vec3::new(0.80, 0.63, 0.52).lerp(Vec3::new(0.045, 0.06, 0.11), 1.0 - day);
        let mut fog_density = 0.0023 + 0.0017 * (1.0 - day);
        let mut sun_int_m = sun_int;
        let mut amb_int_m = amb_int;
        match self.weather {
            1 => {
                sun_int_m *= 0.55;
                amb_int_m *= 1.05;
                fog_density *= 1.5;
                fog_col = fog_col.lerp(Vec3::new(0.48, 0.51, 0.56), 0.4);
            }
            2 => {
                sun_int_m *= 0.28;
                amb_int_m *= 0.8;
                fog_density *= 2.1;
                fog_col = fog_col.lerp(Vec3::new(0.30, 0.33, 0.38), 0.55);
            }
            3 => {
                sun_int_m *= 0.5;
                fog_density *= 4.0;
                fog_col = fog_col.lerp(Vec3::new(0.62, 0.64, 0.66), 0.7);
            }
            _ => {}
        }
        let atmo = Atmosphere {
            sun_dir,
            sun_col,
            sun_intensity: sun_int_m,
            amb_col,
            amb_intensity: amb_int_m,
            fog_col,
            fog_density: fog_density.min(0.02),
        };
        if matches!(self.mode, Mode::Shop(ShopKind::Clothes)) {
            return self.build_preview(aspect, atmo);
        }
        if self.interior.is_some() {
            return self.build_interior_draw(aspect, atmo);
        }
        let cam = Camera {
            eye: self.cam.eye,
            target: self.cam.target,
            fov_y: (self.cam.fov * PI / 180.0).clamp(0.6, 1.6),
            aspect,
            near: 0.2,
            far: 950.0,
        };
        let mut draw = DrawData::new(cam, atmo);
        let eye = self.cam.eye;
        let night = 1.0 - day;

        for &(mesh, flag) in &self.world.identity_items {
            let tint = if flag == 1 { [1.0, 0.94, 0.84, 1.0] } else { [1.0, 1.0, 1.0, 1.0] };
            draw.push_opaque(mesh, vec![Instance::new(Mat4::IDENTITY, tint)]);
        }

        let np = self.cm.body.len();
        let mut body_i: Vec<Vec<Instance>> = (0..np).map(|_| Vec::new()).collect();
        let mut trim_i: Vec<Vec<Instance>> = (0..np).map(|_| Vec::new()).collect();
        let mut front_i: Vec<Vec<Instance>> = (0..np).map(|_| Vec::new()).collect();
        let mut rear_i: Vec<Vec<Instance>> = (0..np).map(|_| Vec::new()).collect();
        let mut wheel_i: Vec<Vec<Instance>> = (0..np).map(|_| Vec::new()).collect();
        let mut door_i: Vec<Vec<Instance>> = (0..np).map(|_| Vec::new()).collect();
        let mut bar_i: Vec<Instance> = Vec::new();
        let mut siren_add: Vec<Instance> = Vec::new();
        let mut shadows: Vec<Instance> = Vec::new();
        let head = 0.35 + night * 1.1;

        for (car_index, car) in self.cars.iter().enumerate() {
            if !car.alive {
                continue;
            }
            let k = car.kind.min(np - 1);
            let base = car.render_transform();
            let mut tint = car.color;
            if car.hit_flash > 0.0 {
                tint = mix4(tint, [1.6, 1.6, 1.6, 1.0], (car.hit_flash / 0.25).clamp(0.0, 1.0) * 0.75);
            }
            if car.wrecked {
                tint = [tint[0] * 0.3 + 0.02, tint[1] * 0.3 + 0.02, tint[2] * 0.3 + 0.02, 1.0];
            }
            body_i[k].push(Instance::new(base, tint));
            trim_i[k].push(Instance::new(base, [1.0, 1.0, 1.0, 1.0]));
            wheel_i[k].push(Instance::new(base, [1.0, 1.0, 1.0, 1.0]));
            for side in DoorSide::ALL {
                door_i[k].push(Instance::new(car.door_transform(side), car.door_tint()));
            }
            let front_e = if car.wrecked || (self.player.car == Some(car_index) && !self.headlights) { 0.0 } else { head };
            let rear_e = if car.wrecked {
                0.0
            } else if car.brake {
                1.3
            } else {
                0.4 + night * 0.5
            };
            front_i[k].push(Instance::new(base, [1.0, 1.0, 1.0, 1.0]).emissive(front_e));
            rear_i[k].push(Instance::new(base, [1.0, 1.0, 1.0, 1.0]).emissive(rear_e));
            if (car.driver == Driver::Cop || (self.player.car == Some(car_index) && self.manual_siren)) && !car.wrecked {
                if car.driver == Driver::Cop { bar_i.push(Instance::new(base, [1.0, 1.0, 1.0, 1.0]).emissive(1.6)); }
                let phase = car.siren.sin();
                let on_red = [2.2, 0.15, 0.12, 1.0];
                let on_blue = [0.15, 0.3, 2.4, 1.0];
                let off = [0.04, 0.04, 0.06, 1.0];
                let (cr, cb) = if phase > 0.0 { (on_red, off) } else { (off, on_blue) };
                let roof = base * Mat4::from_translation(Vec3::new(0.0, 1.62, 0.0));
                for (lx, cc) in [(-0.28f32, cr), (0.28f32, cb)] {
                    let m = roof
                        * Mat4::from_translation(Vec3::new(lx, 0.0, -0.15))
                        * Mat4::from_scale(Vec3::new(0.8, 0.6, 1.0));
                    siren_add.push(Instance::unlit(m, cc));
                }
            }
            let s = car.spec();
            let sm = Mat4::from_translation(car.pos + Vec3::Y * 0.035)
                * Mat4::from_rotation_y(car.yaw)
                * Mat4::from_scale(Vec3::new(s.width * 1.55, 1.0, s.len * 1.18));
            shadows.push(Instance::decal(sm, [1.0, 1.0, 1.0, 0.85]));
        }
        for k in 0..np {
            draw.push_opaque(self.cm.body[k], std::mem::take(&mut body_i[k]));
            draw.push_opaque(self.cm.trim[k], std::mem::take(&mut trim_i[k]));
            draw.push_opaque(self.cm.front[k], std::mem::take(&mut front_i[k]));
            draw.push_opaque(self.cm.rear[k], std::mem::take(&mut rear_i[k]));
            draw.push_opaque(self.cm.wheels[k], std::mem::take(&mut wheel_i[k]));
            draw.push_opaque(self.cm.doors[k], std::mem::take(&mut door_i[k]));
        }
        draw.push_opaque(self.cm.bar, bar_i);
        draw.push_add(self.cm.quad, siren_add);

        let mut characters = CharacterBatch::default();
        if self.player.car.is_none() {
            let ground = self.world.ground_height(self.player.pos.x, self.player.pos.z);
            let action = if let Some(entry) = self.vehicle_entry.as_ref() {
                if entry.exiting { CharacterAction::ExitVehicle { progress: entry.time } }
                else { CharacterAction::EnterVehicle { progress: entry.time } }
            } else if self.player.swimming {
                CharacterAction::Swim { phase: self.player.gait_phase }
            } else if self.player.melee_t >= 0.0 {
                CharacterAction::Melee { progress: self.player.melee_t }
            } else if self.player.weapon > 0 && (self.player.aiming || self.player.fire_cd > 0.0) {
                CharacterAction::Aim {
                    direction: (self.cam.target - self.cam.eye).normalize_or_zero(),
                    weight: if self.player.aiming { 1.0 } else { 0.72 },
                    recoil: self.player.recoil.min(1.0),
                }
            } else {
                CharacterAction::None
            };
            characters.push(CharacterPose {
                pos: self.player.pos, yaw: self.player.yaw, velocity: self.player.vel,
                gait_phase: self.player.gait_phase, idle_time: self.player.anim,
                airborne: (!self.player.on_ground).then_some(peds::Airborne {
                    height: (self.player.pos.y - ground).max(0.0), vertical_speed: self.player.vy,
                }),
                action, death_time: self.player.dead.then_some(self.player.dead_t),
            }, outfit_appearance(self.wardrobe.equipped()));
        }
        for o in &self.police.officers {
            characters.push(CharacterPose {
                pos: o.pos, yaw: o.yaw, velocity: o.vel, gait_phase: o.gait_phase,
                idle_time: o.anim, airborne: None,
                action: if !o.dead && o.fire_cd < 0.18 {
                    CharacterAction::Aim { direction: (self.player.pos + Vec3::Y * 1.3 - o.pos).normalize_or_zero(), weight: 1.0, recoil: 0.0 }
                } else { CharacterAction::None },
                death_time: o.dead.then_some(o.dead_t),
            }, Appearance { top: [0.055, 0.085, 0.18, 1.0], bottom: [0.035, 0.045, 0.09, 1.0], skin: [0.66, 0.43, 0.30, 1.0], hat: Some([0.035, 0.05, 0.11, 1.0]), top_style: TOP_TEE, bottom_style: 0, ..Appearance::default() });
        }
        if let Some(pos) = self.jobs.passenger_pickup() {
            characters.push(CharacterPose { pos, yaw: PI, velocity: Vec3::ZERO, gait_phase: 0.0, idle_time: self.time, airborne: None, action: CharacterAction::None, death_time: None }, Appearance::default());
        }
        if let Some(pos) = self.jobs.patient_pickup() {
            characters.push(CharacterPose { pos, yaw: 0.0, velocity: Vec3::ZERO, gait_phase: 0.0, idle_time: self.time, airborne: None, action: CharacterAction::None, death_time: None }, Appearance { top: [0.55, 0.2, 0.18, 1.0], bottom: [0.16, 0.18, 0.22, 1.0], skin: [0.78, 0.62, 0.52, 1.0], ..Appearance::default() });
        }
        characters.draw(&self.pm, &mut draw);
        peds::build(&self.peds, &self.pm, &mut draw, eye);

        // pickups
        let mut cat_i: Vec<Instance> = Vec::new();
        let mut dog_i: Vec<Instance> = Vec::new();
        let mut micro_i: Vec<Instance> = Vec::new();
        let mut glow_i: Vec<Instance> = Vec::new();
        for p in &self.pickups {
            if p.cd > 0.0 {
                continue;
            }
            let bob = 1.0 + (self.time * 2.0 + p.phase).sin() * 0.13;
            match p.kind {
                0 => cat_i.push(Instance::new(billboard(eye, p.pos + Vec3::Y * bob, 1.0, 0.0), [1.0, 1.0, 1.0, 1.0]).alpha_test()),
                1 => dog_i.push(Instance::new(billboard(eye, p.pos + Vec3::Y * (bob + 0.2), 1.0, 0.0), [1.0, 1.0, 1.0, 1.0]).alpha_test()),
                _ => micro_i.push(Instance::new(
                    Mat4::from_translation(p.pos + Vec3::Y * (0.55 + bob * 0.15))
                        * Mat4::from_rotation_y(self.time * 1.7 + p.phase)
                        * Mat4::from_scale(Vec3::splat(0.85)),
                    [1.0, 1.0, 1.0, 1.0],
                )),
            }
            let tint = match p.kind {
                0 => [1.1, 0.35, 0.3, 0.8],
                1 => [0.4, 0.6, 1.2, 0.8],
                _ => [1.5, 1.1, 0.5, 0.8],
            };
            glow_i.push(Instance::decal(
                Mat4::from_translation(p.pos + Vec3::Y * 0.05) * Mat4::from_scale(Vec3::splat(2.6)),
                tint,
            ));
        }
        draw.push_opaque(self.pickup_meshes[0], cat_i);
        draw.push_opaque(self.pickup_meshes[1], dog_i);
        draw.push_opaque(self.micro_box, micro_i);
        draw.push_add(self.glow_flat, glow_i);

        // grenades
        let mut gren_i: Vec<Instance> = Vec::new();
        for g in &self.grenades {
            gren_i.push(Instance::new(
                Mat4::from_translation(g.pos) * Mat4::from_rotation_y(g.spin) * Mat4::from_rotation_x(g.spin * 0.7) * Mat4::from_scale(Vec3::splat(0.8)),
                [1.0, 1.0, 1.0, 1.0],
            ));
        }
        draw.push_opaque(self.micro_box, gren_i);

        // bullet tracers
        let mut tracers: Vec<Instance> = Vec::new();
        for b in &self.bullets {
            let m = billboard(eye, b.pos, 1.0, 0.0);
            let m = m * Mat4::from_scale(Vec3::new(0.09, 0.55, 0.09));
            tracers.push(Instance::unlit(m, [2.2, 1.7, 0.8, 1.0]));
        }
        for rocket in &self.rockets {
            let m = billboard(eye, rocket.pos, 1.0, 0.0) * Mat4::from_scale(Vec3::new(0.16, 1.1, 0.16));
            tracers.push(Instance::unlit(m, [2.4, 1.2, 0.25, 1.0]));
        }
        draw.push_add(self.fx.bill, tracers);

        // street lamp pools at night
        if night > 0.15 {
            let mut pools: Vec<Instance> = Vec::new();
            let mut heads: Vec<Instance> = Vec::new();
            for l in &self.world.lamps {
                if l.distance(eye) > 165.0 {
                    continue;
                }
                pools.push(Instance::decal(
                    Mat4::from_translation(*l + Vec3::Y * 0.06) * Mat4::from_scale(Vec3::new(11.0, 1.0, 11.0)),
                    [1.15 * night, 0.9 * night, 0.55 * night, 0.5 * night],
                ));
                heads.push(Instance::unlit(
                    billboard(eye, *l + Vec3::Y * 5.6, 1.0, 0.0) * Mat4::from_scale(Vec3::new(1.6, 1.6, 1.6)),
                    [1.9 * night, 1.5 * night, 0.95 * night, 1.0],
                ));
            }
            draw.push_add(self.glow_flat, pools);
            draw.push_add(self.fx.bill, heads);
        }

        let mut beacon_bills: Vec<Instance> = Vec::new();
        let mut beacon_glows: Vec<Instance> = Vec::new();
        let mut beacon = |pos: Vec3, color: [f32; 4], size: f32| {
            let pulse = 0.82 + (self.time * 3.0).sin() * 0.18;
            beacon_bills.push(Instance::unlit(
                billboard(eye, pos + Vec3::Y * (2.3 + pulse * 0.45), 1.0, self.time * 0.5) * Mat4::from_scale(Vec3::new(size, size, 1.0)),
                [color[0] * pulse, color[1] * pulse, color[2] * pulse, color[3]],
            ));
            beacon_glows.push(Instance::decal(
                Mat4::from_translation(pos + Vec3::Y * 0.06) * Mat4::from_scale(Vec3::splat(size * 2.3)),
                [color[0], color[1], color[2], 0.32],
            ));
        };
        for (kind, pos) in shops::sites(&self.world) {
            beacon(pos, if kind == ShopKind::Weapons { [1.0, 0.48, 0.12, 1.0] } else { [0.95, 0.25, 0.65, 1.0] }, 0.7);
        }
        for kind in JobKind::ALL {
            let color = match kind {
                JobKind::Taxi => [0.45, 0.9, 0.2, 1.0],
                JobKind::Courier => [0.3, 0.55, 1.0, 1.0],
                JobKind::Transfer => [0.7, 0.4, 1.0, 1.0],
                JobKind::Police => [0.25, 0.5, 1.0, 1.0],
                JobKind::Paramedic => [0.3, 0.95, 0.62, 1.0],
            };
            beacon(self.jobs.site(kind), color, 0.62);
        }
        if let Some(pos) = self.jobs.active_destination() { beacon(pos, [1.0, 0.8, 0.18, 1.0], 1.0); }
        if let Some(mut pos) = self.map.waypoint() {
            pos.y = self.world.ground_height(pos.x, pos.z);
            beacon(pos, [0.15, 0.95, 0.85, 1.0], 0.8);
        }
        draw.push_add(self.fx.bill, beacon_bills);
        draw.push_add(self.glow_flat, beacon_glows);

        draw.push_decal(self.fx.flat_shadow, shadows);
        police::draw_air(&self.police.air, &self.air_meshes, &mut draw, self.time, night);
        self.fx.build(&mut draw, eye);
        draw
    }
}

const GOLD: [f32; 3] = [0.95, 0.76, 0.32];

fn col3(c: [f32; 3], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

impl Game {
    fn hover(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.pointer.x >= x && self.pointer.x <= x + w && self.pointer.y >= y && self.pointer.y <= y + h
    }

    fn button(&mut self, ui: &mut UiRenderer, x: f32, y: f32, w: f32, h: f32, label: &str, sel: bool, screen: u8, idx: usize) {
        let hov = self.hover(x, y, w, h);
        ui_menu::draw_button(ui, [x, y, w, h], label, sel, hov);
        self.hits.push(Hit { screen, idx, rect: [x, y, w, h] });
    }

    fn map_markers(&self) -> Vec<Marker> {
        let mut markers = Vec::with_capacity(32);
        for &i in &self.cop_ids {
            if let Some(car) = self.cars.get(i).filter(|car| car.alive) {
                markers.push(Marker { pos: car.pos, kind: MarkerKind::Police });
            }
        }
        for officer in self.police.officers.iter().filter(|o| !o.dead) {
            markers.push(Marker { pos: officer.pos, kind: MarkerKind::Police });
        }
        for place in &self.places.places {
            let pos = if place.building.is_some() { Vec3::new(place.door.x, 0.12, place.door.y) } else { Vec3::new(place.pos.x, 0.12, place.pos.y) };
            let collected = self.collected_secrets.get(&place.id).copied().unwrap_or(false);
            if place.kind != PlaceKind::Secret {
                let kind = match place.kind {
                    PlaceKind::WeaponShop => Some(MarkerKind::Weapons),
                    PlaceKind::ClothingShop => Some(MarkerKind::Clothes),
                    PlaceKind::GroceryShop => Some(MarkerKind::Grocery),
                    PlaceKind::BusStop => Some(MarkerKind::BusStop),
                    PlaceKind::Pool => Some(MarkerKind::Pool),
                    PlaceKind::Amusement => Some(MarkerKind::Amusement),
                    PlaceKind::Gang => Some(MarkerKind::Gang),
                    PlaceKind::Abandoned => Some(MarkerKind::Abandoned),
                    PlaceKind::Hospital | PlaceKind::PoliceStation => Some(MarkerKind::Police),
                    PlaceKind::Garage => Some(MarkerKind::Transfer),
                    PlaceKind::Restaurant => Some(MarkerKind::Restaurant),
                    PlaceKind::CarDealership => Some(MarkerKind::CarDealership),
                    PlaceKind::NuclearSite => Some(MarkerKind::NuclearSite),
                    PlaceKind::HorrorHouse => Some(MarkerKind::HorrorHouse),
                    PlaceKind::House | PlaceKind::Apartment | PlaceKind::Secret => None,
                };
                if let Some(kind) = kind { markers.push(Marker { pos, kind }); }
            }
            if place.has_secret() && !collected {
                markers.push(Marker { pos, kind: MarkerKind::Secret });
            }
        }
        for kind in JobKind::ALL {
            markers.push(Marker { pos: self.jobs.site(kind), kind: match kind {
                JobKind::Taxi => MarkerKind::Taxi, JobKind::Courier => MarkerKind::Courier, JobKind::Transfer => MarkerKind::Transfer,
                JobKind::Police => MarkerKind::Police, JobKind::Paramedic => MarkerKind::Paramedic,
            } });
        }
        if let Some(pos) = self.jobs.active_destination() {
            markers.push(Marker { pos, kind: MarkerKind::Destination });
        }
        markers
    }

    fn minimap(&self, ui: &mut UiRenderer) {
        let markers = self.map_markers();
        let heading = self.player.car.and_then(|i| self.cars.get(i)).map_or(self.cam_yaw, |car| car.yaw);
        self.map.draw_mini(ui, self.player.pos, self.player.yaw, heading, &markers);
    }

    pub fn draw_ui(&mut self, ui: &mut UiRenderer) {
        self.hits.clear();
        let w = ui::LOGICAL_W;
        let h = ui::LOGICAL_H;
        match self.mode {
            Mode::Menu => self.menu(ui, w, h),
            Mode::Wanted => {
                if self.overlay_from != Mode::Menu {
                    self.hud(ui, w, h);
                }
                self.poster(ui, w, h);
            }
            Mode::Intro => self.intro(ui, w, h),
            Mode::Play => self.hud(ui, w, h),
            Mode::Pause => {
                self.hud(ui, w, h);
                self.pause(ui, w, h);
            }
            Mode::Settings => {
                if self.overlay_from != Mode::Menu {
                    self.hud(ui, w, h);
                }
                self.settings_ui(ui, w, h);
            }
            Mode::Controls => {
                if self.overlay_from != Mode::Menu {
                    self.hud(ui, w, h);
                }
                self.controls(ui, w, h);
            }
            Mode::Dead => self.dead_ui(ui, w, h),
            Mode::Map => {
                let markers = self.map_markers();
                let heading = self.player.car.and_then(|i| self.cars.get(i)).map_or(self.cam_yaw, |car| car.yaw);
                self.map.draw_full(ui, self.player.pos, heading, &markers);
                for (i, (kind, label)) in MAP_DESTINATIONS.into_iter().enumerate() {
                    if let Some(place) = self.places.nearest(Vec2::new(self.player.pos.x, self.player.pos.z), |candidate| candidate == kind) {
                        self.button(ui, 452.0 + i as f32 * 160.0, 690.0, 150.0, 28.0, label, self.map.route_place() == Some(place.id), 10, i);
                    }
                }
                let map_key = short_key(&self.settings.bindings.label(Action::Map));
                ui.text(FONT_UI, 28.0, 694.0, 12.0, [0.41, 0.54, 0.68, 0.8], Align::Left, &format!("{map_key} / TAB / ESC — закрыть"));
            }
            Mode::Shop(kind) => self.shop_ui(ui, kind),
            Mode::Slots => self.slots_ui(ui, w, h),
            Mode::ConfirmSlot => self.confirm_slot_ui(ui, w, h),
            Mode::Character => self.character_ui(ui, w, h),
            Mode::Cheats => self.cheats_ui(ui, w, h),
        }
        if self.mode_t < 0.32 {
            ui_menu::draw_transition(ui, 1.0 - self.mode_t / 0.32);
        }
    }

    fn menu(&mut self, ui: &mut UiRenderer, w: f32, h: f32) {
        ui_menu::draw_title(ui, self.city, self.menu_time);
        let labels = ["НОВАЯ ИГРА", "ПРОДОЛЖИТЬ", "НАСТРОЙКИ", "УПРАВЛЕНИЕ", "КАРТА ГОРОДА", "ПЕРСОНАЖ", "ЧИТ-КОДЫ", "ВЫХОД"];
        for i in 0..MENU_ITEMS {
            let [x, y, bw, bh] = ui_menu::title_button_rect(i);
            self.button(ui, x, y, bw, bh, labels[i], self.menu_sel == i, 0, i);
        }
        ui.text(FONT_UI, 72.0, 672.0, 13.0, [0.65, 0.75, 0.86, 0.55], Align::Left, "W/S — выбор    ENTER — подтвердить");
        ui.text(FONT_UI, 72.0, 696.0, 12.0, [0.41, 0.54, 0.68, 0.65], Align::Left, &format!("FGA {} · город #{}", VERSION, self.day + 1));
        ui.text(FONT_UI, w - 24.0, h - 24.0, 12.0, [0.65, 0.75, 0.86, 0.45], Align::Right, "Rust / wgpu · процедурный город");
        ui.text(FONT_UI, w * 0.5, h - 13.0, 9.0, [0.72, 0.78, 0.86, 0.42], Align::Center, "Создатель не поддерживает всё, что происходит в игре. Всё это вымысел.");

        let [cx, cy, cw, _] = ui_menu::TITLE_DOSSIER_RECT;
        ui.text(FONT_BOLD, cx + 28.0, cy + 24.0, 13.0, [0.20, 0.94, 0.85, 1.0], Align::Left, "FGA / ЛИЧНОЕ ДЕЛО");
        ui.text(FONT_UI, cx + cw - 28.0, cy + 24.0, 12.0, [0.41, 0.54, 0.68, 1.0], Align::Right, "СЕКТОР 07");
        let fs = 268.0;
        let fx = cx + (cw - fs) * 0.5;
        let fy = cy + 76.0;
        ui.rect(fx - 7.0, fy - 7.0, fs + 14.0, fs + 14.0, [0.02, 0.04, 0.08, 0.9]);
        ui.rect_outline(fx - 7.0, fy - 7.0, fs + 14.0, fs + 14.0, 1.0, [0.086, 0.18, 0.27, 1.0]);
        ui.sprite(ui.face, fx, fy, fs, fs, self.face_uv, [0.92, 0.96, 1.0, 1.0]);
        ui.text(FONT_BOLD, cx + cw * 0.5, fy + fs + 24.0, 27.0, [0.88, 0.94, 1.0, 1.0], Align::Center, &self.player_name);
        ui.text(FONT_UI, cx + cw * 0.5, fy + fs + 66.0, 14.0, [0.41, 0.54, 0.68, 1.0], Align::Center, "водитель · наёмник · гражданин");
        for i in 0..5 {
            ui.star_outline(cx + cw * 0.5 + (i as f32 - 2.0) * 34.0, fy + fs + 112.0, 13.0, 1.4, [0.22, 0.92, 0.83, 0.55]);
        }
        ui.text(FONT_BOLD, cx + 28.0, cy + 506.0, 14.0, [0.41, 0.54, 0.68, 1.0], Align::Left, "БАЛАНС");
        ui.text(FONT_BOLD, cx + cw - 28.0, cy + 496.0, 30.0, [0.55, 0.95, 0.5, 1.0], Align::Right, &format!("$ {}", money(self.player.money)));
        let save_label = self.current_slot.map(|slot| format!("СЛОТ {:02} · СОХРАНЕНИЕ", slot)).unwrap_or_else(|| "ВЫБЕРИТЕ СЛОТ ДЛЯ ИГРЫ".to_owned());
        ui.text(FONT_UI, cx + 28.0, cy + 540.0, 12.0, if self.has_profile { [0.20, 0.94, 0.85, 0.8] } else { [0.41, 0.54, 0.68, 0.8] }, Align::Left, &save_label);
    }

    fn world_labels(&self, ui: &mut UiRenderer, w: f32, h: f32) {
        let cam = Camera {
            eye: self.cam.eye,
            target: self.cam.target,
            fov_y: (self.cam.fov * PI / 180.0).clamp(0.6, 1.6),
            aspect: w / h,
            near: 0.2,
            far: 950.0,
        };
        let vp = cam.view_proj();
        for place in &self.places.places {
            let color = match place.kind {
                PlaceKind::WeaponShop => [0.95, 0.35, 0.28],
                PlaceKind::ClothingShop => [0.88, 0.38, 0.82],
                PlaceKind::GroceryShop => [0.48, 0.88, 0.48],
                PlaceKind::Hospital => [0.86, 0.92, 1.0],
                PlaceKind::PoliceStation => [0.32, 0.58, 1.0],
                PlaceKind::Garage => [0.95, 0.70, 0.28],
                PlaceKind::Restaurant => [1.0, 0.66, 0.24],
                PlaceKind::CarDealership => [0.28, 0.68, 1.0],
                PlaceKind::NuclearSite => [0.76, 1.0, 0.28],
                PlaceKind::Pool => [0.25, 0.78, 1.0],
                PlaceKind::Amusement => [1.0, 0.45, 0.72],
                PlaceKind::Gang => [1.0, 0.16, 0.12],
                PlaceKind::Abandoned | PlaceKind::Secret => [0.90, 0.76, 0.34],
                PlaceKind::HorrorHouse => [0.68, 0.24, 0.92],
                _ => continue,
            };
            if matches!(place.kind, PlaceKind::Secret) && self.collected_secrets.get(&place.id).copied().unwrap_or(false) {
                continue;
            }
            let restaurant = place.kind == PlaceKind::Restaurant;
            let anchor = Vec3::new(place.door.x, if restaurant { 7.5 } else { 2.4 }, place.door.y);
            let distance = anchor.distance(self.cam.eye);
            let visible_distance = if restaurant { 180.0 } else { 62.0 };
            if distance > visible_distance || distance < 2.0 {
                continue;
            }
            let projected = vp.project_point3(anchor);
            if !projected.is_finite() || projected.z <= 0.0 || projected.z >= 1.0 {
                continue;
            }
            let x = (projected.x * 0.5 + 0.5) * w;
            let y = (0.5 - projected.y * 0.5) * h;
            if x < 30.0 || x > w - 30.0 || y < 30.0 || y > h - 70.0 {
                continue;
            }
            let alpha = ((visible_distance - distance) / if restaurant { 80.0 } else { 18.0 }).clamp(0.25, 0.95);
            let font_size = if restaurant { 16.0 } else { 13.0 };
            let width = ui.fonts[FONT_BOLD].measure(place.name, font_size) + 28.0;
            ui.rect(x - width * 0.5, y - 13.0, width, 26.0, [0.015, 0.025, 0.045, alpha * 0.82]);
            ui.rect(x - width * 0.5, y - 13.0, width, 2.0, col3(color, alpha));
            ui.text(FONT_BOLD, x, y - 6.0, font_size, col3(color, alpha), Align::Center, place.name);
        }
    }

    fn hud(&mut self, ui: &mut UiRenderer, w: f32, h: f32) {
        let (mx, my, ms) = (22.0, 20.0, 196.0);
        if self.interior.is_none() {
            self.minimap(ui);
            self.world_labels(ui, w, h);
            ui.text(FONT_BOLD, mx + ms * 0.5, my + ms + 34.0, 13.0, [0.72, 0.86, 1.0, 0.82], Align::Center, self.world.district_name(self.player.pos.xz()));
        }
        ui.text(FONT_UI, mx + ms * 0.5, my + ms + 12.0, 14.0, [1.0, 1.0, 1.0, 0.7], Align::Center, &format!("{} {} · {}", WEEKDAYS[self.day as usize % 7], self.clock_text(), WEATHER[self.weather.min(3)]));

        let wanted = self.player.wanted.stars();
        let searching = self.player.wanted.searching();
        let blink = (self.time * 4.5).sin() > -0.15;
        for i in 0..5 {
            let x = w - 48.0 - (4 - i) as f32 * 38.0;
            if i < wanted as usize && (!searching || blink) {
                let pulse = ((self.time * 5.0).sin() * 0.5 + 0.5) * 0.25 + 0.75;
                ui.star(x, 46.0, 16.0, col3([1.0, 0.85, 0.25], pulse));
            } else {
                ui.star_outline(x, 46.0, 16.0, 1.5, [1.0, 1.0, 1.0, 0.22]);
            }
        }
        if searching {
            ui.text(FONT_BOLD, w - 30.0, 70.0, 12.0, [1.0, 0.72, 0.25, if blink { 0.9 } else { 0.25 }], Align::Right, "ПОИСК");
        }
        ui.text(FONT_BOLD, w - 26.0, 16.0, 30.0, [1.0, 1.0, 1.0, 0.92], Align::Right, &self.clock_text());
        ui.text(FONT_UI, w - 26.0, 76.0, 13.0, [1.0, 1.0, 1.0, 0.82], Align::Right, &format!("FPS {}", self.fps.round() as i32));

        // bars
        let bx = 30.0;
        let by = h - 92.0;
        ui.rect(bx - 4.0, by - 4.0, 154.0, 10.0, [0.0, 0.0, 0.0, 0.5]);
        ui.rect(bx, by, 146.0 * (self.player.hp / 100.0).clamp(0.0, 1.0), 4.0, col3([0.85, 0.16, 0.12], 1.0));
        ui.rect(bx - 4.0, by + 8.0, 154.0, 9.0, [0.0, 0.0, 0.0, 0.5]);
        ui.rect(bx, by + 10.5, 146.0 * (self.player.armor / 100.0).clamp(0.0, 1.0), 3.5, col3([0.3, 0.55, 0.95], 1.0));
        ui.text(FONT_BOLD, bx, h - 58.0, 36.0, col3([0.55, 0.95, 0.5], 1.0), Align::Left, &format!("$ {}", money(self.player.money)));
        ui.text(FONT_UI, bx, h - 122.0, 11.0, [1.0, 0.72, 0.3, 0.9], Align::Left, &format!("ГОЛОД {}%", self.player.hunger as u32));
        if self.player.hunger < 35.0 && self.interior.is_none() {
            if let Some(place) = self.places.nearest(Vec2::new(self.player.pos.x, self.player.pos.z), |kind| kind == PlaceKind::Restaurant) {
                let target = place.access_point();
                let delta = target - self.player.pos.xz();
                let heading = self.player.car.and_then(|i| self.cars.get(i)).map_or(self.cam_yaw, |car| car.yaw);
                let turn = wrap_angle(delta.x.atan2(delta.y) - heading);
                let direction = if turn.abs() < PI * 0.25 { "ВПЕРЁД" } else if turn.abs() > PI * 0.75 { "ПОЗАДИ" } else if turn > 0.0 { "СПРАВА" } else { "СЛЕВА" };
                let map_key = short_key(&self.settings.bindings.label(Action::Map));
                ui.text(FONT_UI, bx, h - 138.0, 11.0, [1.0, 0.66, 0.24, 0.95], Align::Left, &format!("РЕСТОРАН · {} м · {} · {} — карта", delta.length().round() as i32, direction, map_key));
            }
        }
        if self.player.swimming {
            ui.text(FONT_UI, bx, h - 106.0, 11.0, [0.35, 0.75, 1.0, 0.95], Align::Left, &format!("ВОЗДУХ {}%", self.player.breath as u32));
        }
        if self.earned_popup > 0.0 {
            let a = (self.earned_popup / 3.0).clamp(0.0, 1.0);
            ui.text(FONT_BOLD, bx + 160.0, h - 52.0, 20.0, col3([0.55, 0.95, 0.5], a), Align::Left, "+");
        }

        // weapon
        let wi = self.player.weapon;
        let wp = &WEAPONS[wi];
        let wx = w - 264.0;
        let wy = h - 92.0;
        ui.rect(wx, wy, 236.0, 64.0, [0.0, 0.0, 0.0, 0.42]);
        let ammo = if wi == 0 || self.cheats.infinite_ammo { "∞".to_string() } else { format!("{} / {}", self.player.magazine[wi], self.player.ammo[wi]) };
        ui.text(FONT_BOLD, wx + 232.0, wy + 26.0, 28.0, [1.0, 1.0, 1.0, 0.95], Align::Right, &ammo);
        ui.text(FONT_UI, wx + 232.0, wy + 4.0, 13.0, [1.0, 1.0, 1.0, 0.55], Align::Right, wp.name);
        if self.player.reload_cd > 0.0 {
            ui.text(FONT_BOLD, wx + 62.0, wy + 5.0, 12.0, [1.0, 0.78, 0.3, 0.95], Align::Left, "ПЕРЕЗАРЯДКА");
        }
        let gi = wi;
        let gx = wx + 16.0;
        let gy = wy + 18.0;
        let gcol = [0.92, 0.94, 0.98, 0.9];
        if gi == 0 {
            ui.circle(gx + 14.0, gy + 22.0, 9.0, gcol, 12);
            ui.rect(gx + 12.0, gy + 4.0, 6.0, 12.0, gcol);
        } else if gi == 1 {
            ui.rect(gx, gy + 12.0, 30.0, 8.0, gcol);
            ui.rect(gx + 22.0, gy, 8.0, 14.0, gcol);
            ui.rect(gx, gy + 20.0, 8.0, 12.0, gcol);
        } else {
            ui.rect(gx, gy + 10.0, 40.0, 9.0, gcol);
            ui.rect(gx + 30.0, gy + 17.0, 7.0, 14.0, gcol);
            ui.rect(gx + 6.0, gy + 19.0, 10.0, 14.0, gcol);
            ui.rect(gx + 20.0, gy + 19.0, 6.0, 9.0, gcol);
        }
        ui.text(FONT_UI, wx + 58.0, wy + 42.0, 12.0, [1.0, 1.0, 1.0, 0.4], Align::Left, &format!("{} ·  {}", if self.player.grenades > 0 { "G" } else { "-" }, self.player.grenades));
        for i in 0..WEAPONS.len() {
            let sx = wx + 128.0 + i as f32 * 21.0;
            let owned = self.player.owned[i];
            ui.rect(sx, wy + 46.0, 17.0, 14.0, if i == wi { col3([0.20, 0.94, 0.85], 0.9) } else if owned { [1.0, 1.0, 1.0, 0.24] } else { [0.0, 0.0, 0.0, 0.25] });
            ui.text(FONT_UI, sx + 8.5, wy + 47.0, 11.0, if owned { [0.0, 0.0, 0.0, 0.9] } else { [1.0, 1.0, 1.0, 0.25] }, Align::Center, &format!("{}", i + 1));
        }

        // active job tracker
        if let Some(info) = self.jobs.active_info() {
            let left = info.time_left.max(0.0);
            let ty = my + ms + 36.0;
            ui.rect(mx, ty, 286.0, 92.0, [0.0, 0.0, 0.0, 0.58]);
            ui.rect(mx, ty, 3.0, 92.0, col3([0.20, 0.94, 0.85], 0.9));
            ui.text(FONT_BOLD, mx + 14.0, ty + 8.0, 15.0, col3([0.20, 0.94, 0.85], 1.0), Align::Left, info.kind.title());
            ui.text(FONT_BOLD, mx + 270.0, ty + 8.0, 15.0, [1.0, 1.0, 1.0, 0.9], Align::Right, &format!("{} с", left as i32));
            ui.text(FONT_UI, mx + 14.0, ty + 32.0, 13.0, [1.0, 1.0, 1.0, 0.78], Align::Left, info.stage.instruction());
            let d = planar_distance(info.destination, self.player.pos);
            ui.text(FONT_UI, mx + 14.0, ty + 56.0, 12.0, [1.0, 1.0, 1.0, 0.5], Align::Left, &format!("{} м до точки", d as i32));
            ui.rect(mx + 14.0, ty + 78.0, 258.0 * (left / 120.0).clamp(0.0, 1.0), 3.0, col3([0.95, 0.5, 0.2], 0.9));
        }

        if let Some(destination) = self.bus_destination {
            let ty = my + ms + 36.0;
            ui.rect(mx, ty, 286.0, 58.0, [0.0, 0.0, 0.0, 0.58]);
            ui.rect(mx, ty, 3.0, 58.0, [1.0, 0.72, 0.3, 0.95]);
            ui.text(FONT_BOLD, mx + 14.0, ty + 8.0, 15.0, [1.0, 0.72, 0.3, 1.0], Align::Left, "АВТОБУС");
            ui.text(FONT_UI, mx + 14.0, ty + 32.0, 13.0, [1.0, 1.0, 1.0, 0.78], Align::Left, destination.name);
        }

        // crosshair
        if self.player.car.is_none() && !self.player.dead {
            let cx = w * 0.5;
            let cy = h * 0.5;
            if self.player.weapon > 0 {
                let a = 0.85;
                ui.rect(cx - 1.0, cy - 1.0, 2.0, 2.0, [1.0, 1.0, 1.0, a]);
                ui.rect(cx - 9.0, cy - 1.0, 5.0, 1.5, [1.0, 1.0, 1.0, a * 0.8]);
                ui.rect(cx + 4.0, cy - 1.0, 5.0, 1.5, [1.0, 1.0, 1.0, a * 0.8]);
                ui.rect(cx - 1.0, cy - 9.0, 1.5, 5.0, [1.0, 1.0, 1.0, a * 0.8]);
                ui.rect(cx - 1.0, cy + 4.0, 1.5, 5.0, [1.0, 1.0, 1.0, a * 0.8]);
            } else {
                ui.circle(cx, cy, 2.0, [1.0, 1.0, 1.0, 0.5], 8);
            }
        }

        // speedometer
        if let Some(ci) = self.player.car {
            let sp = self.cars[ci].speed_kmh();
            ui.text(FONT_BOLD, w - 30.0, h - 140.0, 40.0, [1.0, 1.0, 1.0, 0.9], Align::Right, &format!("{}", sp as i32));
            ui.text(FONT_UI, w - 30.0, h - 96.0, 13.0, [1.0, 1.0, 1.0, 0.5], Align::Right, "км/ч");
            let c = &self.cars[ci];
            let frac = c.health / c.max_health;
            ui.rect(w - 150.0, h - 66.0, 120.0, 5.0, [0.0, 0.0, 0.0, 0.5]);
            ui.rect(w - 150.0, h - 66.0, 120.0 * frac.clamp(0.0, 1.0), 5.0, if frac > 0.35 { col3([0.5, 0.8, 0.4], 0.95) } else { col3([0.9, 0.2, 0.15], 1.0) });
        }

        if self.player.car.is_some() {
            let radio = self.audio.as_ref().and_then(AudioMixer::now_playing)
                .map(|(station, track)| format!("{station} · {track}"))
                .unwrap_or_else(|| "РАДИО ВЫКЛЮЧЕНО".to_owned());
            let rw = ui.fonts[FONT_UI].measure(&radio, 13.0) + 28.0;
            ui.rect(w * 0.5 - rw * 0.5, h - 54.0, rw, 30.0, [0.0, 0.0, 0.0, 0.45]);
            ui.text(FONT_UI, w * 0.5, h - 46.0, 13.0, [0.65, 0.95, 0.90, 0.85], Align::Center, &radio);
        }

        // navigation arrow for a waypoint or active job
        if let Some(target) = self.map.waypoint().or_else(|| self.jobs.active_destination()) {
            let to = target - self.player.pos;
            let heading = self.player.car.and_then(|i| self.cars.get(i)).map_or(self.cam_yaw, |car| car.yaw);
            let ang = to.x.atan2(to.z) - heading;
            let ax = w * 0.5 + ang.sin() * 160.0;
            let ay = h - 170.0;
            let (s, c) = ang.sin_cos();
            let (dx, dy) = (s, -c);
            let (nx, ny) = (c, s);
            ui.tri(
                [ax + dx * 12.0, ay + dy * 12.0],
                [ax - dx * 8.0 + nx * 7.0, ay - dy * 8.0 + ny * 7.0],
                [ax - dx * 8.0 - nx * 7.0, ay - dy * 8.0 - ny * 7.0],
                col3(GOLD, 0.85),
            );
        }

        if let Some(prompt) = self.interior_prompt().or_else(|| self.world_prompt()) {
            let width = ui.fonts[FONT_BOLD].measure(&prompt, 18.0) + 40.0;
            ui.rect(w * 0.5 - width * 0.5, h - 116.0, width, 38.0, [0.02, 0.04, 0.06, 0.78]);
            ui.rect_outline(w * 0.5 - width * 0.5, h - 116.0, width, 38.0, 1.0, [0.2, 0.9, 0.8, 0.65]);
            ui.text(FONT_BOLD, w * 0.5, h - 106.0, 18.0, [1.0, 1.0, 1.0, 0.95], Align::Center, &prompt);
        }

        // toast
        if self.toast_t > 0.0 {
            let a = (self.toast_t / 1.2).min(1.0);
            let tw = ui.fonts[FONT_BOLD].measure(&self.toast, 20.0);
            let tx = w * 0.5;
            let ty = h - 170.0;
            ui.rect(tx - tw * 0.5 - 18.0, ty - 8.0, tw + 36.0, 38.0, [0.0, 0.0, 0.0, 0.55 * a]);
            ui.text(FONT_BOLD, tx, ty, 20.0, [1.0, 1.0, 1.0, a], Align::Center, &self.toast);
        }

        // damage flash + wanted border
        if self.flash > 0.0 {
            let a = self.flash * 0.32;
            for i in 0..6 {
                let t = i as f32 * 18.0;
                ui.rect_outline(t, t, w - t * 2.0, h - t * 2.0, 14.0, col3([0.7, 0.05, 0.02], a * (1.0 - i as f32 / 6.0)));
            }
        }
        if self.player.wanted.stars() > 0 {
            let a = ((self.time * 4.0).sin() * 0.5 + 0.5) * 0.12 + 0.06;
            for i in 0..4 {
                let t = i as f32 * 14.0;
                ui.rect_outline(t, t, w - t * 2.0, h - t * 2.0, 10.0, col3([0.85, 0.1, 0.08], a));
            }
        }
        if self.player.hp < 32.0 && !self.player.dead {
            let a = (1.0 - self.player.hp / 32.0) * 0.5 * (0.7 + (self.time * 3.0).sin() * 0.3);
            for i in 0..7 {
                let t = i as f32 * 16.0;
                ui.rect_outline(t, t, w - t * 2.0, h - t * 2.0, 16.0, col3([0.5, 0.0, 0.0], a * (1.0 - i as f32 / 7.0) * 0.6));
            }
        }
        ui.text(FONT_UI, w * 0.5, h - 13.0, 9.0, [0.72, 0.78, 0.86, 0.48], Align::Center, "Создатель не поддерживает всё, что происходит в игре. Всё это вымысел.");
    }

    fn clock_text(&self) -> String {
        let hh = (self.minutes / 60.0) as u32 % 24;
        let mm = (self.minutes % 60.0) as u32;
        format!("{:02}:{:02}", hh, mm)
    }

    fn intro(&mut self, ui: &mut UiRenderer, _w: f32, _h: f32) {
        ui_menu::draw_loading(ui, self.intro_t, Some(self.intro_t / 2.8));
        if self.intro_t > 1.8 {
            let a = ((self.intro_t - 1.8) / 0.5).clamp(0.0, 1.0);
            ui.text(FONT_BOLD, 640.0, 396.0, 18.0, [0.88, 0.94, 1.0, a * 0.8], Align::Center, self.city);
        }
    }

    fn pause(&mut self, ui: &mut UiRenderer, _w: f32, _h: f32) {
        ui_menu::draw_overlay(ui);
        let (px, py, pw, ph) = (96.0, 48.0, 1088.0, 624.0);
        ui_menu::draw_panel(ui, [px, py, pw, ph]);
        ui_menu::draw_header(ui, [px, py, pw, ph], "FGA / ИГРОВОЙ СЕАНС", "ПАУЗА");
        let markers = self.map_markers();
        let heading = self.player.car.and_then(|i| self.cars.get(i)).map_or(self.cam_yaw, |car| car.yaw);
        self.map.draw_mini_in(ui, [px + 40.0, py + 108.0, 300.0], self.player.pos, self.player.yaw, heading, &markers);
        ui.text(FONT_UI, px + 40.0, py + 434.0, 13.0, [0.41, 0.54, 0.68, 1.0], Align::Left, &format!("{} · {}", WEEKDAYS[self.day as usize % 7], self.clock_text()));
        ui.text(FONT_BOLD, px + 40.0, py + 472.0, 26.0, [0.55, 0.95, 0.5, 1.0], Align::Left, &format!("$ {}", money(self.player.money)));
        ui.text(FONT_UI, px + 40.0, py + 516.0, 13.0, [0.65, 0.75, 0.86, 0.65], Align::Left, if self.jobs.active_info().is_some() { "Заказ активен · сохраняется профиль" } else { "Активного заказа нет" });

        let labels = ["ВЕРНУТЬСЯ В ИГРУ", "КАРТА ГОРОДА", "НАСТРОЙКИ", "УПРАВЛЕНИЕ", "СЛОТЫ СОХРАНЕНИЙ", "ЧИТ-КОДЫ", "СОХРАНИТЬ И В МЕНЮ", "ОТМЕНИТЬ ЗАКАЗ", "ВЫХОД ИЗ ИГРЫ"];
        for i in 0..PAUSE_ITEMS {
            self.button(ui, px + 376.0, py + 104.0 + i as f32 * 48.0, 340.0, 40.0, labels[i], self.pause_sel == i, 1, i);
        }

        let sx = px + 752.0;
        let sy = py + 112.0;
        ui.text(FONT_BOLD, sx, sy - 28.0, 13.0, [0.20, 0.94, 0.85, 1.0], Align::Left, "СТАТИСТИКА");
        let rows = [
            ("Доставок", format!("{}", self.stats.missions)),
            ("Провалено", format!("{}", self.stats.failed)),
            ("Угнано машин", format!("{}", self.stats.jacked)),
            ("Застрелено копов", format!("{}", self.stats.killed_cops)),
            ("Жертв", format!("{}", self.stats.killed_peds)),
            ("Заработано", format!("$ {}", money(self.stats.earned))),
            ("Время", format!("{} мин", (self.stats.play_time / 60.0) as u32)),
            ("Пробег", format!("{:.1} км", self.stats.distance / 1000.0)),
            ("Розыск", format!("{} из 5", self.player.wanted.stars())),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            let yy = sy + i as f32 * 34.0;
            ui.text(FONT_UI, sx, yy, 14.0, [0.41, 0.54, 0.68, 1.0], Align::Left, k);
            ui.text(FONT_BOLD, sx + 280.0, yy, 14.0, [0.88, 0.94, 1.0, 0.9], Align::Right, v);
        }
        ui.text(FONT_UI, px + pw - 36.0, py + ph - 34.0, 12.0, [0.41, 0.54, 0.68, 0.7], Align::Right, "ESC — продолжить   ·   профиль каждые 3 секунды");
    }

    fn settings_ui(&mut self, ui: &mut UiRenderer, _w: f32, _h: f32) {
        ui_menu::draw_overlay(ui);
        let (px, py, pw, ph) = (270.0, 44.0, 740.0, 632.0);
        ui_menu::draw_panel(ui, [px, py, pw, ph]);
        ui_menu::draw_header(ui, [px, py, pw, ph], "FGA / СИСТЕМА", "НАСТРОЙКИ");
        let preset = ["НИЗКО", "СРЕДНЕ", "ВЫСОКО", "УЛЬТРА"][self.settings.preset.min(3)];
        let rows: [(&str, String); SET_ITEMS] = [
            ("ПРЕСЕТ ГРАФИКИ", preset.to_owned()),
            ("МАСШТАБ РЕНДЕРА", format!("{}%", (self.settings.renderscale * 100.0) as u32)),
            ("ПОЛНЫЙ ЭКРАН", if self.settings.fullscreen { "ВКЛ".into() } else { "ВЫКЛ".into() }),
            ("ВЕРТИКАЛЬНАЯ СИНХ.", if self.settings.vsync { "ВКЛ".into() } else { "ВЫКЛ".into() }),
            ("ЧУВСТВИТЕЛЬНОСТЬ", format!("{:.1}", self.settings.sens * 1000.0)),
            ("ГРОМКОСТЬ МУЗЫКИ", format!("{}%", (self.settings.volumes[0] * 100.0) as u32)),
            ("ГРОМКОСТЬ РАДИО", format!("{}%", (self.settings.volumes[1] * 100.0) as u32)),
            ("ГРОМКОСТЬ ЭФФЕКТОВ", format!("{}%", (self.settings.volumes[2] * 100.0) as u32)),
            ("НАЗАД", "ESC".into()),
        ];
        for i in 0..SET_ITEMS {
            let y = py + 104.0 + i as f32 * 52.0;
            let sel = self.set_sel == i;
            let hov = self.hover(px + 36.0, y, pw - 72.0, 44.0);
            if sel || hov {
                ui.rect(px + 36.0, y, pw - 72.0, 44.0, [0.20, 0.94, 0.85, if sel { 0.10 } else { 0.045 }]);
                ui.rect(px + 36.0, y, 3.0, 44.0, [0.20, 0.94, 0.85, if sel { 0.9 } else { 0.45 }]);
            }
            ui.text(FONT_UI, px + 56.0, y + 13.0, 17.0, [0.88, 0.94, 1.0, if sel { 1.0 } else { 0.68 }], Align::Left, rows[i].0);
            ui.text(FONT_BOLD, px + pw - 100.0, y + 12.0, 18.0, [0.20, 0.94, 0.85, if sel { 1.0 } else { 0.7 }], Align::Right, &rows[i].1);
            if i + 1 < SET_ITEMS {
                ui.text(FONT_BOLD, px + pw - 76.0, y + 12.0, 18.0, [0.65, 0.75, 0.86, 0.5], Align::Center, "<");
                ui.text(FONT_BOLD, px + pw - 48.0, y + 12.0, 18.0, [0.65, 0.75, 0.86, 0.5], Align::Center, ">");
            }
            self.hits.push(Hit { screen: 2, idx: i, rect: [px + 36.0, y, pw - 72.0, 44.0] });
        }
        ui.text(FONT_UI, px + pw - 40.0, py + ph - 42.0, 12.0, [0.41, 0.54, 0.68, 0.7], Align::Right, "A/D — изменить   ·   ESC — назад");
    }

    fn controls(&mut self, ui: &mut UiRenderer, _w: f32, _h: f32) {
        ui_menu::draw_overlay(ui);
        let (px, py, pw, ph) = (174.0, 44.0, 932.0, 632.0);
        ui_menu::draw_panel(ui, [px, py, pw, ph]);
        ui_menu::draw_header(ui, [px, py, pw, ph], "FGA / НАСТРОЙКА", "УПРАВЛЕНИЕ");
        ui.text(FONT_UI, px + 36.0, py + 82.0, 12.0, [0.41, 0.54, 0.68, 0.9], Align::Left, "Нажмите на клавишу действия, затем нажмите новую клавишу. ESC — отмена.");
        for (i, action) in Action::ALL.into_iter().enumerate() {
            let col = i / 9;
            let row = i % 9;
            let x = px + 36.0 + col as f32 * 444.0;
            let y = py + 108.0 + row as f32 * 46.0;
            let waiting = self.rebinding == Some(action);
            let key_label = short_key(&self.settings.bindings.label(action));
            ui.rect(x, y, 420.0, 40.0, if waiting { [0.95, 0.72, 0.3, 0.12] } else { [0.20, 0.94, 0.85, 0.045] });
            ui.text(FONT_UI, x + 12.0, y + 12.0, 14.0, [0.88, 0.94, 1.0, 0.78], Align::Left, action.name());
            ui.text(FONT_BOLD, x + 408.0, y + 10.0, 14.0, if waiting { [1.0, 0.72, 0.3, 1.0] } else { [0.20, 0.94, 0.85, 0.95] }, Align::Right, if waiting { "..." } else { &key_label });
            self.hits.push(Hit { screen: 11, idx: i, rect: [x, y, 420.0, 40.0] });
        }
        ui.text(FONT_UI, px + 36.0, py + 535.0, 12.0, [0.41, 0.54, 0.68, 0.85], Align::Left, "Мышь: обзор · ЛКМ: атака · ПКМ: прицел · 1–5: оружие · L: радио · F11: экран");
        self.button(ui, px + 36.0, py + ph - 66.0, 200.0, 40.0, "СБРОСИТЬ", false, 12, 0);
        self.button(ui, px + pw - 236.0, py + ph - 66.0, 200.0, 40.0, "НАЗАД", true, 12, 1);
    }

    fn slots_ui(&mut self, ui: &mut UiRenderer, _w: f32, _h: f32) {
        ui_menu::draw_overlay(ui);
        let (px, py, pw, ph) = (100.0, 36.0, 1080.0, 648.0);
        ui_menu::draw_panel(ui, [px, py, pw, ph]);
        ui_menu::draw_header(ui, [px, py, pw, ph], "FGA / 20 СЛОТОВ", if self.slot_new { "НОВАЯ ИГРА" } else { "ПРОДОЛЖИТЬ" });
        ui.text(FONT_UI, px + 36.0, py + 80.0, 12.0, [0.41, 0.54, 0.68, 0.9], Align::Left, if self.slot_new { "Выберите свободный слот. Существующая запись будет заменена только после подтверждения." } else { "Выберите сохранение. Прогресс, розыск и настройки управления хранятся отдельно в каждом слоте." });
        for (i, slot) in self.slots.iter().cloned().enumerate() {
            let col = i % 4;
            let row = i / 4;
            let x = px + 36.0 + col as f32 * 258.0;
            let y = py + 112.0 + row as f32 * 88.0;
            let selected = self.slot_sel == i;
            ui.rect(x, y, 246.0, 78.0, if selected { [0.20, 0.94, 0.85, 0.13] } else { [0.04, 0.07, 0.12, 0.82] });
            ui.rect_outline(x, y, 246.0, 78.0, 1.0, if selected { [0.20, 0.94, 0.85, 0.9] } else { [0.086, 0.18, 0.27, 0.9] });
            ui.text(FONT_BOLD, x + 12.0, y + 8.0, 12.0, [0.20, 0.94, 0.85, 0.95], Align::Left, &format!("СЛОТ {:02}", slot.slot));
            let corrupt = slot.status == shops::SlotStatus::Corrupt;
            ui.text(FONT_UI, x + 12.0, y + 30.0, 13.0, if corrupt { [1.0, 0.45, 0.4, 0.95] } else if slot.occupied { [0.88, 0.94, 1.0, 0.95] } else { [0.41, 0.54, 0.68, 0.7] }, Align::Left, &slot.name);
            let detail = if corrupt { slot.error().unwrap_or("Не удалось прочитать сохранение").chars().take(34).collect() } else if slot.occupied { format!("$ {} · {} мин", money(slot.money), slot.play_time / 60) } else { "ПУСТО".to_owned() };
            ui.text(FONT_UI, x + 12.0, y + 54.0, 11.0, [0.55, 0.95, 0.5, 0.8], Align::Left, &detail);
            self.hits.push(Hit { screen: 13, idx: i, rect: [x, y, 246.0, 78.0] });
        }
        self.button(ui, px + pw - 216.0, py + ph - 54.0, 180.0, 36.0, "НАЗАД", true, 3, 0);
        ui.text(FONT_UI, px + 36.0, py + ph - 42.0, 12.0, [0.41, 0.54, 0.68, 0.75], Align::Left, "W/S или колесо — выбор · ENTER — открыть");
    }

    fn confirm_slot_ui(&mut self, ui: &mut UiRenderer, _w: f32, _h: f32) {
        ui_menu::draw_overlay(ui);
        ui_menu::draw_panel(ui, [340.0, 230.0, 600.0, 250.0]);
        ui.text(FONT_BOLD, 640.0, 268.0, 24.0, [1.0, 0.72, 0.3, 1.0], Align::Center, "ЗАМЕНИТЬ СОХРАНЕНИЕ?");
        ui.text(FONT_UI, 640.0, 316.0, 15.0, [0.88, 0.94, 1.0, 0.8], Align::Center, &format!("Слот {:02} будет перезаписан. Это нельзя отменить.", self.pending_slot.unwrap_or(1)));
        self.button(ui, 390.0, 382.0, 220.0, 48.0, "ДА, НАЧАТЬ ЗАНОВО", true, 14, 0);
        self.button(ui, 670.0, 382.0, 220.0, 48.0, "ОТМЕНА", false, 14, 1);
    }

    fn character_ui(&mut self, ui: &mut UiRenderer, _w: f32, _h: f32) {
        ui_menu::draw_overlay(ui);
        let (px, py, pw, ph) = (220.0, 60.0, 840.0, 600.0);
        ui_menu::draw_panel(ui, [px, py, pw, ph]);
        ui_menu::draw_header(ui, [px, py, pw, ph], "FGA / ЛИЧНОЕ ДЕЛО", "ПЕРСОНАЖ");
        ui.text(FONT_UI, px + 48.0, py + 126.0, 13.0, [0.41, 0.54, 0.68, 0.9], Align::Left, "ИМЯ ПЕРСОНАЖА · ввод с клавиатуры, включая русский язык");
        ui.rect(px + 48.0, py + 154.0, pw - 96.0, 62.0, [0.01, 0.02, 0.04, 0.9]);
        ui.rect_outline(px + 48.0, py + 154.0, pw - 96.0, 62.0, 1.0, [0.20, 0.94, 0.85, 0.7]);
        ui.text(FONT_BOLD, px + 68.0, py + 168.0, 25.0, [0.88, 0.94, 1.0, 1.0], Align::Left, &format!("{}_", self.name_edit));
        ui.text(FONT_UI, px + 48.0, py + 252.0, 13.0, [0.41, 0.54, 0.68, 0.9], Align::Left, "ТОН КОЖИ · выбранный вариант сохраняется в гардеробе");
        const COLORS: [[f32; 4]; 5] = [[0.95, 0.81, 0.74, 1.0], [0.89, 0.69, 0.55, 1.0], [0.78, 0.60, 0.46, 1.0], [0.59, 0.38, 0.27, 1.0], [0.38, 0.24, 0.19, 1.0]];
        for (i, color) in COLORS.into_iter().enumerate() {
            let x = px + 48.0 + i as f32 * 116.0;
            ui.rect(x, py + 284.0, 96.0, 96.0, color);
            ui.rect_outline(x, py + 284.0, 96.0, 96.0, 3.0, if i == self.skin_sel { [0.20, 0.94, 0.85, 1.0] } else { [0.0, 0.0, 0.0, 0.4] });
            self.hits.push(Hit { screen: 17, idx: i, rect: [x, py + 284.0, 96.0, 96.0] });
        }
        self.button(ui, px + 48.0, py + 420.0, 250.0, 46.0, "СЛЕДУЮЩИЙ СКИН", false, 15, 0);
        self.button(ui, px + pw - 298.0, py + 420.0, 250.0, 46.0, "СОХРАНИТЬ ИМЯ", true, 15, 1);
        ui.text(FONT_UI, px + 48.0, py + 484.0, 13.0, [0.41, 0.54, 0.68, 0.9], Align::Left, "ПРИЧЁСКА · цвет сохраняется вместе с внешностью");
        const HAIR: [&str; 4] = ["КОРОТКАЯ", "ДЛИННАЯ", "ИРОКОЗ", "ЛЫСЫЙ"];
        for (i, label) in HAIR.into_iter().enumerate() {
            self.button(ui, px + 48.0 + i as f32 * 184.0, py + 508.0, 172.0, 36.0, label, i == self.hair_sel, 18, i);
        }
        self.button(ui, px + pw - 216.0, py + ph - 58.0, 180.0, 38.0, "НАЗАД", false, 3, 0);
    }

    fn cheats_ui(&mut self, ui: &mut UiRenderer, _w: f32, _h: f32) {
        ui_menu::draw_overlay(ui);
        let (px, py, pw, ph) = (240.0, 72.0, 800.0, 576.0);
        ui_menu::draw_panel(ui, [px, py, pw, ph]);
        ui_menu::draw_header(ui, [px, py, pw, ph], "FGA / ТЕРМИНАЛ", "ЧИТ-КОДЫ");
        ui.text(FONT_UI, px + 40.0, py + 112.0, 13.0, [0.41, 0.54, 0.68, 0.9], Align::Left, "Коды спрятаны в секретных местах города и отдельных интерьерах.");
        ui.rect(px + 40.0, py + 144.0, pw - 80.0, 58.0, [0.01, 0.02, 0.04, 0.9]);
        ui.rect_outline(px + 40.0, py + 144.0, pw - 80.0, 58.0, 1.0, [0.20, 0.94, 0.85, 0.7]);
        ui.text(FONT_BOLD, px + 58.0, py + 158.0, 24.0, [0.55, 0.95, 0.5, 1.0], Align::Left, &format!("{}_", self.cheat_input));
        for (i, effect) in CheatEffect::ALL.into_iter().enumerate() {
            let y = py + 236.0 + i as f32 * 50.0;
            let enabled = effect.enabled(&self.cheats);
            ui.rect(px + 40.0, y, pw - 80.0, 42.0, [0.04, 0.07, 0.12, 0.75]);
            ui.text(FONT_UI, px + 56.0, y + 12.0, 15.0, [0.88, 0.94, 1.0, 0.8], Align::Left, effect.name());
            ui.text(FONT_BOLD, px + pw - 56.0, y + 11.0, 14.0, if enabled { [0.55, 0.95, 0.5, 1.0] } else { [0.41, 0.54, 0.68, 0.7] }, Align::Right, if enabled { "АКТИВЕН" } else { "ВЫКЛЮЧЕН" });
        }
        self.button(ui, px + 40.0, py + ph - 76.0, 260.0, 42.0, "ПРИМЕНИТЬ КОД", true, 16, 0);
        self.button(ui, px + pw - 280.0, py + ph - 76.0, 240.0, 42.0, "НАЗАД", false, 16, 1);
    }

    fn catalog_row(&mut self, ui: &mut UiRenderer, y: f32, idx: usize, label: &str, price: u32, owned: bool, icon: Option<&str>, screen: u8) {
        let (x, w, h) = (64.0, 436.0, 48.0);
        let selected = self.shop_sel == idx;
        let hovered = self.hover(x, y, w, h);
        if selected || hovered {
            ui.rect(x, y, w, h, [0.20, 0.94, 0.85, if selected { 0.10 } else { 0.045 }]);
            ui.rect(x, y, 3.0, h, [0.20, 0.94, 0.85, if selected { 0.9 } else { 0.4 }]);
        }
        if let Some(stem) = icon {
            ui.shop_icon(stem, x + 12.0, y + 8.0, 32.0, 32.0, [0.88, 0.94, 1.0, if selected { 1.0 } else { 0.78 }]);
        }
        ui.text(FONT_UI, x + 56.0, y + 15.0, 16.0, [0.88, 0.94, 1.0, if selected { 1.0 } else { 0.72 }], Align::Left, label);
        let status = if owned { "КУПЛЕНО".to_owned() } else { format!("$ {}", price) };
        ui.text(FONT_BOLD, x + w - 16.0, y + 15.0, 15.0, if owned { [0.55, 0.95, 0.5, 0.85] } else { [1.0, 0.72, 0.3, 0.95] }, Align::Right, &status);
        self.hits.push(Hit { screen, idx, rect: [x, y, w, h] });
    }

    fn shop_ui(&mut self, ui: &mut UiRenderer, kind: ShopKind) {
        ui_menu::draw_overlay(ui);
        let left = [36.0, 70.0, 492.0, 580.0];
        ui_menu::draw_panel(ui, left);
        ui_menu::draw_header(ui, left, "FGA / УСЛУГИ", kind.name());
        ui.text(FONT_BOLD, 1040.0, 30.0, 22.0, [0.55, 0.95, 0.5, 1.0], Align::Right, &format!("$ {}", money(self.player.money)));
        self.button(ui, 1080.0, 24.0, 160.0, 42.0, "ЗАКРЫТЬ", false, 9, 0);
        ui.rect_outline(560.0, 70.0, 684.0, 580.0, 1.0, [0.086, 0.18, 0.27, 1.0]);
        ui.rect(560.0, 70.0, 684.0, 2.0, [0.20, 0.94, 0.85, 0.8]);
        match kind {
            ShopKind::Weapons => self.weapon_shop_ui(ui),
            ShopKind::Clothes => self.clothes_shop_ui(ui),
            ShopKind::Restaurant => self.restaurant_ui(ui),
            ShopKind::Dealership => self.dealership_ui(ui),
            ShopKind::Nuclear => self.nuclear_ui(ui),
        }
    }

    fn restaurant_ui(&mut self, ui: &mut UiRenderer) {
        for (index, offer) in shops::FOOD_CATALOG.iter().enumerate() {
            self.catalog_row(ui, 170.0 + index as f32 * 62.0, index, offer.name, offer.price, false, None, 6);
        }
        let Some(offer) = shops::food_offer(self.shop_sel) else { return };
        ui.text(FONT_BOLD, 592.0, 102.0, 13.0, [0.20, 0.94, 0.85, 1.0], Align::Left, "КУХНЯ / СВЕЖИЕ БЛЮДА");
        ui.text(FONT_BOLD, 608.0, 190.0, 34.0, [0.88, 0.94, 1.0, 1.0], Align::Left, offer.name);
        ui.text(FONT_UI, 608.0, 246.0, 18.0, [1.0, 0.72, 0.3, 1.0], Align::Left, &format!("${}", money(offer.price)));
        ui.text(FONT_UI, 608.0, 300.0, 16.0, [0.72, 0.86, 1.0, 0.85], Align::Left, &format!("+{} сытости · +8 здоровья", offer.satiety as u32));
        ui.text(FONT_UI, 608.0, 342.0, 15.0, [0.41, 0.54, 0.68, 0.9], Align::Left, &format!("Текущая сытость: {}%", self.player.hunger as u32));
        self.button(ui, 608.0, 520.0, 300.0, 48.0, "КУПИТЬ И СЪЕСТЬ", true, 8, 0);
    }

    fn dealership_ui(&mut self, ui: &mut UiRenderer) {
        for deal in shops::CAR_DEALS.iter() {
            self.catalog_row(ui, 170.0 + deal.id as f32 * 72.0, deal.id, deal.name, deal.price, self.owned_cars.contains(&deal.id), None, 6);
        }
        let Some(deal) = shops::car_deal(self.shop_sel) else { return };
        let owned = self.owned_cars.contains(&deal.id);
        ui.text(FONT_BOLD, 592.0, 102.0, 13.0, [0.20, 0.94, 0.85, 1.0], Align::Left, "АВТОСАЛОН / ГОТОВЫЕ АВТОМОБИЛИ");
        ui.text(FONT_BOLD, 608.0, 178.0, 32.0, [0.88, 0.94, 1.0, 1.0], Align::Left, deal.name);
        ui.text(FONT_UI, 608.0, 232.0, 17.0, [1.0, 0.72, 0.3, 1.0], Align::Left, &format!("Покупка ${} · продажа ${}", money(deal.price), money(deal.sell_price)));
        ui.text(FONT_UI, 608.0, 282.0, 15.0, [0.72, 0.86, 1.0, 0.85], Align::Left, "Купленный автомобиль появляется у гаража.");
        ui.text(FONT_UI, 608.0, 312.0, 15.0, [0.72, 0.86, 1.0, 0.85], Align::Left, "В гараже можно продать автомобиль обратно.");
        self.button(ui, 608.0, 500.0, 300.0, 48.0, if owned { "ПРОДАТЬ АВТОМОБИЛЬ" } else { "КУПИТЬ АВТОМОБИЛЬ" }, true, 8, 0);
    }

    fn nuclear_ui(&mut self, ui: &mut UiRenderer) {
        const TARGETS: [&str; 4] = ["ЦЕНТР ГОРОДА", "ПОЛИЦЕЙСКИЙ УЧАСТОК", "БОЛЬНИЦА", "ОПАСНЫЙ РАЙОН"];
        for (index, name) in TARGETS.into_iter().enumerate() {
            self.catalog_row(ui, 170.0 + index as f32 * 62.0, index, name, 0, self.nuclear_target == Some(index), None, 6);
        }
        self.catalog_row(ui, 418.0, 4, "ПОДТВЕРДИТЬ ЯДЕРНЫЙ УДАР", 0, false, None, 6);
        ui.text(FONT_BOLD, 592.0, 102.0, 13.0, [0.76, 1.0, 0.28, 1.0], Align::Left, "СЕКРЕТНЫЙ ТЕРМИНАЛ / БОЕВАЯ ЧАСТЬ");
        ui.text(FONT_UI, 608.0, 172.0, 16.0, [1.0, 0.72, 0.3, 1.0], Align::Left, "ВНИМАНИЕ: здания в радиусе 95 м будут уничтожены.");
        ui.text(FONT_UI, 608.0, 204.0, 16.0, [1.0, 0.72, 0.3, 1.0], Align::Left, "Взрыв наносит смертельный урон в радиусе 145 м.");
        let selected = self.nuclear_target.and_then(|index| TARGETS.get(index)).copied().unwrap_or("ЦЕЛЬ НЕ ВЫБРАНА");
        ui.text(FONT_BOLD, 608.0, 284.0, 24.0, [0.88, 0.94, 1.0, 1.0], Align::Left, selected);
        self.button(ui, 608.0, 500.0, 300.0, 48.0, "ЗАПУСТИТЬ", true, 8, 0);
    }

    fn weapon_shop_ui(&mut self, ui: &mut UiRenderer) {
        for (i, offer) in WEAPONS_CATALOG.iter().enumerate() {
            let owned = match offer.action {
                WeaponAction::Unlock(weapon) => self.player.owned[weapon.index()],
                WeaponAction::RefillAmmo => false,
                WeaponAction::Armor => false,
            };
            self.catalog_row(ui, 170.0 + i as f32 * 62.0, i, offer.name, offer.price, owned, Some(weapon_icon_stem(offer.action)), 6);
        }
        let offer = &WEAPONS_CATALOG[self.shop_sel];
        ui.text(FONT_BOLD, 592.0, 102.0, 13.0, [0.20, 0.94, 0.85, 1.0], Align::Left, "ВИТРИНА / ОРУЖИЕ И СНАРЯЖЕНИЕ");
        let cx = 902.0;
        let cy = 252.0;
        let col = [0.88, 0.94, 1.0, 0.95];
        if !ui.shop_icon(weapon_icon_stem(offer.action), cx - 128.0, cy - 88.0, 256.0, 176.0, col) {
            match offer.action {
                WeaponAction::Unlock(weapon) => {
                    let width = match weapon.index() { 1 => 174.0, 2 => 212.0, 3 => 196.0, _ => 236.0 };
                    ui.rect(cx - width * 0.5, cy - 14.0, width, 28.0, col);
                    ui.rect(cx + width * 0.30, cy - 30.0, width * 0.20, 20.0, col);
                    ui.rect(cx - width * 0.12, cy + 14.0, 30.0, 54.0, col);
                    if weapon.index() >= 2 { ui.rect(cx - width * 0.36, cy + 10.0, 20.0, 46.0, col); }
                    if weapon.index() == 3 { ui.rect(cx - width * 0.46, cy - 5.0, width * 0.42, 12.0, [0.65, 0.75, 0.86, 0.9]); }
                }
                WeaponAction::RefillAmmo => {
                    for i in 0..5 {
                        ui.rect(cx - 86.0 + i as f32 * 36.0, cy - 44.0, 22.0, 88.0, [0.78, 0.84, 0.92, 0.95]);
                        ui.rect(cx - 86.0 + i as f32 * 36.0, cy + 34.0, 22.0, 8.0, [1.0, 0.72, 0.3, 0.95]);
                    }
                }
                WeaponAction::Armor => {
                    ui.rect(cx - 82.0, cy - 62.0, 164.0, 94.0, [0.30, 0.55, 0.95, 0.95]);
                    ui.tri([cx - 82.0, cy + 32.0], [cx + 82.0, cy + 32.0], [cx, cy + 96.0], [0.30, 0.55, 0.95, 0.95]);
                    ui.rect(cx - 8.0, cy - 40.0, 16.0, 94.0, [0.88, 0.94, 1.0, 0.95]);
                    ui.rect(cx - 40.0, cy - 8.0, 80.0, 16.0, [0.88, 0.94, 1.0, 0.95]);
                }
            }
        }
        ui.rect(584.0, 408.0, 636.0, 214.0, [0.008, 0.013, 0.029, 0.82]);
        ui.text(FONT_BOLD, 608.0, 428.0, 28.0, [0.88, 0.94, 1.0, 1.0], Align::Left, offer.name);
        let detail = match offer.action {
            WeaponAction::Unlock(weapon) => {
                let spec = &WEAPONS[weapon.index()];
                format!("Урон {} · магазин {} · запас 180 · {}", spec.dmg as u32, spec.capacity, if spec.auto { "автоматический огонь" } else { "одиночный огонь" })
            }
            WeaponAction::RefillAmmo => "Полный магазин и запас экипированного оружия".to_owned(),
            WeaponAction::Armor => "Восстанавливает броню до 100 единиц".to_owned(),
        };
        ui.text(FONT_UI, 608.0, 472.0, 16.0, [0.65, 0.75, 0.86, 0.9], Align::Left, &detail);
        ui.text(FONT_BOLD, 608.0, 522.0, 34.0, [1.0, 0.72, 0.3, 1.0], Align::Left, &format!("$ {}", offer.price));
        ui.text(FONT_UI, 608.0, 574.0, 13.0, [0.41, 0.54, 0.68, 0.9], Align::Left, "ENTER — купить / экипировать");
        self.button(ui, 64.0, 606.0, 436.0, 44.0, "КУПИТЬ / ЭКИПИРОВАТЬ", self.shop_sel < WEAPONS_CATALOG.len(), 8, 0);
    }

    fn clothes_shop_ui(&mut self, ui: &mut UiRenderer) {
        const VISIBLE: usize = 7;
        ui.text(FONT_UI, 64.0, 140.0, 12.0, [0.41, 0.54, 0.68, 0.85], Align::Left, &format!("В гардеробе: {}", self.wardrobe.owned().count()));
        let start = self.shop_sel.saturating_sub(VISIBLE / 2).min(shops::CLOTHES_CATALOG.len() - VISIBLE);
        for row in 0..VISIBLE {
            let i = start + row;
            let offer = &shops::CLOTHES_CATALOG[i];
            let slot = match offer.style.slot() {
                ClothingSlot::Top => "ВЕРХ",
                ClothingSlot::Bottom => "НИЗ",
                ClothingSlot::Hat => "ГОЛОВА",
                ClothingSlot::Skin => "КОЖА",
            };
            let label = format!("{slot} · {}", offer.name);
            self.catalog_row(ui, 170.0 + row as f32 * 56.0, i, &label, offer.price, self.wardrobe.owns(offer.item), Some(clothing_icon_stem(offer.item)), 7);
        }
        ui.text(FONT_BOLD, 592.0, 102.0, 13.0, [0.20, 0.94, 0.85, 1.0], Align::Left, "3D / ПРЕДПРОСМОТР ПЕРСОНАЖА");
        ui.text(FONT_UI, 1204.0, 102.0, 12.0, [0.41, 0.54, 0.68, 0.9], Align::Right, "ЛКМ + движение — вращение");
        let offer = &shops::CLOTHES_CATALOG[self.shop_sel];
        ui.rect(584.0, 474.0, 636.0, 148.0, [0.008, 0.013, 0.029, 0.86]);
        if !ui.shop_icon(clothing_icon_stem(offer.item), 608.0, 500.0, 44.0, 44.0, [1.0; 4]) {
            if let Some(hex) = offer.srgb {
                let c = car::hex_color(hex);
                ui.rect(608.0, 500.0, 44.0, 44.0, [c[0], c[1], c[2], 1.0]);
                ui.rect_outline(608.0, 500.0, 44.0, 44.0, 1.0, [0.88, 0.94, 1.0, 0.45]);
            }
        }
        ui.text(FONT_BOLD, 672.0, 494.0, 25.0, [0.88, 0.94, 1.0, 1.0], Align::Left, offer.name);
        let owned = self.wardrobe.owns(offer.item);
        ui.text(FONT_UI, 672.0, 532.0, 14.0, [0.65, 0.75, 0.86, 0.85], Align::Left, if owned { "В гардеробе · можно надеть" } else { "Покупка сразу меняет внешний вид" });
        let price = if owned { "КУПЛЕНО".to_owned() } else { format!("$ {}", offer.price) };
        ui.text(FONT_BOLD, 1196.0, 494.0, 26.0, if owned { [0.55, 0.95, 0.5, 1.0] } else { [1.0, 0.72, 0.3, 1.0] }, Align::Right, &price);
        self.button(ui, 64.0, 606.0, 436.0, 44.0, if owned { "НАДЕТЬ" } else { "КУПИТЬ И НАДЕТЬ" }, true, 8, 0);
    }

    fn poster(&mut self, ui: &mut UiRenderer, w: f32, h: f32) {
        ui.rect(0.0, 0.0, w, h, [0.0, 0.0, 0.0, 0.7]);
        let (px, py, pw, ph) = (378.0, 52.0, 524.0, 620.0);
        ui.rect(px + 8.0, py + 10.0, pw, ph, [0.0, 0.0, 0.0, 0.5]);
        ui.rect(px, py, pw, ph, [0.86, 0.79, 0.62, 0.98]);
        ui.text(FONT_BOLD, px + pw * 0.5, py + 22.0, 40.0, [0.14, 0.1, 0.05, 1.0], Align::Center, "РАЗЫСКИВАЕТСЯ");
        ui.text(FONT_UI, px + pw * 0.5, py + 78.0, 14.0, [0.26, 0.2, 0.11, 0.9], Align::Center, "ФЕДЕРАЛЬНОЕ БЮРО FGA · ДЕЛО #047");
        let fs = 300.0;
        let fx = px + (pw - fs) * 0.5;
        let fy = py + 104.0;
        ui.rect(fx - 10.0, fy - 10.0, fs + 20.0, fs + 20.0, [0.13, 0.11, 0.08, 0.95]);
        ui.sprite(ui.face, fx, fy, fs, fs, self.face_uv, [1.0, 1.0, 1.0, 1.0]);
        ui.text(FONT_BOLD, px + pw * 0.5, fy + fs + 22.0, if self.player_name.chars().count() > 16 { 27.0 } else { 38.0 }, [0.13, 0.09, 0.04, 1.0], Align::Center, &self.player_name);
        ui.text(FONT_UI, px + pw * 0.5, fy + fs + 70.0, 15.0, [0.25, 0.19, 0.1, 0.9], Align::Center, "угон, сопротивление при задержании");
        ui.text(FONT_BOLD, px + pw * 0.5, fy + fs + 100.0, 32.0, [0.5, 0.13, 0.07, 1.0], Align::Center, "НАГРАДА: $ 5 000");
        self.button(ui, px + pw * 0.5 - 110.0, py + ph - 64.0, 220.0, 42.0, "ЗАКРЫТЬ", true, 3, 0);
    }

    fn dead_ui(&mut self, ui: &mut UiRenderer, w: f32, h: f32) {
        let a = ((self.player.dead_t / 1.2).clamp(0.0, 1.0)) * 0.75;
        ui.rect(0.0, 0.0, w, h, [0.18, 0.0, 0.0, a]);
        let t = (self.player.dead_t / 1.2).clamp(0.0, 1.0);
        ui.text(FONT_BOLD, w * 0.5, h * 0.5 - 120.0, 78.0, [0.9, 0.12, 0.08, t], Align::Center, "ВЫ ПОГИБЛИ");
        ui.text(FONT_UI, w * 0.5, h * 0.5 - 26.0, 18.0, [1.0, 1.0, 1.0, t * 0.7], Align::Center, "Скорая доставит вас в больницу. Счёт за лечение: $100");
        if self.player.dead_t > 0.8 {
            self.button(ui, w * 0.5 - 260.0, h * 0.5 + 40.0, 240.0, 50.0, "ВОЗРОДИТЬСЯ", true, 4, 0);
            self.button(ui, w * 0.5 + 20.0, h * 0.5 + 40.0, 240.0, 50.0, "В МЕНЮ", false, 5, 0);
        }
    }
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    assets: Assets,
    adapter: wgpu::Adapter,
    surface: Option<wgpu::Surface<'static>>,
    config: Option<wgpu::SurfaceConfiguration>,
    format: wgpu::TextureFormat,
}

impl Gpu {
    fn new(window: Option<Arc<Window>>, settings: &Settings, size: (u32, u32)) -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..Default::default()
        });
        let surface = match window.as_ref() {
            Some(window) => Some(instance.create_surface(window.clone()).map_err(|error| format!("не удалось создать surface: {error}"))?),
            None => None,
        };
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface.as_ref(),
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| "нет подходящего GPU-адаптера".to_owned())?;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("fga device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            },
            None,
        ))
        .map_err(|error| format!("не удалось создать GPU-устройство: {error:?}"))?;
        let format = match &surface {
            Some(surface) => {
                let caps = surface.get_capabilities(&adapter);
                caps.formats.iter().find(|format| format.is_srgb()).copied()
                    .or_else(|| caps.formats.first().copied())
                    .ok_or_else(|| "surface не поддерживает форматы вывода".to_owned())?
            }
            None => wgpu::TextureFormat::Rgba8UnormSrgb,
        };
        let assets = Assets::load();
        let renderer = Renderer::new(&device, &queue, &assets, format).map_err(str::to_owned)?;
        let mut gpu = Gpu { device, queue, renderer, assets, adapter, surface, config: None, format };
        gpu.configure(size.0, size.1, settings.vsync);
        Ok(gpu)
    }

    fn configure(&mut self, width: u32, height: u32, vsync: bool) {
        let Some(surface) = &self.surface else {
            return;
        };
        let caps = surface.get_capabilities(&self.adapter);
        let present_mode = if vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: self.format,
            width: width.max(16),
            height: height.max(16),
            present_mode,
            alpha_mode: caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&self.device, &config);
        self.config = Some(config);
    }

    fn dims(&self) -> (u32, u32) {
        self.config.as_ref().map(|c| (c.width, c.height)).unwrap_or((1280, 720))
    }
}

struct App {
    gpu: Option<Gpu>,
    game: Option<Game>,
    window: Option<Arc<Window>>,
    input: Input,
    last: Instant,
    grabbed: bool,
    ime_allowed: bool,
    last_fullscreen: bool,
    last_vsync: bool,
}

impl App {
    fn new() -> App {
        App {
            gpu: None,
            game: None,
            window: None,
            input: Input::default(),
            last: Instant::now(),
            grabbed: false,
            ime_allowed: false,
            last_fullscreen: false,
            last_vsync: true,
        }
    }

    fn init(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        let settings = Settings::default();
        let attrs = Window::default_attributes()
            .with_title("FGA — Fake Grand Auto")
            .with_inner_size(LogicalSize::new(1280.0, 720.0))
            .with_min_inner_size(LogicalSize::new(960.0, 540.0))
            .with_fullscreen(if settings.fullscreen { Some(Fullscreen::Borderless(None)) } else { None });
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                eprintln!("Не удалось создать окно: {error}");
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        let mut gpu = match Gpu::new(Some(window.clone()), &settings, (size.width, size.height)) {
            Ok(gpu) => gpu,
            Err(error) => {
                eprintln!("Не удалось запустить графику: {error}");
                event_loop.exit();
                return;
            }
        };
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() ^ d.as_secs() as u32)
            .unwrap_or(7);
        let game = Game::new(&gpu.device, &gpu.queue, &mut gpu.renderer, &gpu.assets, seed);
        self.gpu = Some(gpu);
        self.game = Some(game);
        self.window = Some(window);
        self.last = Instant::now();
        self.grabbed = false;
        self.last_fullscreen = settings.fullscreen;
        self.last_vsync = settings.vsync;
    }

    fn sync_ime(&mut self, allowed: bool) {
        if self.ime_allowed == allowed { return; }
        if let Some(window) = &self.window { window.set_ime_allowed(allowed); }
        self.ime_allowed = allowed;
    }

    fn set_grab(&mut self, grab: bool) {
        if self.grabbed == grab {
            return;
        }
        let Some(w) = &self.window else { return };
        if grab {
            let _ = w.set_cursor_grab(CursorGrabMode::Locked);
            let _ = w.set_cursor_grab(CursorGrabMode::Confined);
            w.set_cursor_visible(false);
        } else {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_cursor_visible(true);
        }
        self.grabbed = grab;
    }

    fn frame(&mut self) {
        let Some(gpu) = self.gpu.as_mut() else { return };
        let Some(game) = self.game.as_mut() else { return };
        let Some(surface) = gpu.surface.as_ref() else { return };
        let (w, h) = gpu.dims();
        if w < 16 || h < 16 {
            return;
        }
        let frame = match surface.get_current_texture() {
            Ok(f) => f,
            Err(_) => {
                let vsync = game.settings.vsync;
                gpu.configure(w, h, vsync);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        gpu.renderer.ui.begin(w, h);
        game.draw_ui(&mut gpu.renderer.ui);
        gpu.renderer.scale = game.settings.renderscale;
        let aspect = w as f32 / h as f32;
        let draw = game.build_draw(aspect);
        gpu.renderer.render(&gpu.device, &gpu.queue, &view, (w, h), &draw);
        frame.present();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.init(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if let Some(game) = self.game.as_mut() { game.quit_game(); }
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(gpu) = self.gpu.as_mut() {
                    let vsync = self.game.as_ref().map(|g| g.settings.vsync).unwrap_or(true);
                    gpu.configure(size.width, size.height, vsync);
                }
            }
            WindowEvent::Focused(false) => {
                if let Some(game) = self.game.as_mut() {
                    if game.mode == Mode::Play {
                        game.mode = Mode::Pause;
                        game.pause_sel = 0;
                    }
                }
                self.set_grab(false);
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                if let Some(game) = self.game.as_mut() {
                    if game.mode == Mode::Character { game.character_text(&text); } else { game.cheat_text(&text); }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    let pressed = event.state == ElementState::Pressed;
                    if let Some(game) = self.game.as_mut() {
                        if !event.repeat {
                            game.key(code, pressed);
                            if pressed {
                                if let Key::Character(text) = &event.logical_key {
                                    if text.chars().all(|ch| ch.is_ascii()) {
                                        if game.mode == Mode::Character { game.character_text(text); } else { game.cheat_text(text); }
                                    }
                                }
                            }
                        }
                    }
                    if pressed {
                        self.input.keys.insert(code);
                    } else {
                        self.input.keys.remove(&code);
                    }
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } => {
                self.input.rmb = state == ElementState::Pressed;
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let pressed = state == ElementState::Pressed;
                if pressed && !self.input.lmb
                    && self.game.as_ref().map(|game| game.mode == Mode::Play).unwrap_or(false)
                {
                    self.input.lmb_edge = true;
                }
                self.input.lmb = pressed;
                if pressed {
                    if let Some(game) = self.game.as_mut() {
                        let p = game.pointer;
                        game.click(p);
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(game) = self.game.as_mut() {
                    let (w, h) = self.gpu.as_ref().map(|g| g.dims()).unwrap_or((1280, 720));
                    game.pointer = Vec2::new(
                        position.x as f32 * ui::LOGICAL_W / w as f32,
                        position.y as f32 * ui::LOGICAL_H / h as f32,
                    );
                    self.input.pointer = game.pointer;
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y as f32 / 50.0) as f32,
                };
                if let Some(game) = self.game.as_mut() {
                    if game.mode == Mode::Map {
                        self.input.wheel += d;
                    } else {
                        game.scroll(d);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.redraw();
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device_id: winit::event::DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.input.dx += delta.0 as f32;
            self.input.dy += delta.1 as f32;
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.game.as_ref().map(|game| game.quit).unwrap_or(false) {
            event_loop.exit();
            return;
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

impl App {
    fn redraw(&mut self) {
        let ime = self.game.as_ref().map(|game| matches!(game.mode, Mode::Character | Mode::Cheats)).unwrap_or(false);
        self.sync_ime(ime);
        let Some(game) = self.game.as_mut() else { return };
        let now = Instant::now();
        let elapsed = (now - self.last).as_secs_f32();
        let dt = elapsed.clamp(0.0, 0.05);
        self.last = now;
        if elapsed > 0.0 {
            let inst = 1.0 / elapsed;
            game.fps = game.fps * 0.9 + inst.min(999.0) * 0.1;
        }
        // window mode changes
        if let Some(win) = self.window.clone() {
            if game.settings.vsync != self.last_vsync {
                self.last_vsync = game.settings.vsync;
                let size = win.inner_size();
                let vs = game.settings.vsync;
                if let Some(gpu_mut) = self.gpu.as_mut() {
                    gpu_mut.configure(size.width, size.height, vs);
                }
            }
            if game.settings.fullscreen != self.last_fullscreen {
                self.last_fullscreen = game.settings.fullscreen;
                win.set_fullscreen(if game.settings.fullscreen {
                    Some(Fullscreen::Borderless(None))
                } else {
                    None
                });
            }
        }

        game.update(dt, &self.input);
        self.input.dx = 0.0;
        self.input.dy = 0.0;
        self.input.lmb_edge = false;
        self.input.wheel = 0.0;

        // mouse capture in play mode
        let grab = game.mode == Mode::Play;
        self.set_grab(grab);

        self.frame();
    }
}

const SRC_FILES: &[(&str, &str)] = &[
    ("Cargo.toml", include_str!("../Cargo.toml")),
    ("Cargo.lock", include_str!("../Cargo.lock")),
    ("README.md", include_str!("../README.md")),
    ("ASSETS.md", include_str!("../ASSETS.md")),
    ("src/main.rs", include_str!("main.rs")),
    ("src/assets.rs", include_str!("assets.rs")),
    ("src/assets_loader.rs", include_str!("assets_loader.rs")),
    ("src/ui_menu.rs", include_str!("ui_menu.rs")),
    ("src/vehicle_radio.rs", include_str!("vehicle_radio.rs")),
    ("src/gfx/mod.rs", include_str!("gfx/mod.rs")),
    ("src/gfx/mesh.rs", include_str!("gfx/mesh.rs")),
    ("src/gfx/renderer.rs", include_str!("gfx/renderer.rs")),
    ("src/gfx/text.rs", include_str!("gfx/text.rs")),
    ("src/gfx/ui.rs", include_str!("gfx/ui.rs")),
    ("src/game/mod.rs", include_str!("game/mod.rs")),
    ("src/game/car.rs", include_str!("game/car.rs")),
    ("src/game/cheats.rs", include_str!("game/cheats.rs")),
    ("src/game/combat_ai.rs", include_str!("game/combat_ai.rs")),
    ("src/game/controls.rs", include_str!("game/controls.rs")),
    ("src/game/fx.rs", include_str!("game/fx.rs")),
    ("src/game/interiors.rs", include_str!("game/interiors.rs")),
    ("src/game/jobs.rs", include_str!("game/jobs.rs")),
    ("src/game/peds.rs", include_str!("game/peds.rs")),
    ("src/game/places.rs", include_str!("game/places.rs")),
    ("src/game/player.rs", include_str!("game/player.rs")),
    ("src/game/police.rs", include_str!("game/police.rs")),
    ("src/game/shops.rs", include_str!("game/shops.rs")),
    ("src/game/wanted_system.rs", include_str!("game/wanted_system.rs")),
    ("src/game/world.rs", include_str!("game/world.rs")),
    ("src/game/world_map.rs", include_str!("game/world_map.rs")),
];

const SRC_ASSETS: &[(&str, &[u8])] = &[
    ("assets/fonts/Roboto-Regular.ttf", include_bytes!("../assets/fonts/Roboto-Regular.ttf")),
    ("assets/fonts/Roboto-Bold.ttf", include_bytes!("../assets/fonts/Roboto-Bold.ttf")),
    ("assets/fonts/Rye-Regular.ttf", include_bytes!("../assets/fonts/Rye-Regular.ttf")),
    ("assets/tex/brick.jpg", include_bytes!("../assets/tex/brick.jpg")),
    ("assets/tex/cabin.jpg", include_bytes!("../assets/tex/cabin.jpg")),
    ("assets/tex/cat.jpg", include_bytes!("../assets/tex/cat.jpg")),
    ("assets/tex/dog.jpg", include_bytes!("../assets/tex/dog.jpg")),
    ("assets/tex/door.jpg", include_bytes!("../assets/tex/door.jpg")),
    ("assets/tex/door2.jpg", include_bytes!("../assets/tex/door2.jpg")),
    ("assets/tex/face.jpg", include_bytes!("../assets/tex/face.jpg")),
    ("assets/tex/microwave.jpg", include_bytes!("../assets/tex/microwave.jpg")),
    ("assets/tex/modern.jpg", include_bytes!("../assets/tex/modern.jpg")),
    ("assets/tex/sports.jpg", include_bytes!("../assets/tex/sports.jpg")),
    ("assets/tex/suv.jpg", include_bytes!("../assets/tex/suv.jpg")),
    ("assets/tex/tower.jpg", include_bytes!("../assets/tex/tower.jpg")),
    ("assets/tex/wheel.jpg", include_bytes!("../assets/tex/wheel.jpg")),
    ("assets/tex/window.jpg", include_bytes!("../assets/tex/window.jpg")),
    ("assets/tex/window2.jpg", include_bytes!("../assets/tex/window2.jpg")),
];

fn extract_sources(dir: Option<&str>) {
    match dir {
        Some(dir) => {
            let write = |name: &str, body: &[u8]| {
                let path = std::path::Path::new(dir).join(name);
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(&path, body).is_ok() {
                    println!("{}", path.display());
                }
            };
            for &(name, body) in SRC_FILES { write(name, body.as_bytes()); }
            for &(name, body) in SRC_ASSETS { write(name, body); }
            println!("Исходники и встроенные ассеты FGA извлечены в {}", dir);
        }
        None => {
            println!("FGA {} — исходники: {}, встроенных ассетов: {}\n", VERSION, SRC_FILES.len(), SRC_ASSETS.len());
            for (name, body) in SRC_FILES {
                println!("// ==================== {} ====================\n{}\n", name, body);
            }
        }
    }
}

fn parse_size(s: &str) -> (u32, u32) {
    let mut it = s.split('x');
    let w = it.next().and_then(|v| v.parse().ok()).unwrap_or(1280u32);
    let h = it.next().and_then(|v| v.parse().ok()).unwrap_or(720u32);
    (w.max(320), h.max(240))
}

fn run_shot(path: &str, mode: &str, size: (u32, u32), seed: u32) {
    let settings = Settings::default();
    let mut gpu = match Gpu::new(None, &settings, size) {
        Ok(gpu) => gpu,
        Err(error) => {
            eprintln!("Не удалось подготовить скриншот: {error}");
            return;
        }
    };
    let mut game = Game::new(&gpu.device, &gpu.queue, &mut gpu.renderer, &gpu.assets, seed);
    match mode {
        "play" | "pause" | "settings" | "controls" | "wanted" | "dead" | "radio" | "map" | "restaurant_map" | "restaurant" | "weapons" | "clothes" | "slots" | "confirm" | "character" | "cheats" | "interior" | "home" | "pool" | "ocean" | "horror" | "dealer" | "nuclear" | "police_air" => {
            game.start_new();
            game.mode = Mode::Play;
            for _ in 0..70 {
                game.update(1.0 / 60.0, &Input::default());
            }
            match mode {
                "pause" => game.mode = Mode::Pause,
                "settings" => {
                    game.overlay_from = Mode::Pause;
                    game.mode = Mode::Settings;
                }
                "controls" => {
                    game.overlay_from = Mode::Pause;
                    game.mode = Mode::Controls;
                }
                "wanted" => {
                    game.player.wanted.report(15.0);
                    game.overlay_from = Mode::Play;
                    game.mode = Mode::Wanted;
                }
                "dead" => {
                    game.player.hp = 0.0;
                    game.player.dead = true;
                    game.player.dead_t = 1.2;
                    game.mode = Mode::Dead;
                }
                "radio" => {
                    if let Some(index) = game.cars.iter().position(|car| car.alive && car.driver == Driver::None) {
                        let pos = game.cars[index].pos;
                        game.player.car = Some(index);
                        game.player.pos = pos;
                        game.cars[index].driver = Driver::Player;
                        if let Some(audio) = &mut game.audio {
                            audio.select_station(0);
                            audio.toggle();
                        }
                    }
                }
                "map" => {
                    game.overlay_from = Mode::Play;
                    game.mode = Mode::Map;
                    game.map.set_waypoint(game.player.pos + Vec3::new(34.0, 0.0, -22.0));
                }
                "restaurant_map" => {
                    game.overlay_from = Mode::Play;
                    game.mode = Mode::Map;
                    if let Some(place) = game.places.nearest(
                        game.player.pos.xz(),
                        |kind| kind == PlaceKind::Restaurant,
                    ) {
                        game.navigate_to(place);
                    }
                }
                "restaurant" => {
                    game.interior = None;
                    game.player.hunger = 30.0;
                    if let Some(place) = game.places.nearest(
                        game.player.pos.xz(),
                        |kind| kind == PlaceKind::Restaurant,
                    ) {
                        let x = place.door.x;
                        let z = place.door.y + 18.0;
                        game.player.pos = Vec3::new(
                            x,
                            game.world.ground_height(x, z),
                            z,
                        );
                    }
                    game.cam_yaw = PI;
                    game.camera(1.0);
                }
                "interior" => {
                    let place = game.places.places.iter().copied().find(|place| matches!(place.kind, PlaceKind::House | PlaceKind::Apartment | PlaceKind::Abandoned));
                    if let Some(place) = place {
                        let states = game.interior_states.get(&place.id).map(Vec::as_slice).unwrap_or(&[]);
                        game.interior = game.interior_catalog.enter(place, &game.collected_secrets, states);
                        game.player.pos = Vec3::new(0.0, 0.0, 5.0);
                        game.cam_yaw = std::f32::consts::PI;
                    }
                }
                "weapons" => {
                    game.mode = Mode::Shop(ShopKind::Weapons);
                    game.shop_sel = 4;
                }
                "clothes" => {
                    game.mode = Mode::Shop(ShopKind::Clothes);
                    game.shop_sel = 2;
                    game.wardrobe.grant(shops::ClothingItem::HoodieCharcoal);
                    let _ = game.wardrobe.equip(shops::ClothingItem::HoodieCharcoal);
                    game.wardrobe.set_hair(2, [0.12, 0.08, 0.05, 1.0]);
                }
                "home" => {
                    game.interior = None;
                    if let Some(home) = game.places.home(&game.world) {
                        game.player.pos = Vec3::new(
                            home.door.x,
                            game.world.ground_height(home.door.x, home.door.y),
                            home.door.y + 5.0,
                        );
                    }
                    game.cam_yaw = PI;
                    game.camera(1.0);
                }
                "pool" => {
                    game.interior = None;
                    if let Some(zone) = game.world.water.iter().find(|zone| zone.kind == world::WaterKind::Pool) {
                        let x = zone.bb.min.x - 3.0;
                        let z = (zone.bb.min.y + zone.bb.max.y) * 0.5;
                        game.player.pos = Vec3::new(x, game.world.ground_height(x, z) + 0.02, z);
                    }
                    game.cam_yaw = FRAC_PI_2;
                    game.camera(1.0);
                }
                "ocean" => {
                    game.interior = None;
                    if let Some(zone) = game.world.water.iter().find(|zone| zone.kind == world::WaterKind::Ocean) {
                        game.player.pos = Vec3::new(zone.bb.min.x + 10.0, zone.surface - 0.5, 0.0);
                        game.player.swimming = true;
                    }
                    game.cam_yaw = FRAC_PI_2;
                    game.camera(1.0);
                }
                "horror" => {
                    if let Some(place) = game.places.places.iter().copied().find(|place| place.kind == PlaceKind::HorrorHouse) {
                        let states = game.interior_states.get(&place.id).map(Vec::as_slice).unwrap_or(&[]);
                        game.interior = game.interior_catalog.enter(place, &game.collected_secrets, states);
                        if let Some(interior) = game.interior.as_mut() {
                            game.player.pos = interior.spawn_position();
                            for _ in 0..12 {
                                interior.update_horror(0.05, game.player.pos);
                            }
                        }
                    }
                    game.cam_yaw = PI;
                    game.camera(1.0);
                }
                "dealer" => {
                    game.mode = Mode::Shop(ShopKind::Dealership);
                    game.overlay_from = Mode::Play;
                    game.shop_sel = 0;
                }
                "nuclear" => {
                    game.mode = Mode::Shop(ShopKind::Nuclear);
                    game.overlay_from = Mode::Play;
                    game.shop_sel = 0;
                }
                "police_air" => {
                    game.interior = None;
                    game.player.pos = game.world.start;
                    game.player.wanted.report(15.0);
                    game.police.reconcile_air(5, game.player.pos);
                    for _ in 0..90 {
                        game.police.update_air(1.0 / 60.0, &game.world, game.player.pos, true);
                    }
                    game.cam.eye = game.player.pos + Vec3::new(85.0, 62.0, 85.0);
                    game.cam.target = game.player.pos + Vec3::Y * 12.0;
                    game.cam.fov = 58.0;
                }
                "slots" | "confirm" => {
                    for (i, slot) in game.slots.iter_mut().take(8).enumerate() {
                        slot.occupied = i != 3;
                        slot.name = if slot.occupied { format!("ИГРОК {}", i + 1) } else { "СВОБОДНЫЙ СЛОТ".to_owned() };
                        slot.money = 1200 + i as u32 * 750;
                        slot.play_time = 3600 + i as u32 * 420;
                    }
                    game.overlay_from = Mode::Menu;
                    game.mode = if mode == "confirm" { Mode::ConfirmSlot } else { Mode::Slots };
                    game.slot_new = mode == "confirm";
                    game.slot_sel = 0;
                    game.pending_slot = (mode == "confirm").then_some(1);
                }
                "character" => {
                    game.overlay_from = Mode::Menu;
                    game.mode = Mode::Character;
                    game.player_name = "КАРЛ ДЖОНСОН".to_owned();
                    game.name_edit = game.player_name.clone();
                    game.skin_sel = 2;
                }
                "cheats" => {
                    game.overlay_from = Mode::Menu;
                    game.mode = Mode::Cheats;
                    game.cheat_input = "FGA-ARSENAL".to_owned();
                    game.cheats.infinite_ammo = true;
                }
                _ => {}
            }
        }
        "intro" => {
            game.start_new();
            game.intro_t = 1.0;
        }
        _ => {
            for _ in 0..40 {
                game.update(1.0 / 60.0, &Input::default());
            }
        }
    }
    for _ in 0..40 {
        game.update(1.0 / 60.0, &Input::default());
    }
    gpu.renderer.ui.begin(size.0, size.1);
    game.draw_ui(&mut gpu.renderer.ui);
    gpu.renderer.scale = 1.0;
    let draw = game.build_draw(size.0 as f32 / size.1 as f32);
    let px = gpu.renderer.render_and_capture(&gpu.device, &gpu.queue, &draw, size);
    match image::save_buffer(path, &px, size.0, size.1, image::ColorType::Rgba8) {
        Ok(_) => println!("Скриншот сохранён: {}", path),
        Err(e) => println!("Не удалось сохранить скриншот: {}", e),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--src") {
        let dir = args.get(i + 1).map(|s| s.as_str()).filter(|s| !s.starts_with("--"));
        extract_sources(dir);
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--shot") {
        let path = args.get(i + 1).cloned().unwrap_or_else(|| "shot.png".to_string());
        let mut mode = "menu".to_string();
        if let Some(m) = args.iter().position(|a| a == "--mode") {
            if let Some(v) = args.get(m + 1) {
                mode = v.clone();
            }
        }
        let mut size = (1280u32, 720u32);
        if let Some(m) = args.iter().position(|a| a == "--size") {
            if let Some(v) = args.get(m + 1) {
                size = parse_size(v);
            }
        }
        let mut seed = 7u32;
        if let Some(m) = args.iter().position(|a| a == "--seed") {
            if let Some(v) = args.get(m + 1).and_then(|v| v.parse().ok()) {
                seed = v;
            }
        }
        run_shot(&path, &mode, size, seed);
        return;
    }

    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            eprintln!("Не удалось создать event loop: {error}");
            return;
        }
    };
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new();
    let _ = event_loop.run_app(&mut app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_shortcuts_include_a_restaurant_route() {
        assert!(MAP_DESTINATIONS
            .iter()
            .any(|(kind, label)| *kind == PlaceKind::Restaurant && *label == "РЕСТОРАН"));
    }
}
