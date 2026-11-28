//! Side jobs. Game supplies vehicle snapshots, renders markers, and applies events.

use glam::{Vec2, Vec3};

use super::car::Car;
use super::world::{block_center, road_center, World, ROAD_W};

const STOP_SPEED: f32 = 1.6; // m/s
const TAXI_SAFE_SPEED: f32 = 16.0;
const TAXI_TIME: f32 = 55.0;
const COURIER_TIME: f32 = 120.0;
const TRANSFER_TIME: f32 = 70.0;
const TAXI_RADIUS: f32 = 6.0;
const COURIER_RADIUS: f32 = 5.0;
const GARAGE_RADIUS: f32 = 6.0;
const TRANSFER_HEAT: f32 = 1.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Taxi,
    Courier,
    Transfer,
}

impl JobKind {
    pub const ALL: [Self; 3] = [Self::Taxi, Self::Courier, Self::Transfer];

    pub fn title(self) -> &'static str {
        match self {
            Self::Taxi => "Такси",
            Self::Courier => "Курьер",
            Self::Transfer => "Перегон",
        }
    }
}

/// `index` is the slot in Game's car array. Game must change `generation` on
/// each replacement, including when a slot is recycled within the same frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarId {
    pub index: usize,
    pub generation: u64,
}

/// Live, non-wrecked vehicle snapshot. `speed` is in m/s, not km/h.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JobCar {
    pub id: CarId,
    pub pos: Vec3,
    pub health: f32,
    pub max_health: f32,
    pub speed: f32,
}

impl JobCar {
    pub fn from_car(id: CarId, car: &Car) -> Option<Self> {
        let state = Self {
            id,
            pos: car.pos,
            health: car.health,
            max_health: car.max_health,
            speed: car.vel.length(),
        };
        (car.alive && !car.wrecked && state.valid()).then_some(state)
    }

    fn valid(self) -> bool {
        self.pos.is_finite()
            && self.health.is_finite()
            && self.health > 0.0
            && self.max_health.is_finite()
            && self.max_health > 0.0
            && self.speed.is_finite()
            && self.speed >= 0.0
    }

