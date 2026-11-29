use glam::Vec2;

use crate::game::world::{block_center, road_center, World, HALF, N};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PlaceKind {
    WeaponShop,
    ClothingShop,
    GroceryShop,
    House,
    Apartment,
    BusStop,
    Pool,
    Amusement,
    Gang,
    Abandoned,
    Secret,
    Hospital,
    PoliceStation,
    Garage,
    Restaurant,
    CarDealership,
    NuclearSite,
    HorrorHouse,
}

impl PlaceKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::WeaponShop => "Оружейный магазин",
            Self::ClothingShop => "Магазин одежды",
            Self::GroceryShop => "Продуктовый магазин",
            Self::House => "Частный дом",
            Self::Apartment => "Многоквартирный дом",
            Self::BusStop => "Автобусная остановка",
            Self::Pool => "Бассейн",
            Self::Amusement => "Парк развлечений",
            Self::Gang => "Опасная территория",
            Self::Abandoned => "Заброшенный дом",
            Self::Secret => "Секретное место",
            Self::Hospital => "Больница",
            Self::PoliceStation => "Полиция",
            Self::Garage => "Гараж",
            Self::Restaurant => "Ресторан",
            Self::CarDealership => "Автосалон",
            Self::NuclearSite => "Ядерная площадка",
            Self::HorrorHouse => "Особняк «Черный лес»",
        }
    }

    pub fn is_enterable(self) -> bool {
        matches!(
            self,
            Self::WeaponShop
                | Self::ClothingShop
                | Self::GroceryShop
                | Self::House
                | Self::Apartment
                | Self::Abandoned
                | Self::Secret
                | Self::Restaurant
                | Self::CarDealership
                | Self::NuclearSite
                | Self::HorrorHouse
        )
    }

    pub fn is_bus_destination(self) -> bool {
        matches!(
            self,
            Self::WeaponShop
                | Self::ClothingShop
                | Self::GroceryShop
                | Self::House
                | Self::Apartment
                | Self::BusStop
                | Self::Pool
                | Self::Amusement
                | Self::Abandoned
                | Self::Hospital
                | Self::PoliceStation
                | Self::Garage
                | Self::Restaurant
                | Self::CarDealership
                | Self::NuclearSite
                | Self::HorrorHouse
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub id: usize,
    pub kind: PlaceKind,
    pub pos: Vec2,
    pub door: Vec2,
    pub name: &'static str,
    pub building: Option<usize>,
    pub road: (i32, i32),
}

impl Place {
    pub fn access_point(self) -> Vec2 {
        if self.kind.is_enterable() || matches!(self.kind, PlaceKind::Pool | PlaceKind::Amusement) {
            self.door
        } else {
            self.pos
        }
    }
    pub fn has_secret(&self) -> bool {
        if matches!(self.kind, PlaceKind::HorrorHouse | PlaceKind::NuclearSite) {
            return false;
        }
        self.kind == PlaceKind::Secret || (self.kind.is_enterable() && self.id % 5 == 0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RoadNode {
    pub pos: Vec2,
    pub grid: (i32, i32),
}

#[derive(Clone, Debug)]
pub struct RoadGraph {
    nodes: Vec<RoadNode>,
    edges: Vec<Vec<(usize, f32)>>,
}

impl Default for RoadGraph {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            edges: Vec::new(),
        }
    }
}

impl RoadGraph {
    pub fn new() -> Self {
        let mut graph = Self::default();
        for x in 0..=N {
            for z in 0..=N {
                let pos = Vec2::new(road_center(x), road_center(z));
                graph.nodes.push(RoadNode { pos, grid: (x, z) });
            }
        }
        graph.edges = vec![Vec::new(); graph.nodes.len()];
        for x in 0..=N {
            for z in 0..=N {
                let a = graph.index(x, z);
                for (nx, nz) in [(x + 1, z), (x, z + 1)] {
                    if nx <= N && nz <= N {
                        let b = graph.index(nx, nz);
                        let distance = graph.nodes[a].pos.distance(graph.nodes[b].pos);
                        graph.edges[a].push((b, distance));
                        graph.edges[b].push((a, distance));
                    }
                }
            }
        }
        graph
    }

    pub fn nodes(&self) -> &[RoadNode] {
        &self.nodes
    }

    fn index(&self, x: i32, z: i32) -> usize {
        (x * (N + 1) + z) as usize
    }

    pub fn nearest_node(&self, pos: Vec2) -> usize {
        self.nodes
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_squared(pos)
                    .partial_cmp(&b.pos.distance_squared(pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    pub fn nearest_road_position(&self, pos: Vec2) -> Vec2 {
        let mut best = Vec2::new(road_center(0), road_center(0));
        let mut distance = f32::MAX;
        for z in 0..=N {
            let value = road_center(z);
            for (a, b) in [
                (
                    Vec2::new(road_center(0), value),
                    Vec2::new(road_center(N), value),
                ),
                (
                    Vec2::new(value, road_center(0)),
                    Vec2::new(value, road_center(N)),
                ),
            ] {
                let ab = b - a;
                let t = ((pos - a).dot(ab) / ab.length_squared().max(1.0)).clamp(0.0, 1.0);
                let candidate = a + ab * t;
                let d = candidate.distance_squared(pos);
                if d < distance {
                    distance = d;
                    best = candidate;
                }
            }
        }
        best
    }

    pub fn route(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        let start = self.nearest_node(from);
        let goal = self.nearest_node(to);
        let mut previous = vec![usize::MAX; self.nodes.len()];
        let mut distance = vec![f32::INFINITY; self.nodes.len()];
        let mut visited = vec![false; self.nodes.len()];
        distance[start] = 0.0;
        for _ in 0..self.nodes.len() {
            let mut current = None;
            let mut nearest = f32::INFINITY;
            for (i, d) in distance.iter().copied().enumerate() {
                if !visited[i] && d < nearest {
                    nearest = d;
                    current = Some(i);
                }
            }
            let Some(current) = current else { break };
            visited[current] = true;
            if current == goal {
                break;
            }
            for &(next, edge) in &self.edges[current] {
                if visited[next] {
                    continue;
                }
                let candidate = nearest + edge;
                if candidate < distance[next] {
                    distance[next] = candidate;
                    previous[next] = current;
                }
            }
        }
        if start == goal {
            return vec![from, to];
        }
        let mut path = vec![goal];
        let mut cursor = goal;
        let mut guard = 0;
        while cursor != start && previous[cursor] != usize::MAX && guard <= self.nodes.len() {
            cursor = previous[cursor];
            path.push(cursor);
            guard += 1;
        }
        if cursor != start {
            return vec![from, to];
        }
        path.reverse();
        let mut points = Vec::with_capacity(path.len() + 2);
        points.push(from);
        points.extend(path.iter().map(|&i| self.nodes[i].pos));
        points.push(to);
        points
    }

    pub fn project(&self, pos: Vec2) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        for (i, edges) in self.edges.iter().enumerate() {
            let a = self.nodes[i].pos;
            for &(j, _) in edges {
                if j <= i {
                    continue;
                }
                let b = self.nodes[j].pos;
                let ab = b - a;
                let t = ((pos - a).dot(ab) / ab.length_squared().max(1.0)).clamp(0.0, 1.0);
                let candidate = a + ab * t;
                let d = candidate.distance(pos);
                if best.map(|(_, current)| d < current).unwrap_or(true) {
                    best = Some((i, d));
                }
            }
        }
        best
    }
}

#[derive(Clone, Debug)]
pub struct PlaceRegistry {
    pub places: Vec<Place>,
    pub roads: RoadGraph,
}

impl Default for PlaceRegistry {
    fn default() -> Self {
        Self {
            places: Vec::new(),
            roads: RoadGraph::new(),
        }
    }
}

impl PlaceRegistry {
    pub fn build(world: &World) -> Self {
        let mut registry = Self::default();
        for (i, building) in world.buildings.iter().enumerate() {
            let door = world.door_position(i);
            let center = world.building_center(i);
            let kind = match building.kind {
                2 => PlaceKind::House,
                3 => PlaceKind::Apartment,
                4 | 5 => PlaceKind::Secret,
                6 => PlaceKind::Hospital,
                7 => PlaceKind::WeaponShop,
                8 => PlaceKind::ClothingShop,
                9 => PlaceKind::GroceryShop,
                10 => PlaceKind::Abandoned,
                15 => PlaceKind::PoliceStation,
                16 => PlaceKind::Garage,
                17 => PlaceKind::Restaurant,
                18 => PlaceKind::CarDealership,
                19 => PlaceKind::NuclearSite,
                20 => PlaceKind::HorrorHouse,
                _ => continue,
            };
            let grid = ((door.x + HALF) / crate::game::world::PITCH).floor() as i32;
            let grid_z = ((door.y + HALF) / crate::game::world::PITCH).floor() as i32;
            registry.push(
                kind,
                center,
                door,
                building.place_name,
                Some(i),
                (grid, grid_z),
            );
        }
        let stops = [
            (3, 3, "Центральная"),
            (3, 4, "Бассейн"),
            (7, 3, "Луна-парк"),
            (2, 7, "Южный вокзал"),
            (7, 7, "Южный парк"),
            (8, 1, "Северная"),
        ];
        for (x, z, name) in stops {
            registry.push(
                PlaceKind::BusStop,
                Vec2::new(road_center(x), road_center(z)),
                Vec2::new(road_center(x) + 7.0, road_center(z)),
                name,
                None,
                (x, z),
            );
        }
        let pool_pos = Vec2::new(block_center(3), block_center(4));
        let pool_building = world
            .buildings
            .iter()
            .position(|building| building.kind == 13);
        registry.push(
            PlaceKind::Pool,
            pool_pos,
            pool_building
                .map(|index| world.door_position(index))
                .unwrap_or(pool_pos + Vec2::new(0.0, -16.0)),
            "Городской бассейн",
            pool_building,
            (3, 4),
        );
        let amusement_pos = Vec2::new(block_center(7), block_center(3));
        let amusement_building = world
            .buildings
            .iter()
            .position(|building| building.kind == 14);
        registry.push(
            PlaceKind::Amusement,
            amusement_pos,
            amusement_building
                .map(|index| world.door_position(index))
                .unwrap_or(amusement_pos + Vec2::new(-17.0, -9.0)),
            "Луна-парк",
            amusement_building,
            (7, 3),
        );
        let gang_pos = world.danger_zone.center();
        registry.push(
            PlaceKind::Gang,
            gang_pos,
            Vec2::new(gang_pos.x, world.danger_zone.max.y + 3.0),
            "Территория «Кобр»",
            None,
            (0, 0),
        );
        registry
    }

    /// Stable residence selected at world-build time, independent of registry ordering.
    pub fn home_place(&self, world: &World) -> Option<Place> {
        let index = world.home_building?;
        self.at_building(index)
            .filter(|place| place.kind == PlaceKind::House)
    }

    pub fn home(&self, world: &World) -> Option<Place> {
        self.home_place(world)
    }

    fn push(
        &mut self,
        kind: PlaceKind,
        pos: Vec2,
        door: Vec2,
        name: &'static str,
        building: Option<usize>,
        road: (i32, i32),
    ) {
        let id = self.places.len();
        self.places.push(Place {
            id,
            kind,
            pos,
            door,
            name,
            building,
            road,
        });
    }

    pub fn get(&self, id: usize) -> Option<Place> {
        self.places.get(id).copied()
    }

    pub fn nearest(&self, pos: Vec2, predicate: impl Fn(PlaceKind) -> bool) -> Option<Place> {
        self.places
            .iter()
            .copied()
            .filter(|place| predicate(place.kind))
            .min_by(|a, b| {
                a.pos
                    .distance_squared(pos)
                    .partial_cmp(&b.pos.distance_squared(pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    pub fn nearest_access(&self, pos: Vec2, predicate: impl Fn(PlaceKind) -> bool) -> Option<Place> {
        self.places
            .iter()
            .copied()
            .filter(|place| predicate(place.kind))
            .min_by(|a, b| {
                a.access_point()
                    .distance_squared(pos)
                    .partial_cmp(&b.access_point().distance_squared(pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    pub fn at_building(&self, building: usize) -> Option<Place> {
        self.places
            .iter()
            .copied()
            .find(|place| place.building == Some(building))
    }

    pub fn route_to(&self, from: Vec2, place: Place) -> Vec<Vec2> {
        self.roads.route(from, place.access_point())
    }

    pub fn collectibles(&self) -> impl Iterator<Item = Place> + '_ {
        self.places
            .iter()
            .copied()
            .filter(|place| place.kind == PlaceKind::Secret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(id: usize, kind: PlaceKind) -> Place {
        Place {
            id,
            kind,
            pos: Vec2::ZERO,
            door: Vec2::ZERO,
            name: "test",
            building: None,
            road: (0, 0),
        }
    }

    #[test]
    fn ticket_interactions_use_cashier_doors() {
        let mut registry = PlaceRegistry::default();
        registry.push(
            PlaceKind::Pool,
            Vec2::ZERO,
            Vec2::new(12.0, 0.0),
            "pool",
            None,
            (0, 0),
        );
        registry.push(
            PlaceKind::BusStop,
            Vec2::new(11.0, 0.0),
            Vec2::new(11.0, 4.0),
            "stop",
            None,
            (0, 0),
        );
        let pool = registry.nearest_access(
            Vec2::new(12.0, 0.0),
            |kind| matches!(kind, PlaceKind::Pool | PlaceKind::BusStop),
        );
        assert_eq!(pool.map(|place| place.kind), Some(PlaceKind::Pool));
        let stop = registry.nearest_access(
            Vec2::new(11.0, 0.0),
            |kind| matches!(kind, PlaceKind::Pool | PlaceKind::BusStop),
        );
        assert_eq!(stop.map(|place| place.kind), Some(PlaceKind::BusStop));
    }

    #[test]
    fn landmark_coordinates_match_visible_blocks() {
        assert_eq!(
            Vec2::new(block_center(3), block_center(4)),
            Vec2::new(-160.0, -80.0)
        );
        assert_eq!(
            Vec2::new(block_center(7), block_center(3)),
            Vec2::new(160.0, -160.0)
        );
    }

    #[test]
    fn secret_policy_is_shared_by_interiors_and_markers() {
        assert!(place(5, PlaceKind::House).has_secret());
        assert!(!place(4, PlaceKind::House).has_secret());
        assert!(place(1, PlaceKind::Secret).has_secret());
        assert!(!place(5, PlaceKind::Hospital).has_secret());
        assert!(!place(5, PlaceKind::NuclearSite).has_secret());
        assert!(!place(5, PlaceKind::HorrorHouse).has_secret());
    }

    #[test]
    fn new_landmarks_are_enterable_bus_destinations() {
        for kind in [
            PlaceKind::Restaurant,
            PlaceKind::CarDealership,
            PlaceKind::NuclearSite,
            PlaceKind::HorrorHouse,
        ] {
            assert!(kind.is_enterable());
            assert!(kind.is_bus_destination());
            assert!(!kind.name().is_empty());
        }
    }

    #[test]
    fn building_route_ends_at_the_entrance_not_inside_the_building() {
        let registry = PlaceRegistry::default();
        let destination = Place {
            id: 0,
            kind: PlaceKind::Restaurant,
            pos: Vec2::new(80.0, 80.0),
            door: Vec2::new(68.0, 80.0),
            name: "restaurant",
            building: Some(3),
            road: (0, 0),
        };
        let from = Vec2::new(3.0, -7.0);
        let route = registry.route_to(from, destination);
        assert_eq!(route.first().copied(), Some(from));
        assert_eq!(route.last().copied(), Some(destination.door));
    }

    #[test]
    fn road_route_keeps_exact_endpoints() {
        let graph = RoadGraph::new();
        let from = Vec2::new(3.0, -7.0);
        let to = Vec2::new(121.0, 44.0);
        let route = graph.route(from, to);
        assert_eq!(route.first().copied(), Some(from));
        assert_eq!(route.last().copied(), Some(to));
        assert!(route.len() >= 2);
    }
}
