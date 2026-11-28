#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct CheatState {
    pub infinite_ammo: bool,
    pub infinite_health: bool,
    pub flying_cars: bool,
    pub all_weapons: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheatEffect {
    InfiniteAmmo,
    InfiniteHealth,
    FlyingCars,
    AllWeapons,
}

impl CheatEffect {
    pub const ALL: [Self; 4] = [Self::InfiniteAmmo, Self::InfiniteHealth, Self::FlyingCars, Self::AllWeapons];

    pub fn code(self) -> &'static str {
        match self {
            Self::InfiniteAmmo => "FGA-INFINITE",
            Self::InfiniteHealth => "FGA-GODMODE",
            Self::FlyingCars => "FGA-FLYCARS",
            Self::AllWeapons => "FGA-ARSENAL",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::InfiniteAmmo => "Бесконечные патроны",
            Self::InfiniteHealth => "Бесконечное здоровье",
            Self::FlyingCars => "Летающие автомобили",
            Self::AllWeapons => "Все виды оружия",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        let normalized = code.trim().to_ascii_uppercase();
        Self::ALL.into_iter().find(|effect| effect.code() == normalized)
    }

    pub fn enabled(self, state: &CheatState) -> bool {
        match self {
            Self::InfiniteAmmo => state.infinite_ammo,
            Self::InfiniteHealth => state.infinite_health,
            Self::FlyingCars => state.flying_cars,
            Self::AllWeapons => state.all_weapons,
        }
    }

    pub fn apply(self, state: &mut CheatState) {
        match self {
            Self::InfiniteAmmo => state.infinite_ammo = true,
            Self::InfiniteHealth => state.infinite_health = true,
            Self::FlyingCars => state.flying_cars = true,
            Self::AllWeapons => state.all_weapons = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_case_insensitive_and_each_effect_is_independent() {
        let mut state = CheatState::default();
        for effect in CheatEffect::ALL {
            assert_eq!(CheatEffect::parse(&format!("  {}  ", effect.code().to_ascii_lowercase())), Some(effect));
            assert!(!effect.enabled(&state));
            effect.apply(&mut state);
            assert!(effect.enabled(&state));
        }
        assert!(CheatEffect::parse("FGA-UNKNOWN").is_none());
        let loaded: CheatState = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(loaded, state);
    }
}
