use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use glam::Vec3;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::cheats::CheatState;
use super::controls::Bindings;
use super::interiors::InteriorNpcState;
use super::world::World;
use super::wanted_system::WantedSnapshot;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShopKind {
    Weapons,
    Clothes,
}

impl ShopKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Weapons => "ОРУЖЕЙНЫЙ МАГАЗИН",
            Self::Clothes => "МАГАЗИН ОДЕЖДЫ",
        }
    }
}

/// Street-level entrances of the marked weapon and clothing shops.
pub fn sites(world: &World) -> [(ShopKind, Vec3); 2] {
    let entrance = |kind: u8, fallback: Vec3| {
        world.buildings.iter().find(|building| building.kind == kind)
            .map(|building| Vec3::new(building.door.x, world.ground_height(building.door.x, building.door.y), building.door.y + 2.5))
            .unwrap_or(fallback)
    };
    [
        (ShopKind::Weapons, entrance(7, Vec3::new(250.0, 0.12, 120.0))),
        (ShopKind::Clothes, entrance(8, Vec3::new(10.0, 0.12, 50.0))),
    ]
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum WeaponId {
    Pistol = 1,
    Smg = 2,
    Shotgun = 3,
    Rifle = 4,
}

impl WeaponId {
    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            1 => Some(Self::Pistol),
            2 => Some(Self::Smg),
            3 => Some(Self::Shotgun),
            4 => Some(Self::Rifle),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WeaponAction {
    Unlock(WeaponId),
    RefillAmmo,
    Armor,
}

#[derive(Clone, Copy, Debug)]
pub struct WeaponOffer {
    pub action: WeaponAction,
    pub name: &'static str,
    pub price: u32,
}

impl WeaponOffer {
    const fn new(action: WeaponAction, name: &'static str, price: u32) -> Self {
        Self { action, name, price }
    }
}

pub const WEAPONS_CATALOG: [WeaponOffer; 6] = [
    WeaponOffer::new(WeaponAction::Unlock(WeaponId::Pistol), "Пистолет", 150),
    WeaponOffer::new(WeaponAction::Unlock(WeaponId::Smg), "ПП «Оса»", 400),
    WeaponOffer::new(WeaponAction::Unlock(WeaponId::Shotgun), "Дробовик", 600),
    WeaponOffer::new(WeaponAction::Unlock(WeaponId::Rifle), "Винтовка", 850),
    WeaponOffer::new(WeaponAction::RefillAmmo, "Пополнить патроны", 60),
    WeaponOffer::new(WeaponAction::Armor, "Бронежилет", 110),
];

impl WeaponAction {
    pub fn offer(self) -> &'static WeaponOffer {
        let index = match self {
            Self::Unlock(weapon) => weapon.index() - 1,
            Self::RefillAmmo => 4,
            Self::Armor => 5,
        };
        &WEAPONS_CATALOG[index]
    }
}

/// Borrow the existing player fields; ammo capacities apply to the equipped gun only.
pub struct WeaponShopState<'a> {
    pub owned: &'a mut [bool; 5],
    pub mag: &'a mut [u32; 5],
    pub reserve: &'a mut [u32; 5],
    pub armor: &'a mut f32,
    pub equipped: Option<WeaponId>,
    pub mag_capacity: u32,
    pub reserve_capacity: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PurchaseError {
    InsufficientFunds { price: u32, available: u32 },
    AlreadyOwned,
    NotOwned,
    NoGunEquipped,
    AlreadyFull,
}

impl PurchaseError {
    pub fn message(self) -> &'static str {
        match self {
            Self::InsufficientFunds { .. } => "Недостаточно денег",
            Self::AlreadyOwned => "Уже куплено или экипировано",
            Self::NotOwned => "Сначала купите этот предмет",
            Self::NoGunEquipped => "Возьмите оружие перед пополнением",
            Self::AlreadyFull => "Уже полностью пополнено",
        }
    }
}

fn charge(wallet: &mut u32, price: u32) -> Result<(), PurchaseError> {
    *wallet = wallet.checked_sub(price).ok_or(PurchaseError::InsufficientFunds {
        price,
        available: *wallet,
    })?;
    Ok(())
}

