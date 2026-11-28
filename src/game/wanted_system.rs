use serde::{Deserialize, Serialize};

const THRESHOLDS: [f32; 5] = [1.0, 3.0, 6.0, 10.0, 15.0];
const SEARCH_DELAY: f32 = 3.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WantedSnapshot {
    pub heat: f32,
    pub unseen: f32,
}

#[derive(Default)]
pub struct Wanted {
    heat: f32,
    unseen: f32,
}

impl Wanted {
    pub fn snapshot(&self) -> WantedSnapshot {
        WantedSnapshot { heat: self.heat, unseen: self.unseen }
    }

    pub fn restore(&mut self, snapshot: WantedSnapshot) {
        self.heat = if snapshot.heat.is_finite() { snapshot.heat.clamp(0.0, THRESHOLDS[4]) } else { 0.0 };
        self.unseen = if snapshot.unseen.is_finite() { snapshot.unseen.max(0.0) } else { 0.0 };
    }

    pub fn report(&mut self, severity: f32) {
        self.heat = (self.heat + severity).min(THRESHOLDS[4]);
        self.unseen = 0.0;
    }

    pub fn stars(&self) -> u8 {
        THRESHOLDS.iter().take_while(|&&limit| self.heat >= limit).count() as u8
    }

    pub fn searching(&self) -> bool {
        self.stars() > 0 && self.unseen >= SEARCH_DELAY
    }

    pub fn update(&mut self, dt: f32, visible: bool) {
        if self.heat <= 0.0 {
            return;
        }
        if visible {
            self.unseen = 0.0;
        } else {
            self.unseen += dt;
            if self.stars() == 0 {
                self.heat = (self.heat - dt * 0.08).max(0.0);
            } else if self.unseen >= 13.0 + (self.stars() as f32 - 1.0) * 3.0 {
                *self = Self::default();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_restores_valid_state_and_rejects_invalid_numbers() {
        let mut wanted = Wanted::default();
        wanted.report(7.5);
        wanted.update(4.0, false);
        let snapshot = wanted.snapshot();
        let json = serde_json::to_string(&snapshot).unwrap();
        let loaded: WantedSnapshot = serde_json::from_str(&json).unwrap();
        let mut restored = Wanted::default();
        restored.restore(loaded);
        assert_eq!(restored.snapshot(), snapshot);
        assert_eq!(restored.stars(), 3);
        assert!(restored.searching());

        restored.restore(WantedSnapshot { heat: f32::NAN, unseen: f32::INFINITY });
        assert_eq!(restored.snapshot(), WantedSnapshot::default());
        restored.restore(WantedSnapshot { heat: 999.0, unseen: -5.0 });
        assert_eq!(restored.stars(), 5);
        assert!(!restored.searching());
    }

    #[test]
    fn escalates_to_five_and_resets_only_after_losing_sight() {
        let mut wanted = Wanted::default();
        for (i, increment) in [1.0, 2.0, 3.0, 4.0, 5.0].into_iter().enumerate() {
            wanted.report(increment);
            assert_eq!(wanted.stars(), i as u8 + 1);
        }
        wanted.update(4.0, false);
        assert!(wanted.searching());
        wanted.update(40.0, true);
        assert!(!wanted.searching());
        assert_eq!(wanted.stars(), 5);
        wanted.update(25.0, false);
        assert_eq!(wanted.stars(), 0);
    }
}
