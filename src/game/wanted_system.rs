use serde::{Deserialize, Serialize};

const THRESHOLDS: [f32; 5] = [1.0, 3.0, 6.0, 10.0, 15.0];
const SEARCH_DELAY: f32 = 3.0;

/// Ground response is deliberately front-loaded at low stars, but five stars
/// floods the district instead of merely adding one more cruiser.
pub const GROUND_RESPONSE: [usize; 6] = [0, 2, 4, 6, 9, 12];
/// Air support starts at four stars. Five stars add a helicopter and two
/// planes, which can search independently while ground units close in.
pub const AIR_RESPONSE: [usize; 6] = [0, 0, 0, 0, 1, 3];
pub const HELICOPTER_RESPONSE: [usize; 6] = [0, 0, 0, 0, 1, 1];
pub const PLANE_RESPONSE: [usize; 6] = [0, 0, 0, 0, 0, 2];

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
        WantedSnapshot {
            heat: self.heat,
            unseen: self.unseen,
        }
    }

    pub fn restore(&mut self, snapshot: WantedSnapshot) {
        self.heat = if snapshot.heat.is_finite() {
            snapshot.heat.clamp(0.0, THRESHOLDS[4])
        } else {
            0.0
        };
        self.unseen = if snapshot.unseen.is_finite() {
            snapshot.unseen.max(0.0)
        } else {
            0.0
        };
    }

    pub fn report(&mut self, severity: f32) {
        if !severity.is_finite() {
            return;
        }
        self.heat = (self.heat + severity.max(0.0)).min(THRESHOLDS[4]);
        self.unseen = 0.0;
    }

    pub fn stars(&self) -> u8 {
        if !self.heat.is_finite() {
            return 0;
        }
        THRESHOLDS
            .iter()
            .take_while(|&&limit| self.heat >= limit)
            .count() as u8
    }

    pub fn searching(&self) -> bool {
        self.stars() > 0 && self.unseen >= SEARCH_DELAY
    }

    /// Desired active police cruisers, including units already chasing.
    pub fn desired_ground_units(&self) -> usize {
        GROUND_RESPONSE[self.stars() as usize]
    }

    /// Desired total air units. Ground and air budgets are independent.
    pub fn desired_air_units(&self) -> usize {
        AIR_RESPONSE[self.stars() as usize]
    }

    pub fn desired_helicopters(&self) -> usize {
        HELICOPTER_RESPONSE[self.stars() as usize]
    }

    pub fn desired_planes(&self) -> usize {
        PLANE_RESPONSE[self.stars() as usize]
    }

    /// A five-star search should put considerably more officers on foot.
    pub fn desired_officers(&self) -> usize {
        match self.stars() {
            0 => 0,
            1 => 2,
            2 => 4,
            3 => 8,
            4 => 14,
            _ => 24,
        }
    }

    pub fn update(&mut self, dt: f32, visible: bool) {
        if self.heat <= 0.0 || !dt.is_finite() {
            return;
        }
        let dt = dt.max(0.0);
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

        restored.restore(WantedSnapshot {
            heat: f32::NAN,
            unseen: f32::INFINITY,
        });
        assert_eq!(restored.snapshot(), WantedSnapshot::default());
        restored.restore(WantedSnapshot {
            heat: 999.0,
            unseen: -5.0,
        });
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

    #[test]
    fn response_budgets_scale_with_wanted_level() {
        let mut wanted = Wanted::default();
        assert_eq!(wanted.desired_ground_units(), 0);
        assert_eq!(wanted.desired_air_units(), 0);
        wanted.report(10.0);
        assert_eq!(wanted.stars(), 4);
        assert_eq!(wanted.desired_ground_units(), 9);
        assert_eq!(wanted.desired_helicopters(), 1);
        assert_eq!(wanted.desired_planes(), 0);
        wanted.report(5.0);
        assert_eq!(wanted.stars(), 5);
        assert_eq!(wanted.desired_ground_units(), 12);
        assert_eq!(wanted.desired_air_units(), 3);
        assert_eq!(wanted.desired_helicopters(), 1);
        assert_eq!(wanted.desired_planes(), 2);
        assert_eq!(wanted.desired_officers(), 24);
    }

    #[test]
    fn malformed_reports_and_time_do_not_corrupt_state() {
        let mut wanted = Wanted::default();
        wanted.report(f32::NAN);
        wanted.report(f32::INFINITY);
        wanted.report(-10.0);
        assert_eq!(wanted.stars(), 0);
        wanted.report(2.0);
        wanted.update(f32::NAN, false);
        wanted.update(-4.0, false);
        assert_eq!(wanted.stars(), 1);
        assert!(!wanted.searching());
    }
}