/// Unlocks change ownership only. Refill tops up the equipped gun; armor fills to 100.
/// Rejected transactions leave the wallet and player fields unchanged.
pub fn buy_weapon(
    action: WeaponAction,
    wallet: &mut u32,
    state: &mut WeaponShopState<'_>,
) -> Result<(), PurchaseError> {
    let price = action.offer().price;
    match action {
        WeaponAction::Unlock(weapon) => {
            let owned = &mut state.owned[weapon.index()];
            if *owned {
                return Err(PurchaseError::AlreadyOwned);
            }
            charge(wallet, price)?;
            *owned = true;
        }
        WeaponAction::RefillAmmo => {
            let index = state.equipped.ok_or(PurchaseError::NoGunEquipped)?.index();
            if !state.owned[index] {
                return Err(PurchaseError::NotOwned);
            }
            let mag = &mut state.mag[index];
            let reserve = &mut state.reserve[index];
            if *mag >= state.mag_capacity && *reserve >= state.reserve_capacity {
                return Err(PurchaseError::AlreadyFull);
            }
            charge(wallet, price)?;
            *mag = (*mag).max(state.mag_capacity);
            *reserve = (*reserve).max(state.reserve_capacity);
        }
        WeaponAction::Armor => {
            if *state.armor >= 100.0 {
                return Err(PurchaseError::AlreadyFull);
            }
            charge(wallet, price)?;
            *state.armor = 100.0;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClothingItem {
    TeeBlue,
    TeeCream,
    HoodieCharcoal,
    HoodieWine,
    JeansIndigo,
    JeansBlack,
    CargoOlive,
    CargoSand,
    NoHat,
    BaseballCapRed,
    BaseballCapNavy,
    FlatCapBrown,
    FlatCapGray,
    SkinPorcelain,
    SkinPeach,
    SkinTan,
    SkinUmber,
    SkinEbony,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClothingSlot {
    Top,
    Bottom,
    Hat,
    Skin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClothingStyle {
    Tee,
    Hoodie,
    Jeans,
    Cargo,
    NoHat,
    BaseballCap,
    FlatCap,
    Skin,
}

impl ClothingStyle {
    pub const fn slot(self) -> ClothingSlot {
        match self {
            Self::Tee | Self::Hoodie => ClothingSlot::Top,
            Self::Jeans | Self::Cargo => ClothingSlot::Bottom,
            Self::NoHat | Self::BaseballCap | Self::FlatCap => ClothingSlot::Hat,
            Self::Skin => ClothingSlot::Skin,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ClothingOffer {
    pub item: ClothingItem,
    pub name: &'static str,
    pub price: u32,
    pub style: ClothingStyle,
    /// Packed sRGB 0xRRGGBB; None means no hat mesh.
    pub srgb: Option<u32>,
}

impl ClothingOffer {
    const fn new(
        item: ClothingItem,
        name: &'static str,
        price: u32,
        style: ClothingStyle,
        srgb: Option<u32>,
    ) -> Self {
        Self { item, name, price, style, srgb }
    }
}

pub const CLOTHES_CATALOG: [ClothingOffer; 18] = {
    use ClothingItem as I;
    use ClothingStyle as S;
    [
        ClothingOffer::new(I::TeeBlue, "Синяя футболка", 0, S::Tee, Some(0x3a5f8a)),
        ClothingOffer::new(I::TeeCream, "Кремовая футболка", 25, S::Tee, Some(0xe3d4b0)),
        ClothingOffer::new(I::HoodieCharcoal, "Графитовое худи", 65, S::Hoodie, Some(0x343840)),
        ClothingOffer::new(I::HoodieWine, "Бордовое худи", 65, S::Hoodie, Some(0x863b4c)),
        ClothingOffer::new(I::JeansIndigo, "Синие джинсы", 0, S::Jeans, Some(0x303f59)),
        ClothingOffer::new(I::JeansBlack, "Чёрные джинсы", 35, S::Jeans, Some(0x242629)),
        ClothingOffer::new(I::CargoOlive, "Оливковые карго", 55, S::Cargo, Some(0x666947)),
        ClothingOffer::new(I::CargoSand, "Песочные карго", 55, S::Cargo, Some(0xaa9271)),
        ClothingOffer::new(I::NoHat, "Без головного убора", 0, S::NoHat, None),
        ClothingOffer::new(I::BaseballCapRed, "Красная бейсболка", 30, S::BaseballCap, Some(0xa73539)),
        ClothingOffer::new(I::BaseballCapNavy, "Синяя бейсболка", 30, S::BaseballCap, Some(0x243e65)),
        ClothingOffer::new(I::FlatCapBrown, "Коричневая кепка", 40, S::FlatCap, Some(0x6e4c36)),
        ClothingOffer::new(I::FlatCapGray, "Серая кепка", 40, S::FlatCap, Some(0x676970)),
        ClothingOffer::new(I::SkinPorcelain, "Кожа: фарфоровая", 0, S::Skin, Some(0xf2cebd)),
        ClothingOffer::new(I::SkinPeach, "Кожа: персиковая", 0, S::Skin, Some(0xe4af8b)),
        ClothingOffer::new(I::SkinTan, "Кожа: загорелая", 0, S::Skin, Some(0xc79975)),
        ClothingOffer::new(I::SkinUmber, "Кожа: смуглая", 0, S::Skin, Some(0x966246)),
        ClothingOffer::new(I::SkinEbony, "Кожа: тёмная", 0, S::Skin, Some(0x613e30)),
    ]
};

impl ClothingItem {
    pub fn offer(self) -> &'static ClothingOffer {
        let index = match self {
            Self::TeeBlue => 0, Self::TeeCream => 1, Self::HoodieCharcoal => 2, Self::HoodieWine => 3,
            Self::JeansIndigo => 4, Self::JeansBlack => 5, Self::CargoOlive => 6, Self::CargoSand => 7,
            Self::NoHat => 8, Self::BaseballCapRed => 9, Self::BaseballCapNavy => 10,
            Self::FlatCapBrown => 11, Self::FlatCapGray => 12, Self::SkinPorcelain => 13,
            Self::SkinPeach => 14, Self::SkinTan => 15, Self::SkinUmber => 16, Self::SkinEbony => 17,
        };
        &CLOTHES_CATALOG[index]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outfit {
    pub top: ClothingItem,
    pub bottom: ClothingItem,
    pub hat: ClothingItem,
    pub skin: ClothingItem,
}

impl Default for Outfit {
    fn default() -> Self {
        Self {
            top: ClothingItem::TeeBlue,
            bottom: ClothingItem::JeansIndigo,
            hat: ClothingItem::NoHat,
            skin: ClothingItem::SkinTan,
        }
    }
}

impl Outfit {
    pub fn item(self, slot: ClothingSlot) -> ClothingItem {
        match slot {
            ClothingSlot::Top => self.top,
            ClothingSlot::Bottom => self.bottom,
            ClothingSlot::Hat => self.hat,
            ClothingSlot::Skin => self.skin,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wardrobe {
    owned: Vec<ClothingItem>, // Paid items only; free choices are always available.
    equipped: Outfit,
}

impl Wardrobe {
    pub fn owns(&self, item: ClothingItem) -> bool {
        item.offer().price == 0 || self.owned.contains(&item)
    }

    pub fn owned(&self) -> impl Iterator<Item = ClothingItem> + '_ {
        CLOTHES_CATALOG.iter().map(|offer| offer.item).filter(|&item| self.owns(item))
    }

    /// Invalid slot selections or unowned equipped items in a hand-edited save use defaults.
    pub fn equipped(&self) -> Outfit {
        let defaults = Outfit::default();
        let equipped = |slot| {
            let item = self.equipped.item(slot);
            if item.offer().style.slot() == slot && self.owns(item) {
                item
            } else {
                defaults.item(slot)
            }
        };
        Outfit {
            top: equipped(ClothingSlot::Top),
            bottom: equipped(ClothingSlot::Bottom),
            hat: equipped(ClothingSlot::Hat),
            skin: equipped(ClothingSlot::Skin),
        }
    }

    pub fn grant(&mut self, item: ClothingItem) {
        if !self.owns(item) { self.owned.push(item); }
    }

    /// Buys ownership only; use equip to change the active outfit.
    pub fn buy(&mut self, item: ClothingItem, wallet: &mut u32) -> Result<(), PurchaseError> {
        if self.owns(item) {
            return Err(PurchaseError::AlreadyOwned);
        }
        charge(wallet, item.offer().price)?;
        self.owned.push(item);
        Ok(())
    }

    pub fn equip(&mut self, item: ClothingItem) -> Result<(), PurchaseError> {
        if !self.owns(item) {
            return Err(PurchaseError::NotOwned);
        }
        match item.offer().style.slot() {
            ClothingSlot::Top => self.equipped.top = item,
            ClothingSlot::Bottom => self.equipped.bottom = item,
            ClothingSlot::Hat => self.equipped.hat = item,
            ClothingSlot::Skin => self.equipped.skin = item,
        }
        Ok(())
    }
}

/// Serializable subset of the game's settings, independent of live UI state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedSettings {
    pub preset: usize,
    pub renderscale: f32,
    pub fullscreen: bool,
    pub vsync: bool,
    pub sens: f32,
    pub volumes: [f32; 3],
    pub bindings: Bindings,
}

impl Default for SavedSettings {
    fn default() -> Self {
        Self { preset: 2, renderscale: 0.85, fullscreen: false, vsync: true, sens: 0.0022, volumes: [0.35, 0.55, 0.65], bindings: Bindings::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub money: u32,
    pub weapon_owned: [bool; 5],
    pub mag: [u32; 5],
    pub reserve: [u32; 5],
    pub wardrobe: Wardrobe,
    pub radio_station: Option<usize>,
    /// Named progression levels; identifiers and ranges are defined by the game.
    pub levels: BTreeMap<String, u32>,
    pub settings: SavedSettings,
    pub player_name: String,
    pub health: f32,
    pub armor: f32,
    pub position: [f32; 3],
    pub yaw: f32,
    pub wanted: WantedSnapshot,
    pub cheats: CheatState,
    pub collected_secrets: BTreeMap<usize, bool>,
    pub interior_states: BTreeMap<usize, Vec<InteriorNpcState>>,
    pub saved_at: u64,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            money: 240,
            weapon_owned: [true, true, false, false, false],
            mag: [0, 12, 0, 0, 0],
            reserve: [0, 30, 0, 0, 0],
            wardrobe: Wardrobe::default(),
            radio_station: None,
            levels: BTreeMap::new(),
            settings: SavedSettings::default(),
            player_name: "КАРЛ ДЖОНСОН".to_owned(),
            health: 100.0,
            armor: 0.0,
            position: [0.0, 0.0, -6.0],
            yaw: 0.0,
            wanted: WantedSnapshot::default(),
            cheats: CheatState::default(),
            collected_secrets: BTreeMap::new(),
            interior_states: BTreeMap::new(),
            saved_at: 0,
        }
    }
}

#[derive(Debug)]
pub enum SaveError {
    Io(io::Error),
    Json(serde_json::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "save file I/O: {err}"),
            Self::Json(err) => write!(f, "save JSON: {err}"),
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Json(err) => Some(err),
        }
    }
}

pub fn default_save_path() -> PathBuf {
    if let Some(dir) = env::var_os("LOCALAPPDATA").filter(|dir| !dir.is_empty()) {
        PathBuf::from(dir).join("FGA").join("profile.json")
    } else {
        env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join("fga-profile.json")
    }
}

pub const SAVE_SLOTS: usize = 20;

pub fn slot_path(slot: u8) -> PathBuf {
    default_save_path().with_file_name(format!("slot-{:02}.json", slot.clamp(1, SAVE_SLOTS as u8)))
}

pub fn load_slot(slot: u8) -> Result<Profile, SaveError> {
    load(slot_path(slot))
}

pub fn save_slot(slot: u8, profile: &Profile) -> Result<(), SaveError> {
    save(slot_path(slot), profile)
}

pub fn first_save() -> Result<(u8, Profile), SaveError> {
    for slot in 1..=SAVE_SLOTS as u8 {
        match load_slot(slot) {
            Ok(profile) => return Ok((slot, profile)),
            Err(SaveError::Io(err)) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    load::<Profile>(default_save_path()).map(|profile| (1, profile))
}

#[derive(Clone, Debug)]
pub struct SlotInfo {
    pub slot: u8,
    pub occupied: bool,
    pub name: String,
    pub money: u32,
    pub play_time: u32,
}

pub fn slot_info(slot: u8) -> SlotInfo {
    match load_slot(slot) {
        Ok(profile) => SlotInfo {
            slot,
            occupied: true,
            name: profile.player_name,
            money: profile.money,
            play_time: profile.levels.get("play_time_seconds").copied().unwrap_or(0),
        },
        Err(_) => SlotInfo { slot, occupied: false, name: "СВОБОДНЫЙ СЛОТ".to_owned(), money: 0, play_time: 0 },
    }
}

pub fn timestamp() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_secs()).unwrap_or(0)
}

/// Missing/unreadable files return Io; invalid JSON or schema returns Json.
pub fn load<T: DeserializeOwned>(path: impl AsRef<Path>) -> Result<T, SaveError> {
    let bytes = fs::read(path).map_err(SaveError::Io)?;
    serde_json::from_slice(&bytes).map_err(SaveError::Json)
}

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn temp_name() -> String {
    let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!(".fga-save-{}-{seq}.tmp", std::process::id())
}

/// Writes and syncs a sibling file, then replaces the target with a same-filesystem rename.
/// No truncate/delete fallback is used if replacement is unsupported or fails.
pub fn save<T: Serialize + ?Sized>(path: impl AsRef<Path>, value: &T) -> Result<(), SaveError> {
    let bytes = serde_json::to_vec_pretty(value).map_err(SaveError::Json)?;
    replace_file(path.as_ref(), &bytes).map_err(SaveError::Io)
}

fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let filename = path.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "save path must name a file")
    })?;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    for _ in 0..128 {
        let name = temp_name();
        // Never open the destination as our temp file, even if the caller chose a temp-like name.
        if filename.to_string_lossy().eq_ignore_ascii_case(&name) {
            continue;
        }
        let tmp = parent.join(name);
        let mut file = match OpenOptions::new().create_new(true).write(true).open(&tmp) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        };
        let written = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file); // Windows needs the writer closed before rename.
        let result = written.and_then(|_| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "no unused save temp filename"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::controls::Action;
    use winit::keyboard::KeyCode;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            loop {
                let path = env::temp_dir().join(temp_name());
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(err) => panic!("cannot make test directory: {err}"),
                }
            }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn wardrobe_only_charges_for_new_owned_items_and_equips_by_slot() {
        let mut wardrobe = Wardrobe::default();
        let item = ClothingItem::HoodieWine;
        let mut money = item.offer().price - 1;
        assert_eq!(wardrobe.equip(item), Err(PurchaseError::NotOwned));
        assert!(matches!(wardrobe.buy(item, &mut money), Err(PurchaseError::InsufficientFunds { .. })));
        assert!(!wardrobe.owns(item));
        assert_eq!(money, item.offer().price - 1);
        money += 1;
        wardrobe.buy(item, &mut money).unwrap();
        assert_eq!(wardrobe.equipped(), Outfit::default());
        assert_eq!(wardrobe.buy(item, &mut money), Err(PurchaseError::AlreadyOwned));
        wardrobe.equip(item).unwrap();
        wardrobe.equip(ClothingItem::SkinEbony).unwrap();
        assert_eq!(wardrobe.equipped().top, item);
        assert_eq!(wardrobe.equipped().skin, ClothingItem::SkinEbony);
        assert_eq!(wardrobe.equipped().bottom, Outfit::default().bottom);
        assert!(wardrobe.owned().any(|owned| owned == item));
        assert_eq!(money, 0);
    }

    #[test]
    fn weapon_purchases_validate_before_charging() {
        let mut owned = [true, true, false, false, false];
        let mut mag = [0, 7, 0, 0, 0];
        let mut reserve = [0; 5];
        let mut armor = 20.0;
        let mut state = WeaponShopState {
            owned: &mut owned, mag: &mut mag, reserve: &mut reserve, armor: &mut armor,
            equipped: Some(WeaponId::Shotgun), mag_capacity: 8, reserve_capacity: 32,
        };
        let ammo = WeaponAction::RefillAmmo;
        let unlock = WeaponAction::Unlock(WeaponId::Shotgun);
        let vest = WeaponAction::Armor;
        let mut money = unlock.offer().price + ammo.offer().price + vest.offer().price;
        assert_eq!(buy_weapon(ammo, &mut money, &mut state), Err(PurchaseError::NotOwned));
        buy_weapon(unlock, &mut money, &mut state).unwrap();
        assert_eq!(buy_weapon(unlock, &mut money, &mut state), Err(PurchaseError::AlreadyOwned));
        buy_weapon(ammo, &mut money, &mut state).unwrap();
        assert_eq!(buy_weapon(ammo, &mut money, &mut state), Err(PurchaseError::AlreadyFull));
        buy_weapon(vest, &mut money, &mut state).unwrap();
        assert_eq!(buy_weapon(vest, &mut money, &mut state), Err(PurchaseError::AlreadyFull));
        assert_eq!(money, 0);
        assert_eq!(owned, [true, true, false, true, false]);
        assert_eq!(mag, [0, 7, 0, 8, 0]);
        assert_eq!(reserve, [0, 0, 0, 32, 0]);
        assert_eq!(armor, 100.0);
    }

    #[test]
    fn profile_round_trips_and_replaces_an_existing_save() {
        let dir = TestDir::new();
        let path = dir.0.join("nested").join("profile.json");
        let mut profile = Profile::default();
        save(&path, &profile).unwrap();
        assert_eq!(load::<Profile>(&path).unwrap(), profile);

        profile.wardrobe.buy(ClothingItem::FlatCapBrown, &mut profile.money).unwrap();
        profile.wardrobe.equip(ClothingItem::FlatCapBrown).unwrap();
        profile.weapon_owned[WeaponId::Smg.index()] = true;
        profile.reserve[WeaponId::Smg.index()] = 90;
        profile.radio_station = Some(2);
        profile.levels.insert("driving".into(), 3);
        profile.settings.fullscreen = true;
        profile.interior_states.insert(7, vec![InteriorNpcState { health: 41.0, dead: false, robbed: true, death_time: 0.0 }]);
        save(&path, &profile).unwrap();
        assert_eq!(load::<Profile>(&path).unwrap(), profile);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn legacy_profile_without_interior_state_still_loads() {
        let mut value = serde_json::to_value(Profile::default()).unwrap();
        value.as_object_mut().unwrap().remove("interior_states");
        let profile: Profile = serde_json::from_value(value).unwrap();
        assert!(profile.interior_states.is_empty());
    }

    #[test]
    fn exactly_twenty_slots_round_trip_and_legacy_profile_is_fallback() {
        struct SaveDir(Option<std::ffi::OsString>);
        impl Drop for SaveDir {
            fn drop(&mut self) {
                if let Some(previous) = &self.0 {
                    env::set_var("LOCALAPPDATA", previous);
                } else {
                    env::remove_var("LOCALAPPDATA");
                }
            }
        }

        static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _lock = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let dir = TestDir::new();
        let previous = env::var_os("LOCALAPPDATA");
        let _restore = SaveDir(previous);
        env::set_var("LOCALAPPDATA", &dir.0);

        let paths: Vec<PathBuf> = (1..=SAVE_SLOTS as u8).map(slot_path).collect();
        assert_eq!(paths.len(), 20);
        assert_eq!(paths[0].file_name().and_then(|name| name.to_str()), Some("slot-01.json"));
        assert_eq!(paths[19].file_name().and_then(|name| name.to_str()), Some("slot-20.json"));
        assert_eq!(slot_path(0), paths[0]);
        assert_eq!(slot_path(21), paths[19]);

        let mut profile = Profile::default();
        profile.player_name = "ТЕСТ СЛОТА".to_owned();
        profile.money = 4321;
        profile.settings.bindings.set(Action::Interact, KeyCode::KeyZ);
        save_slot(20, &profile).unwrap();
        assert_eq!(load_slot(20).unwrap(), profile);
        assert_eq!(first_save().unwrap(), (20, profile.clone()));

        fs::remove_file(&paths[19]).unwrap();
        save(default_save_path(), &profile).unwrap();
        assert_eq!(first_save().unwrap(), (1, profile.clone()));

        save_slot(1, &profile).unwrap();
        fs::write(&paths[1], "{").unwrap();
        assert_eq!(first_save().unwrap(), (1, profile.clone()));
        fs::remove_file(&paths[0]).unwrap();
        assert!(matches!(first_save(), Err(SaveError::Json(_))));
    }

    #[test]
    fn load_distinguishes_missing_file_from_bad_json() {
        let dir = TestDir::new();
        let path = dir.0.join("profile.json");
        assert!(matches!(load::<Profile>(&path), Err(SaveError::Io(err)) if err.kind() == io::ErrorKind::NotFound));
        for bad in ["{", r#"{"mag": [1]}"#] {
            fs::write(&path, bad).unwrap();
            assert!(matches!(load::<Profile>(&path), Err(SaveError::Json(_))));
        }
    }

    #[test]
    fn failed_save_preserves_destination_and_cleans_up_temp_file() {
        struct Unserializable;
        impl Serialize for Unserializable {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("test serialization failure"))
            }
        }

        let dir = TestDir::new();
        let path = dir.0.join("profile.json");
        fs::write(&path, b"original").unwrap();
        assert!(matches!(save(&path, &Unserializable), Err(SaveError::Json(_))));
        assert_eq!(fs::read(&path).unwrap(), b"original");

        let occupied = dir.0.join("occupied");
        fs::create_dir(&occupied).unwrap();
        fs::write(occupied.join("keep"), b"keep").unwrap();
        assert!(matches!(save(&occupied, &Profile::default()), Err(SaveError::Io(_))));
        assert_eq!(fs::read(occupied.join("keep")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }
}