    fn condition(self) -> f32 {
        (self.health / self.max_health).min(1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStartError {
    Busy,
    NeedCar,
    NeedTransferCar,
}

impl JobStartError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Busy => "Заказ уже выполняется",
            Self::NeedCar => "Для работы в такси нужна исправная машина",
            Self::NeedTransferCar => "Машина для перегона недоступна",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Started,
    Progress,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JobEvent {
    pub kind: JobKind,
    pub status: JobStatus,
    /// Add this payout once. Courier checkpoints pay immediately, even on an unfinished run.
    pub reward: u32,
    /// Pass positive values to `Player::crime` once.
    pub extra_heat: f32,
    pub toast: &'static str,
    /// Stop reserving this exact car (verify generation); do not despawn it automatically.
    pub release_car: Option<CarId>,
}

impl JobEvent {
    fn new(kind: JobKind, status: JobStatus, toast: &'static str) -> Self {
        Self { kind, status, reward: 0, extra_heat: 0.0, toast, release_car: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStage {
    TaxiPickup,
    TaxiDropoff,
    Courier { checkpoint: u8, total: u8, stop: bool },
    TransferPickup,
    TransferDropoff,
}

impl JobStage {
    pub fn instruction(self) -> &'static str {
        match self {
            Self::TaxiPickup => "Остановитесь у пассажира",
            Self::TaxiDropoff => "Довезите пассажира до метки и остановитесь",
            Self::Courier { stop: true, .. } => "Остановитесь у метки или подойдите пешком",
            Self::Courier { stop: false, .. } => "Пройдите или проедьте через метку",
            Self::TransferPickup => "Сядьте в отмеченную машину",
            Self::TransferDropoff => "Остановите отмеченную машину у гаража",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JobInfo {
    pub kind: JobKind,
    pub stage: JobStage,
    pub destination: Vec3,
    pub time_left: f32,
}

#[derive(Clone, Copy)]
struct Checkpoint {
    pos: Vec3,
    stop: bool,
    reward: u32,
    toast: &'static str,
}

struct Sites {
    public: [Vec3; 3],
    passenger: Vec3,
    taxi_pickup: Vec3,
    taxi_dropoff: Vec3,
    courier: [Checkpoint; 4],
    transfer_pickup: Vec3,
    transfer_dropoff: Vec3,
}

impl Sites {
    fn new(garage: Vec3, ground_height: impl Fn(f32, f32) -> f32) -> Self {
        // Public markers and passenger use the outer 1.5 m of sidewalks, between
        // lamp columns. All car markers use the road, well clear of block footprints.
        let at = |x, z| Vec3::new(x, ground_height(x, z), z);
        let (r2, r3, r4) = (road_center(2), road_center(3), road_center(4));
        let (b2, b3, b4) = (block_center(2), block_center(3), block_center(4));
        let curb = ROAD_W * 0.5 + 1.5;
        let passenger_z = b2 - 12.0;
        Self {
            public: [at(r3 + curb, b3 - 12.0), at(r3 - curb, b3 + 12.0), at(b3 - 12.0, r4 - curb)],
            passenger: at(r3 + curb, passenger_z),
            taxi_pickup: at(r3 + 4.0, passenger_z),
            taxi_dropoff: at(b4, r3 - 4.0),
            courier: [
                Checkpoint { pos: at(r3 + 4.0, r3 + 16.0), stop: false, reward: 35, toast: "Курьер: точка 1/4" },
                Checkpoint { pos: at(b3 - 12.0, r3 + 4.0), stop: true, reward: 55, toast: "Курьер: точка 2/4" },
                Checkpoint { pos: at(r4 - 4.0, b3 + 12.0), stop: false, reward: 80, toast: "Курьер: точка 3/4" },
                Checkpoint { pos: at(b3 - 24.0, r4 - 4.0), stop: true, reward: 130, toast: "Все посылки доставлены" },
            ],
            // Mid-block on the quieter side of the road, away from fixed parked cars.
            transfer_pickup: at(r2 - 5.0, b3 + 12.0),
            // Roadside bay on the west side of the existing garage display cars.
            transfer_dropoff: at(garage.x - 8.0, r4 - 4.0),
        }
    }
}

pub struct JobBoard {
    sites: Sites,
    active: Option<Active>,
}

impl JobBoard {
    pub fn new(world: &World) -> Self {
        Self {
            sites: Sites::new(world.garage, |x, z| world.ground_height(x, z)),
            active: None,
        }
    }

    pub fn site(&self, kind: JobKind) -> Vec3 {
        self.sites.public[kind as usize]
    }

    /// Closest public job marker within the given horizontal distance, even if busy.
    pub fn nearest(&self, pos: Vec3, distance: f32) -> Option<JobKind> {
        if distance < 0.0 || distance.is_nan() {
            return None;
        }
        JobKind::ALL
            .into_iter()
            .map(|kind| (kind, planar(self.site(kind) - pos).length_squared()))
            .filter(|&(_, d2)| d2 <= distance * distance)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(kind, _)| kind)
    }

    /// Suggested position for Game to spawn a reserved, enterable car. The site
    /// clears static geometry; Game should still check live traffic before spawning.
    pub fn transfer_pickup(&self) -> Vec3 {
        self.sites.transfer_pickup
    }

    /// The position of the waiting passenger to render, not the nearby car stop marker.
    pub fn passenger_pickup(&self) -> Option<Vec3> {
        match self.active.as_ref().map(|active| &active.state) {
            Some(State::Taxi { boarded: false, .. }) => Some(self.sites.passenger),
            _ => None,
        }
    }

    pub fn transfer_car_id(&self) -> Option<CarId> {
        self.active.as_ref().and_then(|active| active.state.transfer_car())
    }

    pub fn replace_transfer_car(&mut self, car: JobCar) -> bool {
        if !car.valid() {
            return false;
        }
        let Some(active) = self.active.as_mut() else { return false };
        let State::Transfer { car: reserved, pos, .. } = &mut active.state else { return false };
        *reserved = car.id;
        *pos = car.pos;
        true
    }

    /// Call after Game checks marker interaction. For a transfer, pass the live
    /// snapshot of the reserved car Game just spawned (its actual position is used).
    /// If `start` rejects that car, Game retains responsibility for its reservation.
    pub fn start(
        &mut self,
        kind: JobKind,
        driver: Option<JobCar>,
        transfer: Option<JobCar>,
    ) -> Result<JobEvent, JobStartError> {
        if self.active.is_some() {
            return Err(JobStartError::Busy);
        }
        let (state, time_left, toast) = match kind {
            JobKind::Taxi => {
                let car = driver.filter(|car| car.valid()).ok_or(JobStartError::NeedCar)?;
                (
                    State::Taxi { car: car.id, boarded: false, condition: car.condition(), speeding: 0.0 },
                    TAXI_TIME,
                    "Такси: заберите пассажира",
                )
            }
            JobKind::Courier => (
                State::Courier { next: 0, previous: None },
                COURIER_TIME,
                "Курьер: четыре точки, можно пешком",
            ),
            JobKind::Transfer => {
                let car = transfer.filter(|car| car.valid()).ok_or(JobStartError::NeedTransferCar)?;
                (
                    State::Transfer {
                        car: car.id,
                        pos: car.pos,
                        condition: car.condition(),
                        collected: false,
                        driving: false,
                        reported: false,
                    },
                    TRANSFER_TIME,
                    "Перегон: заберите отмеченную машину",
                )
            }
        };
        self.active = Some(Active { state, time_left });
        Ok(JobEvent::new(kind, JobStatus::Started, toast))
    }

    /// Update once per gameplay frame with elapsed seconds. `driver` is only the
    /// car currently driven by the player, or None on foot. `target` is the live,
    /// generation-checked snapshot for `transfer_car_id()`, or None if invalid.
    /// Use `JobCar::from_car` to reject dead/wrecked vehicles. An expired timer
    /// wins over arrival in the same tick. Invalid dt is ignored.
    pub fn tick(
        &mut self,
        dt: f32,
        player_pos: Vec3,
        driver: Option<JobCar>,
        target: Option<JobCar>,
    ) -> Option<JobEvent> {
        if !dt.is_finite() || dt < 0.0 {
            return None;
        }
        let mut active = self.active.take()?;
        let mut event = active.tick(
            &self.sites,
            dt,
            player_pos,
            driver.filter(|car| car.valid()),
            target.filter(|car| car.valid()),
        );
        match &mut event {
            Some(event) if matches!(event.status, JobStatus::Completed | JobStatus::Failed) => {
                event.release_car = active.state.transfer_car();
            }
            _ => self.active = Some(active),
        }
        event
    }

    pub fn active_info(&self) -> Option<JobInfo> {
        let active = self.active.as_ref()?;
        let (stage, destination) = match &active.state {
            State::Taxi { boarded: false, .. } => (JobStage::TaxiPickup, self.sites.taxi_pickup),
            State::Taxi { boarded: true, .. } => (JobStage::TaxiDropoff, self.sites.taxi_dropoff),
            State::Courier { next, .. } => {
                let checkpoint = self.sites.courier[*next];
                (
                    JobStage::Courier {
                        checkpoint: (*next + 1) as u8,
                        total: self.sites.courier.len() as u8,
                        stop: checkpoint.stop,
                    },
                    checkpoint.pos,
                )
            }
            State::Transfer { driving: true, .. } => (JobStage::TransferDropoff, self.sites.transfer_dropoff),
            State::Transfer { pos, .. } => (JobStage::TransferPickup, *pos),
        };
        Some(JobInfo { kind: active.state.kind(), stage, destination, time_left: active.time_left })
    }

    pub fn active_destination(&self) -> Option<Vec3> {
        self.active_info().map(|info| info.destination)
    }

    pub fn cancel(&mut self) -> Option<JobEvent> {
        let active = self.active.take()?;
        let mut event = JobEvent::new(active.state.kind(), JobStatus::Cancelled, "Заказ отменён");
        event.release_car = active.state.transfer_car();
        Some(event)
    }

    /// Clear an active job silently on respawn/restart. Unreserve the returned car, if any.
    pub fn reset(&mut self) -> Option<CarId> {
        self.active.take().and_then(|active| active.state.transfer_car())
    }
}

struct Active {
    state: State,
    time_left: f32,
}

enum State {
    Taxi { car: CarId, boarded: bool, condition: f32, speeding: f32 },
    Courier { next: usize, previous: Option<(Vec3, Option<CarId>)> },
    Transfer {
        car: CarId,
        pos: Vec3,
        condition: f32,
        collected: bool,
        driving: bool,
        reported: bool,
    },
}

impl State {
    fn kind(&self) -> JobKind {
        match self {
            Self::Taxi { .. } => JobKind::Taxi,
            Self::Courier { .. } => JobKind::Courier,
            Self::Transfer { .. } => JobKind::Transfer,
        }
    }

    fn transfer_car(&self) -> Option<CarId> {
        match self {
            Self::Transfer { car, .. } => Some(*car),
            _ => None,
        }
    }
}

impl Active {
    fn tick(
        &mut self,
        sites: &Sites,
        dt: f32,
        player_pos: Vec3,
        driver: Option<JobCar>,
        target: Option<JobCar>,
    ) -> Option<JobEvent> {
        let kind = self.state.kind();
        let event = |status, toast| JobEvent::new(kind, status, toast);
        self.time_left -= dt;
        if self.time_left <= 0.0 {
            return Some(event(JobStatus::Failed, "Заказ сорван: время вышло"));
        }

        match &mut self.state {
            State::Taxi { car, boarded, condition, speeding } => {
                // The same taxi is needed throughout. Keep the worst condition so a
                // mid-job repair cannot undo damage for the bonus.
                let Some(driver) = driver.filter(|driver| driver.id == *car) else {
                    return Some(event(JobStatus::Failed, "Такси: машина потеряна"));
                };
                *condition = condition.min(driver.condition());
                if !*boarded {
                    if stopped_at(driver, sites.taxi_pickup, TAXI_RADIUS) {
                        *boarded = true;
                        return Some(event(JobStatus::Progress, "Пассажир сел в машину"));
                    }
                } else {
                    if driver.speed > TAXI_SAFE_SPEED {
                        *speeding += dt;
                    }
                    if stopped_at(driver, sites.taxi_dropoff, TAXI_RADIUS) {
                        let mut done = event(JobStatus::Completed, "Пассажир доставлен");
                        let safe_bonus = (75.0 - *speeding * 18.0).max(0.0);
                        done.reward = 180 + (65.0 * *condition).round() as u32 + safe_bonus.round() as u32;
                        return Some(done);
                    }
                }
                None
            }
            State::Courier { next, previous } => {
                let checkpoint = sites.courier[*next];
                let pos = driver.map_or(player_pos, |car| car.pos);
                let id = driver.map(|car| car.id);
                let last = previous.replace((pos, id));
                let reached = within(pos, checkpoint.pos, COURIER_RADIUS);
                let accepted = if checkpoint.stop {
                    reached && driver.is_none_or(|car| car.speed <= STOP_SPEED)
                } else {
                    reached || last.is_some_and(|(from, old_id)| {
                        // Sweep between samples, but not across vehicle changes or teleports.
                        id == old_id
                            && within(from, pos, 50.0 * dt + 2.0)
                            && crosses(from, pos, checkpoint.pos, COURIER_RADIUS)
                    })
                };
                if !accepted {
                    return None;
                }
                *next += 1;
                let status = if *next == sites.courier.len() { JobStatus::Completed } else { JobStatus::Progress };
                let mut checkpoint_event = event(status, checkpoint.toast);
                checkpoint_event.reward = checkpoint.reward;
                Some(checkpoint_event)
            }
            State::Transfer { car, pos, condition, collected, driving, reported } => {
                let Some(target) = target.filter(|target| target.id == *car) else {
                    return Some(event(JobStatus::Failed, "Перегон: отмеченная машина потеряна"));
                };
                *pos = target.pos;
                *condition = condition.min(target.condition());
                let Some(driver) = driver.filter(|driver| driver.id == *car) else {
                    *driving = false;
                    return None;
                };
                *driving = true;
                *condition = condition.min(driver.condition());
                let first_pickup = !*collected;
                *collected = true;
                // A damaged delivery can draw police attention; report at most once,
                // including when the car was damaged before the player got in.
                let raise_heat = !*reported && *condition <= 0.85;
                *reported |= raise_heat;
                let mut update = if !first_pickup && stopped_at(driver, sites.transfer_dropoff, GARAGE_RADIUS) {
                    let toast = if raise_heat { "Машина доставлена, но полиция предупреждена" } else { "Машина доставлена в гараж" };
                    let mut done = event(JobStatus::Completed, toast);
                    done.reward = 300 + (150.0 * *condition).round() as u32;
                    done
                } else if raise_heat {
                    event(JobStatus::Progress, "Перегон: о повреждении сообщили полиции")
                } else if first_pickup {
                    event(JobStatus::Progress, "Машина получена: езжайте к гаражу")
                } else {
                    return None;
                };
                if raise_heat {
                    update.extra_heat = TRANSFER_HEAT;
                }
                Some(update)
            }
        }
    }
}

fn planar(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}

fn within(pos: Vec3, center: Vec3, radius: f32) -> bool {
    planar(pos - center).length_squared() <= radius * radius
}

fn stopped_at(car: JobCar, center: Vec3, radius: f32) -> bool {
    car.speed <= STOP_SPEED && within(car.pos, center, radius)
}

fn crosses(from: Vec3, to: Vec3, center: Vec3, radius: f32) -> bool {
    let line = planar(to - from);
    let offset = planar(center - from);
    let len2 = line.length_squared();
    if len2 <= f32::EPSILON {
        return offset.length_squared() <= radius * radius;
    }
    let t = (offset.dot(line) / len2).clamp(0.0, 1.0);
    (offset - line * t).length_squared() <= radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::car::KIND_SPORT;
    use crate::game::world::{N, SIDEWALK_H};

    const CAR: CarId = CarId { index: 7, generation: 2 };
    const OTHER: CarId = CarId { index: 9, generation: 1 };
    const RECYCLED: CarId = CarId { index: 7, generation: 3 };

    fn road_distance(coord: f32) -> f32 {
        (0..=N).map(|k| (coord - road_center(k)).abs()).fold(f32::INFINITY, f32::min)
    }

    fn board() -> JobBoard {
        let garage = Vec3::new(block_center(3) + 30.0, SIDEWALK_H, block_center(3) + 30.0);
        let sites = Sites::new(garage, |x, z| {
            if road_distance(x).min(road_distance(z)) >= ROAD_W * 0.5 { SIDEWALK_H } else { 0.0 }
        });
        JobBoard { sites, active: None }
    }

    fn car(id: CarId, pos: Vec3, health: f32, speed: f32) -> JobCar {
        JobCar { id, pos, health, max_health: 100.0, speed }
    }

    fn drive(board: &mut JobBoard, dt: f32, pos: Vec3, health: f32, speed: f32) -> Option<JobEvent> {
        board.tick(dt, pos, Some(car(CAR, pos, health, speed)), None)
    }

    #[test]
    fn public_sites_are_deterministic_distinct_and_close_to_start() {
        let jobs = board();
        let start = Vec3::new(road_center(3), 0.0, block_center(3));
        for kind in JobKind::ALL {
            let site = jobs.site(kind);
            assert_eq!(site, board().site(kind));
            assert!(within(site, start, 45.0));
            assert_eq!(site.y, SIDEWALK_H);
            assert_eq!(jobs.nearest(site + Vec3::Y, 1.0), Some(kind));
        }
        assert_eq!(jobs.nearest(start, 1.0), None);
        assert_eq!(jobs.nearest(start, -10.0), None);
        for p in [jobs.sites.taxi_pickup, jobs.sites.taxi_dropoff, jobs.transfer_pickup(), jobs.sites.transfer_dropoff]
            .into_iter()
            .chain(jobs.sites.courier.map(|point| point.pos))
        {
            // A whole car fits on the road, not next to a building footprint.
            assert!(road_distance(p.x).min(road_distance(p.z)) + 2.75 < ROAD_W * 0.5);
            assert_eq!(p.y, 0.0);
        }
    }

    #[test]
    fn snapshots_reject_broken_cars_and_use_meters_per_second() {
        let mut c = Car::new(KIND_SPORT, Vec3::ZERO, 0.0, [1.0; 4]);
        c.vel = Vec3::new(3.0, 0.0, 4.0);
        assert_eq!(JobCar::from_car(CAR, &c), Some(car(CAR, Vec3::ZERO, 100.0, 5.0)));
        c.wrecked = true;
        assert_eq!(JobCar::from_car(CAR, &c), None);
        c.wrecked = false;
        c.alive = false;
        assert_eq!(JobCar::from_car(CAR, &c), None);
        c.alive = true;
        c.health = 0.0;
        assert_eq!(JobCar::from_car(CAR, &c), None);
    }

    #[test]
    fn taxi_requires_the_same_car_and_obeys_the_deadline() {
        let mut jobs = board();
        let taxi = jobs.site(JobKind::Taxi);
        let driver = Some(car(CAR, taxi, 100.0, 0.0));
        assert_eq!(jobs.start(JobKind::Taxi, None, None), Err(JobStartError::NeedCar));
        assert_eq!(jobs.start(JobKind::Taxi, driver, None).unwrap().status, JobStatus::Started);
        assert_eq!(jobs.start(JobKind::Courier, None, None), Err(JobStartError::Busy));
        let replacement = Some(car(RECYCLED, jobs.sites.taxi_pickup, 100.0, 0.0));
        assert_eq!(jobs.tick(0.1, taxi, replacement, None).unwrap().status, JobStatus::Failed);
        assert_eq!(jobs.passenger_pickup(), None);

        jobs.start(JobKind::Taxi, driver, None).unwrap();
        let pickup = jobs.active_destination().unwrap();
        assert_eq!(drive(&mut jobs, 1.0, pickup, 100.0, 0.0).unwrap().status, JobStatus::Progress);
        assert_eq!(jobs.tick(0.1, pickup, None, None).unwrap().status, JobStatus::Failed);

        jobs.start(JobKind::Taxi, driver, None).unwrap();
        assert!(jobs.tick(f32::NAN, taxi, None, None).is_none());
        let failed = drive(&mut jobs, TAXI_TIME, pickup, 100.0, 0.0).unwrap();
        assert_eq!((failed.status, failed.reward), (JobStatus::Failed, 0));
        assert_eq!(jobs.active_info(), None);
        assert!(jobs.tick(1.0, taxi, None, None).is_none());
    }

    #[test]
    fn taxi_boards_only_at_a_stop_and_rewards_condition_and_safe_driving() {
        fn run(trip_health: f32, trip_speed: f32) -> u32 {
            let mut jobs = board();
            let taxi = jobs.site(JobKind::Taxi);
            jobs.start(JobKind::Taxi, Some(car(CAR, taxi, 100.0, 0.0)), None).unwrap();
            let pickup = jobs.active_destination().unwrap();
            let passenger = jobs.passenger_pickup().unwrap();
            assert_eq!(passenger.y, SIDEWALK_H);
            assert_ne!(passenger, pickup);
            assert!(within(passenger, pickup, TAXI_RADIUS));
            assert!(drive(&mut jobs, 1.0, pickup, 100.0, 8.0).is_none());
            assert_eq!(jobs.active_info().unwrap().stage, JobStage::TaxiPickup);
            assert_eq!(drive(&mut jobs, 1.0, pickup, 100.0, 0.0).unwrap().status, JobStatus::Progress);
            assert_eq!(jobs.passenger_pickup(), None);
            assert_eq!(jobs.active_info().unwrap().stage, JobStage::TaxiDropoff);
            let dropoff = jobs.active_destination().unwrap();
            assert!(drive(&mut jobs, 3.0, dropoff, trip_health, trip_speed).is_none());
            let done = drive(&mut jobs, 1.0, dropoff, 100.0, 0.0).unwrap();
            assert_eq!((done.status, done.extra_heat), (JobStatus::Completed, 0.0));
            assert_eq!(jobs.active_destination(), None);
            done.reward
        }

        let clean = run(100.0, 8.0);
        assert_eq!(clean, 320);
        assert!(run(60.0, 8.0) < clean);
        assert!(run(100.0, 20.0) < clean);
        assert!(run(60.0, 20.0) < run(60.0, 8.0));
    }

    #[test]
    fn courier_requires_order_and_supports_passes_stops_and_foot() {
        let mut jobs = board();
        jobs.start(JobKind::Courier, None, None).unwrap();
        let [first, second, third, fourth] = jobs.sites.courier.map(|point| point.pos);
        assert!(jobs.tick(0.1, fourth, None, None).is_none());
        let step = Vec3::Z * 6.0;
        assert!(drive(&mut jobs, 0.1, first - step, 100.0, 24.0).is_none());
        let one = drive(&mut jobs, 0.5, first + step, 100.0, 24.0).unwrap();
        assert_eq!(one.status, JobStatus::Progress);
        assert_eq!(jobs.active_info().unwrap().stage, JobStage::Courier { checkpoint: 2, total: 4, stop: true });
        assert!(drive(&mut jobs, 0.1, second, 100.0, 8.0).is_none());
        let two = drive(&mut jobs, 0.1, second, 100.0, 0.0).unwrap();
        let three = drive(&mut jobs, 0.1, third, 100.0, 25.0).unwrap();
        let four = jobs.tick(0.1, fourth, None, None).unwrap();
        assert_eq!(four.status, JobStatus::Completed);
        assert_eq!([one.reward, two.reward, three.reward, four.reward], [35, 55, 80, 130]);
        assert!(jobs.tick(0.1, fourth, None, None).is_none());
    }

    #[test]
    fn courier_can_do_all_four_on_foot_and_timeout_does_not_repay_checkpoints() {
        let mut jobs = board();
        jobs.start(JobKind::Courier, None, None).unwrap();
        let first = jobs.active_destination().unwrap();
        assert_eq!(jobs.tick(1.0, first, None, None).unwrap().reward, 35);
        assert!(jobs.tick(1.0, first, None, None).is_none());
        let next = jobs.active_destination().unwrap();
        let failed = jobs.tick(COURIER_TIME - 2.0, next, None, None).unwrap();
        assert_eq!((failed.status, failed.reward), (JobStatus::Failed, 0));

        jobs.start(JobKind::Courier, None, None).unwrap();
        let mut total = 0;
        while let Some(next) = jobs.active_destination() {
            total += jobs.tick(20.0, next, None, None).unwrap().reward;
        }
        assert_eq!(total, 300);
    }

    #[test]
    fn transfer_uses_actual_car_position_and_delivers_only_the_reserved_car() {
        fn run(damaged: bool) -> u32 {
            let mut jobs = board();
            assert_eq!(jobs.start(JobKind::Transfer, None, None), Err(JobStartError::NeedTransferCar));
            let spawn = jobs.transfer_pickup() + Vec3::Z * 3.0;
            let target = car(CAR, spawn, 100.0, 0.0);
            jobs.start(JobKind::Transfer, None, Some(target)).unwrap();
            assert_eq!(jobs.active_destination(), Some(spawn));
            assert_eq!(jobs.transfer_car_id(), Some(CAR));
            let moved = car(CAR, spawn + Vec3::Z, 100.0, 0.0);
            assert!(jobs.tick(0.1, spawn, Some(car(OTHER, spawn, 100.0, 0.0)), Some(moved)).is_none());
            assert_eq!(jobs.active_destination(), Some(moved.pos));
            let boarded = jobs.tick(0.1, moved.pos, Some(moved), Some(moved)).unwrap();
            assert_eq!((boarded.status, boarded.extra_heat), (JobStatus::Progress, 0.0));
            assert_eq!(jobs.active_info().unwrap().stage, JobStage::TransferDropoff);
            let garage = jobs.active_destination().unwrap();
            let fast = car(CAR, garage, if damaged { 70.0 } else { 100.0 }, 6.0);
            let warning = jobs.tick(0.1, garage, Some(fast), Some(fast));
            if damaged {
                let warning = warning.unwrap();
                assert_eq!((warning.status, warning.extra_heat), (JobStatus::Progress, TRANSFER_HEAT));
            } else {
                assert_eq!(warning, None);
            }
            assert!(jobs.tick(0.1, garage, Some(fast), Some(fast)).is_none());
            let repaired = car(CAR, garage, 100.0, 0.0);
            assert!(jobs.tick(0.1, garage, None, Some(repaired)).is_none());
            assert_eq!(jobs.active_info().unwrap().stage, JobStage::TransferPickup);
            assert!(jobs.tick(0.1, garage, Some(car(OTHER, garage, 100.0, 0.0)), Some(repaired)).is_none());
            let done = jobs.tick(0.1, garage, Some(repaired), Some(repaired)).unwrap();
            assert_eq!((done.status, done.extra_heat, done.release_car), (JobStatus::Completed, 0.0, Some(CAR)));
            assert_eq!(jobs.transfer_car_id(), None);
            done.reward
        }
        assert_eq!(run(false), 450);
        assert_eq!(run(true), 405);
    }

    #[test]
    fn transfer_replacement_rebinds_the_new_generation_and_releases_only_it() {
        let mut jobs = board();
        let spawn = jobs.transfer_pickup();
        jobs.start(JobKind::Transfer, None, Some(car(CAR, spawn, 100.0, 0.0))).unwrap();
        let moved = spawn + Vec3::Z * 4.0;
        let invalid = car(RECYCLED, moved, 0.0, 0.0);
        assert!(!jobs.replace_transfer_car(invalid));
        assert_eq!(jobs.transfer_car_id(), Some(CAR));
        let replacement = car(RECYCLED, moved, 100.0, 0.0);
        assert!(jobs.replace_transfer_car(replacement));
        assert_eq!(jobs.transfer_car_id(), Some(RECYCLED));
        assert_eq!(jobs.active_destination(), Some(moved));
        let lost = jobs.tick(0.1, moved, None, Some(car(CAR, moved, 100.0, 0.0))).unwrap();
        assert_eq!((lost.status, lost.release_car), (JobStatus::Failed, Some(RECYCLED)));
    }

    #[test]
    fn transfer_releases_the_original_id_on_loss_timeout_cancel_or_reset() {
        let mut jobs = board();
        let spawn = jobs.transfer_pickup();
        let target = Some(car(CAR, spawn, 100.0, 0.0));
        for invalid in [None, Some(car(RECYCLED, spawn, 100.0, 0.0)), Some(car(CAR, spawn, 0.0, 0.0))] {
            jobs.start(JobKind::Transfer, None, target).unwrap();
            let lost = jobs.tick(0.1, spawn, invalid, invalid).unwrap();
            assert_eq!((lost.status, lost.reward, lost.release_car), (JobStatus::Failed, 0, Some(CAR)));
            assert_eq!(jobs.active_info(), None);
        }
        jobs.start(JobKind::Transfer, None, target).unwrap();
        let timed_out = jobs.tick(TRANSFER_TIME, spawn, None, target).unwrap();
        assert_eq!((timed_out.status, timed_out.release_car), (JobStatus::Failed, Some(CAR)));
        jobs.start(JobKind::Transfer, None, target).unwrap();
        let cancelled = jobs.cancel().unwrap();
        assert_eq!((cancelled.status, cancelled.release_car), (JobStatus::Cancelled, Some(CAR)));
        assert_eq!(jobs.cancel(), None);
        jobs.start(JobKind::Transfer, None, target).unwrap();
        assert_eq!(jobs.reset(), Some(CAR));
        assert_eq!(jobs.reset(), None);
        assert_eq!(jobs.active_info(), None);
    }
}
