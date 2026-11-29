//! Interactive city map and camera-up HUD minimap. All UI coordinates are logical pixels.

use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};

use crate::gfx::ui::{Align, UiRenderer, FONT_BOLD, FONT_UI, LOGICAL_H, LOGICAL_W};

pub const FULL_MAP_RECT: [f32; 4] = [152.0, 84.0, 600.0, 600.0];
pub const CLEAR_WAYPOINT_RECT: [f32; 4] = [152.0, 690.0, 286.0, 28.0];
pub const DEFAULT_MINI_BOUNDS: [f32; 3] = [22.0, 20.0, 196.0];

const LEGEND_RECT: [f32; 4] = [782.0, 84.0, 346.0, 600.0];
const FIT: Vec2 = Vec2::splat(0.5);
const DEFAULT_MAP_EXTENT: f32 = 848.0;
const MINI_WORLD_SPAN: f32 = 210.0;
const MAX_ZOOM: f32 = 6.0;
const DRAG_SLOP_SQ: f32 = 25.0;
const INK: [f32; 4] = [0.008, 0.012, 0.024, 1.0];
const PAPER: [f32; 4] = [0.88, 0.93, 1.0, 1.0];
const MUTED: [f32; 4] = [0.40, 0.52, 0.66, 1.0];
const ACCENT: [f32; 4] = [0.22, 0.92, 0.83, 1.0];
const FRAME: [f32; 4] = [0.10, 0.23, 0.32, 1.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerKind {
    Player,
    Police,
    Weapons,
    Clothes,
    Taxi,
    Courier,
    Transfer,
    Paramedic,
    Destination,
    Waypoint,
    Grocery,
    BusStop,
    Pool,
    Amusement,
    Gang,
    Abandoned,
    Secret,
    Restaurant,
    CarDealership,
    NuclearSite,
    HorrorHouse,
    DangerZone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub pos: Vec3,
    pub kind: MarkerKind,
}

const LEGEND: [(MarkerKind, &str); 22] = [
    (MarkerKind::Player, "Игрок"),
    (MarkerKind::Police, "Полиция"),
    (MarkerKind::Weapons, "Оружейный магазин"),
    (MarkerKind::Clothes, "Магазин одежды"),
    (MarkerKind::Grocery, "Продуктовый магазин"),
    (MarkerKind::BusStop, "Автобусная остановка"),
    (MarkerKind::Pool, "Бассейн — платный вход"),
    (MarkerKind::Amusement, "Парк развлечений"),
    (MarkerKind::Gang, "Опасная группировка"),
    (MarkerKind::Abandoned, "Заброшенный дом"),
    (MarkerKind::Secret, "Секретный чит-код"),
    (MarkerKind::Taxi, "Работа: такси"),
    (MarkerKind::Courier, "Работа: курьер"),
    (MarkerKind::Transfer, "Работа: перегон"),
    (MarkerKind::Paramedic, "Работа: скорая помощь"),
    (MarkerKind::Destination, "Цель задания"),
    (MarkerKind::Waypoint, "Личная метка / маршрут"),
    (MarkerKind::Restaurant, "Ресторан"),
    (MarkerKind::CarDealership, "Автосалон"),
    (MarkerKind::NuclearSite, "Ядерная площадка"),
    (MarkerKind::HorrorHouse, "Дом ужасов"),
    (MarkerKind::DangerZone, "Опасная зона"),
];

#[derive(Clone, Copy, Debug)]
enum PointerState {
    AwaitRelease,
    Idle,
    Map {
        origin: Vec2,
        last: Vec2,
        dragged: bool,
    },
    Clear {
        origin: Vec2,
        moved: bool,
    },
}

pub struct MapView {
    extent: f32,
    center_uv: Vec2,
    zoom: f32,
    waypoint: Option<Vec3>,
    route: Vec<Vec3>,
    route_place: Option<usize>,
    pointer: Vec2,
    press: PointerState,
    danger_zone: Option<[f32; 4]>,
}

impl Default for MapView {
    fn default() -> Self {
        Self::new(DEFAULT_MAP_EXTENT)
    }
}

impl MapView {
    /// `map_extent` is the positive half-width of the baked city texture in world units.
    pub fn new(map_extent: f32) -> Self {
        Self {
            extent: if map_extent.is_finite() && map_extent > 0.0 {
                map_extent
            } else {
                DEFAULT_MAP_EXTENT
            },
            center_uv: FIT,
            zoom: 1.0,
            waypoint: None,
            route: Vec::new(),
            route_place: None,
            pointer: Vec2::splat(-1.0),
            press: PointerState::AwaitRelease,
            danger_zone: None,
        }
    }

    /// World-space danger rectangle `[min_x, min_z, max_x, max_z]`, also shown on the minimap.
    pub fn set_danger_zone(&mut self, zone: Option<[f32; 4]>) {
        self.danger_zone = zone.filter(|zone| {
            zone.iter().all(|value| value.is_finite()) && zone[0] < zone[2] && zone[1] < zone[3]
        });
    }

    /// Fit the entire city and discard stale mouse input on opening. Keeps the waypoint.
    pub fn reset_view(&mut self) {
        self.center_uv = FIT;
        self.zoom = 1.0;
        self.pointer = Vec2::splat(-1.0);
        self.press = PointerState::AwaitRelease;
    }

    /// Forward logical cursor positions, LMB state (including both edges), and wheel steps.
    /// Prime on opening with the current LMB state: an already-held press is ignored until release.
    /// A positive wheel delta zooms in. Click actions take effect on release, not press.
    pub fn update(&mut self, pointer: Vec2, left: bool, wheel: f32) {
        let valid = pointer.is_finite();
        self.pointer = if valid { pointer } else { Vec2::splat(-1.0) };
        let on_map = valid && contains(FULL_MAP_RECT, pointer);
        let on_clear = valid && contains(CLEAR_WAYPOINT_RECT, pointer);
        let mut place_waypoint = false;
        self.press = match self.press {
            PointerState::AwaitRelease if !left => PointerState::Idle,
            PointerState::Idle if left && on_map => PointerState::Map {
                origin: pointer,
                last: pointer,
                dragged: false,
            },
            PointerState::Idle if left && on_clear && self.waypoint.is_some() => {
                PointerState::Clear {
                    origin: pointer,
                    moved: false,
                }
            }
            // A press outside the controls cannot turn into a click by moving inside.
            PointerState::Idle if left => PointerState::AwaitRelease,
            PointerState::Map {
                origin,
                last,
                dragged,
            } if valid => {
                let now_dragged = dragged || origin.distance_squared(pointer) >= DRAG_SLOP_SQ;
                if now_dragged {
                    let delta = pointer - if dragged { last } else { origin };
                    self.center_uv -= delta / (FULL_MAP_RECT[2] * self.zoom);
                    self.clamp_pan();
                }
                if left {
                    PointerState::Map {
                        origin,
                        last: pointer,
                        dragged: now_dragged,
                    }
                } else {
                    place_waypoint = on_map && !now_dragged;
                    PointerState::Idle
                }
            }
            PointerState::Clear { origin, moved } if valid => {
                let moved = moved || origin.distance_squared(pointer) >= DRAG_SLOP_SQ;
                if left {
                    PointerState::Clear { origin, moved }
                } else {
                    if on_clear && !moved {
                        self.clear_waypoint();
                    }
                    PointerState::Idle
                }
            }
            PointerState::Map { .. } | PointerState::Clear { .. } => {
                if left {
                    PointerState::AwaitRelease
                } else {
                    PointerState::Idle
                }
            }
            state => state,
        };

        if on_map && wheel.is_finite() && wheel != 0.0 {
            let zoom = (self.zoom * 1.25_f32.powf(wheel.clamp(-24.0, 24.0))).clamp(1.0, MAX_ZOOM);
            if zoom != self.zoom {
                let anchored_uv = self.full_projection().uv_at(pointer);
                self.zoom = zoom;
                self.center_uv = anchored_uv
                    - (pointer - rect_center(FULL_MAP_RECT)) / (FULL_MAP_RECT[2] * zoom);
                self.clamp_pan();
            }
        }
        if place_waypoint {
            let uv = self
                .full_projection()
                .uv_at(pointer)
                .clamp(Vec2::ZERO, Vec2::ONE);
            let p = (uv - FIT) * (2.0 * self.extent);
            self.waypoint = Some(Vec3::new(p.x, 0.0, p.y));
            self.route_place = None;
        }
    }

    pub fn waypoint(&self) -> Option<Vec3> {
        self.waypoint
    }

    pub fn set_waypoint(&mut self, pos: Vec3) {
        if pos.is_finite() {
            let p =
                Vec2::new(pos.x, pos.z).clamp(Vec2::splat(-self.extent), Vec2::splat(self.extent));
            self.waypoint = Some(Vec3::new(p.x, 0.0, p.y));
            self.route_place = None;
        }
    }

    pub fn clear_waypoint(&mut self) {
        self.waypoint = None;
        self.route.clear();
        self.route_place = None;
    }

    pub fn set_route(&mut self, points: Vec<Vec3>, place: Option<usize>) {
        self.route = points.into_iter().filter(|p| p.is_finite()).collect();
        self.route_place = place;
    }

    pub fn clear_route(&mut self) {
        self.route.clear();
        self.route_place = None;
    }

    pub fn route(&self) -> &[Vec3] {
        &self.route
    }

    pub fn route_place(&self) -> Option<usize> {
        self.route_place
    }

    fn clamp_pan(&mut self) {
        let half = Vec2::splat(0.5 / self.zoom);
        self.center_uv = self.center_uv.clamp(half, Vec2::ONE - half);
    }

    // World::map_uv, with X right and Z down. Height does not enter the map.
    fn uv(&self, pos: Vec3) -> Vec2 {
        FIT + Vec2::new(pos.x, pos.z) / (2.0 * self.extent)
    }

    fn full_projection(&self) -> Projection {
        Projection::new(
            FULL_MAP_RECT,
            self.center_uv,
            FULL_MAP_RECT[2] * self.zoom,
            0.0,
        )
    }

    /// Draw the north-up fullscreen map. Supply the player separately from POI markers.
    /// Headings follow FGA: 0 faces +Z, and PI/2 faces +X.
    pub fn draw_full(&self, ui: &mut UiRenderer, player: Vec3, heading: f32, markers: &[Marker]) {
        ui.grad_rect(
            0.0,
            0.0,
            LOGICAL_W,
            LOGICAL_H,
            [0.017, 0.030, 0.060, 0.98],
            INK,
        );
        ui.rect(152.0, 34.0, 3.0, 28.0, ACCENT);
        ui.text(
            FONT_BOLD,
            166.0,
            25.0,
            38.0,
            PAPER,
            Align::Left,
            "КАРТА ГОРОДА",
        );
        ui.text(
            FONT_BOLD,
            1128.0,
            42.0,
            15.0,
            ACCENT,
            Align::Right,
            "FGA / НАВИГАЦИЯ",
        );

        self.draw_map(ui, self.full_projection(), player, heading, markers, false);
        self.draw_legend(ui, player, markers);
    }

    /// Draw the HUD minimap at [22, 20, 196]. Use the actual camera yaw when driving.
    pub fn draw_mini(
        &self,
        ui: &mut UiRenderer,
        player: Vec3,
        heading: f32,
        camera_heading: f32,
        markers: &[Marker],
    ) {
        self.draw_mini_in(
            ui,
            DEFAULT_MINI_BOUNDS,
            player,
            heading,
            camera_heading,
            markers,
        );
    }

    /// Draw a camera-up minimap at logical `[x, y, side]`. The player stays centered.
    pub fn draw_mini_in(
        &self,
        ui: &mut UiRenderer,
        bounds: [f32; 3],
        player: Vec3,
        heading: f32,
        camera_heading: f32,
        markers: &[Marker],
    ) {
        let [x, y, side] = bounds;
        if !bounds.iter().all(|v| v.is_finite())
            || side < 24.0
            || !self.uv(player).is_finite()
            || x >= LOGICAL_W
            || y >= LOGICAL_H
            || x + side <= 0.0
            || y + side <= 0.0
        {
            return;
        }
        let rect = [x, y, side, side];
        let scale = side * (2.0 * self.extent / MINI_WORLD_SPAN);
        let projection = Projection::new(rect, self.uv(player), scale, PI + camera_heading);
        self.draw_map(ui, projection, player, heading, markers, true);
    }

    fn target(&self, markers: &[Marker]) -> Option<Marker> {
        self.waypoint
            .map(|pos| Marker {
                pos,
                kind: MarkerKind::Waypoint,
            })
            .or_else(|| {
                markers
                    .iter()
                    .copied()
                    .find(|m| m.kind == MarkerKind::Destination && self.uv(m.pos).is_finite())
            })
    }

    fn draw_map(
        &self,
        ui: &mut UiRenderer,
        view: Projection,
        player: Vec3,
        heading: f32,
        markers: &[Marker],
        mini: bool,
    ) {
        let [x, y, w, h] = view.rect;
        ui.rect(
            x - 4.0,
            y - 4.0,
            w + 8.0,
            h + 8.0,
            [0.003, 0.006, 0.012, 0.96],
        );
        ui.set_scissor(Some(view.rect));
        ui.rect(x, y, w, h, INK);
        if let (Some(map), Some((lo, hi))) = (ui.map_tex, view.visible_uv()) {
            let center = view.project((lo + hi) * 0.5);
            let half = (hi - lo) * (0.5 * view.scale);
            // UVs stay inside the baked texture even at city edges. Scissor crops the rotated quad.
            ui.sprite_rot_rect(
                map,
                center.to_array(),
                half.to_array(),
                view.angle,
                [lo.x, lo.y, hi.x, hi.y],
                [0.83, 0.91, 1.0, 1.0],
            );
        }

        if let Some([min_x, min_z, max_x, max_z]) = self.danger_zone {
            let corners = [
                view.project(self.uv(Vec3::new(min_x, 0.0, min_z))),
                view.project(self.uv(Vec3::new(max_x, 0.0, min_z))),
                view.project(self.uv(Vec3::new(max_x, 0.0, max_z))),
                view.project(self.uv(Vec3::new(min_x, 0.0, max_z))),
            ];
            if corners.iter().all(|p| p.is_finite()) {
                let fill = [0.72, 0.025, 0.055, 0.30];
                ui.tri(
                    corners[0].to_array(),
                    corners[1].to_array(),
                    corners[2].to_array(),
                    fill,
                );
                ui.tri(
                    corners[0].to_array(),
                    corners[2].to_array(),
                    corners[3].to_array(),
                    fill,
                );
                for edge in 0..4 {
                    let a = corners[edge];
                    let b = corners[(edge + 1) % 4];
                    ui.line(
                        a.x,
                        a.y,
                        b.x,
                        b.y,
                        if mini { 1.2 } else { 2.2 },
                        MarkerKind::DangerZone.color(),
                    );
                }
            }
        }

        let player_px = view.project(self.uv(player));
        let target = self.target(markers);
        let r = if mini { 5.7 } else { 8.5 };
        let guide = target.map(|m| {
            let mut end = view.project(self.uv(m.pos));
            if mini {
                // Only the active navigation target gets an edge indicator.
                end = pin_to_square(view.center(), end, w * 0.5 - r - 4.0);
            }
            (end, m.kind)
        });
        if !self.route.is_empty() {
            let width = if mini { 2.2 } else { 3.4 };
            let mut previous = player_px;
            for point in &self.route {
                let mut next = view.project(self.uv(*point));
                if mini {
                    previous = pin_to_square(view.center(), previous, w * 0.5 - 7.0);
                    next = pin_to_square(view.center(), next, w * 0.5 - 7.0);
                }
                if previous.is_finite() && next.is_finite() {
                    ui.line(previous.x, previous.y, next.x, next.y, width + 3.0, INK);
                    ui.line(previous.x, previous.y, next.x, next.y, width, ACCENT);
                }
                previous = next;
            }
        } else if let Some((end, kind)) = guide {
            if end.is_finite() && player_px.is_finite() {
                let width = if mini { 2.4 } else { 3.2 };
                ui.line(player_px.x, player_px.y, end.x, end.y, width + 3.0, INK);
                ui.line(player_px.x, player_px.y, end.x, end.y, width, kind.color());
            }
        }

        let north = if mini {
            let n = view.rotation.rotate(Vec2::NEG_Y);
            pin_to_square(view.center(), view.center() + n * w, w * 0.5 - 11.0)
        } else {
            Vec2::new(x + w - 20.0, y + 20.0)
        };
        ui.circle(north.x, north.y, 9.0, INK, 12);
        ui.text(
            FONT_BOLD,
            north.x,
            north.y - 7.0,
            12.0,
            PAPER,
            Align::Center,
            "С",
        );

        for m in markers {
            // Player and the user waypoint are owned by the view, and drawn on top.
            if matches!(m.kind, MarkerKind::Player | MarkerKind::Waypoint) || Some(*m) == target {
                continue;
            }
            let p = view.project(self.uv(m.pos));
            if visible(view.rect, p, r + 3.0) {
                draw_icon(ui, p, m.kind, r, Vec2::NEG_Y);
            }
        }
        if let Some((end, kind)) = guide {
            if visible(view.rect, end, r + 3.0) {
                draw_icon(ui, end, kind, r + 1.0, Vec2::NEG_Y);
            }
        }
        if visible(view.rect, player_px, 13.0) {
            let (sin, cos) = heading.sin_cos();
            let forward = if heading.is_finite() {
                Vec2::new(sin, cos)
            } else {
                Vec2::NEG_Y
            };
            draw_icon(
                ui,
                player_px,
                MarkerKind::Player,
                r + 1.8,
                view.rotation.rotate(forward),
            );
        }
        ui.set_scissor(None);
        ui.rect_outline(x, y, w, h, 1.0, FRAME);
    }

    fn draw_legend(&self, ui: &mut UiRenderer, player: Vec3, markers: &[Marker]) {
        let [x, y, w, h] = LEGEND_RECT;
        let inset = x + 30.0;
        ui.grad_rect(x, y, w, h, [0.025, 0.044, 0.076, 1.0], INK);
        ui.rect_outline(x, y, w, h, 1.0, FRAME);
        ui.rect(x, y, 72.0, 2.0, ACCENT);
        ui.text(
            FONT_BOLD,
            inset,
            y + 21.0,
            22.0,
            PAPER,
            Align::Left,
            "ОБОЗНАЧЕНИЯ",
        );
        for (i, &(kind, label)) in LEGEND.iter().enumerate() {
            let column = i / 11;
            let row = i % 11;
            let ix = inset + column as f32 * 148.0;
            let iy = y + 63.0 + row as f32 * 25.0;
            draw_icon(ui, Vec2::new(ix + 8.0, iy), kind, 7.0, Vec2::NEG_Y);
            ui.text(
                FONT_UI,
                ix + 25.0,
                iy - 7.5,
                12.5,
                PAPER,
                Align::Left,
                label,
            );
        }

        ui.rect(inset, y + 442.0, w - 60.0, 1.0, FRAME);
        ui.text(
            FONT_BOLD,
            inset,
            y + 459.0,
            14.0,
            ACCENT,
            Align::Left,
            "УПРАВЛЕНИЕ КАРТОЙ",
        );
        for (i, (key, label)) in [
            ("КОЛЕСО", "Масштаб"),
            ("ЛКМ + ДВИЖЕНИЕ", "Панорама"),
            ("ЩЕЛЧОК ЛКМ", "Метка и маршрут"),
        ]
        .into_iter()
        .enumerate()
        {
            let iy = y + 486.0 + i as f32 * 25.0;
            ui.text(FONT_BOLD, inset, iy, 13.0, MUTED, Align::Left, key);
            ui.text(
                FONT_UI,
                x + w - 30.0,
                iy - 1.0,
                15.0,
                PAPER,
                Align::Right,
                label,
            );
        }
        if let Some(m) = self.target(markers) {
            let delta = m.pos - player;
            let distance = Vec2::new(delta.x, delta.z).length();
            ui.text(
                FONT_BOLD,
                inset,
                y + 479.0,
                15.0,
                m.kind.color(),
                Align::Left,
                &format!("ПО ПРЯМОЙ: {:.0} м", distance),
            );
        }

        let [bx, by, bw, bh] = CLEAR_WAYPOINT_RECT;
        let enabled = self.waypoint.is_some();
        let hover = enabled && contains(CLEAR_WAYPOINT_RECT, self.pointer);
        let fill = if hover {
            [0.078, 0.22, 0.24, 1.0]
        } else {
            [0.026, 0.051, 0.079, 1.0]
        };
        ui.rect(bx, by, bw, bh, fill);
        ui.rect_outline(bx, by, bw, bh, 1.0, if hover { ACCENT } else { FRAME });
        ui.text(
            FONT_BOLD,
            bx + bw * 0.5,
            by + 5.0,
            16.0,
            if enabled { PAPER } else { MUTED },
            Align::Center,
            "СБРОСИТЬ МЕТКУ",
        );
    }
}

#[derive(Clone, Copy)]
struct Projection {
    rect: [f32; 4],
    uv_center: Vec2,
    scale: f32,
    rotation: Vec2,
    angle: f32,
}

impl Projection {
    fn new(rect: [f32; 4], uv_center: Vec2, scale: f32, angle: f32) -> Self {
        let angle = if angle.is_finite() { angle } else { 0.0 };
        let (sin, cos) = angle.sin_cos();
        Self {
            rect,
            uv_center,
            scale,
            rotation: Vec2::new(cos, sin),
            angle,
        }
    }

    fn center(self) -> Vec2 {
        rect_center(self.rect)
    }

    fn project(self, uv: Vec2) -> Vec2 {
        self.center() + self.rotation.rotate((uv - self.uv_center) * self.scale)
    }

    fn uv_at(self, p: Vec2) -> Vec2 {
        let inverse_rotation = Vec2::new(self.rotation.x, -self.rotation.y);
        self.uv_center + inverse_rotation.rotate(p - self.center()) / self.scale
    }

    fn visible_uv(self) -> Option<(Vec2, Vec2)> {
        // The inverse-rotated square fits in this UV-aligned bounding box.
        let half = Vec2::splat(self.rect[2] * 0.5 * self.rotation.abs().element_sum() / self.scale);
        let lo = (self.uv_center - half).max(Vec2::ZERO);
        let hi = (self.uv_center + half).min(Vec2::ONE);
        (hi.cmpgt(lo).all()).then_some((lo, hi))
    }
}

fn rect_center([x, y, w, h]: [f32; 4]) -> Vec2 {
    Vec2::new(x + w * 0.5, y + h * 0.5)
}

fn contains([x, y, w, h]: [f32; 4], p: Vec2) -> bool {
    p.x >= x && p.x < x + w && p.y >= y && p.y < y + h
}

fn visible([x, y, w, h]: [f32; 4], p: Vec2, margin: f32) -> bool {
    contains(
        [x - margin, y - margin, w + margin * 2.0, h + margin * 2.0],
        p,
    )
}

fn pin_to_square(center: Vec2, p: Vec2, half: f32) -> Vec2 {
    let delta = p - center;
    let edge = delta.abs().max_element();
    if edge > half && p.is_finite() {
        center + delta * (half / edge)
    } else {
        p
    }
}

impl MarkerKind {
    fn color(self) -> [f32; 4] {
        match self {
            Self::Player => PAPER,
            Self::Police => [1.0, 0.24, 0.29, 1.0],
            Self::Weapons => [1.0, 0.52, 0.19, 1.0],
            Self::Clothes => [0.98, 0.45, 0.84, 1.0],
            Self::Taxi => [0.49, 0.91, 0.26, 1.0],
            Self::Courier => [0.44, 0.67, 1.0, 1.0],
            Self::Transfer => [0.75, 0.52, 1.0, 1.0],
            Self::Paramedic => [0.30, 0.95, 0.62, 1.0],
            Self::Destination => [1.0, 0.84, 0.29, 1.0],
            Self::Waypoint => ACCENT,
            Self::Grocery => [0.42, 0.86, 0.48, 1.0],
            Self::BusStop => [0.96, 0.72, 0.24, 1.0],
            Self::Pool => [0.22, 0.72, 1.0, 1.0],
            Self::Amusement => [0.76, 0.48, 1.0, 1.0],
            Self::Gang => [1.0, 0.16, 0.22, 1.0],
            Self::Abandoned => [0.62, 0.55, 0.43, 1.0],
            Self::Secret => [0.58, 1.0, 0.72, 1.0],
            Self::Restaurant => [1.0, 0.66, 0.24, 1.0],
            Self::CarDealership => [0.28, 0.68, 1.0, 1.0],
            Self::NuclearSite => [0.76, 1.0, 0.28, 1.0],
            Self::HorrorHouse => [0.68, 0.24, 0.92, 1.0],
            Self::DangerZone => [1.0, 0.12, 0.18, 1.0],
        }
    }
}

fn draw_icon(ui: &mut UiRenderer, p: Vec2, kind: MarkerKind, r: f32, forward: Vec2) {
    let col = kind.color();
    let point = |x: f32, y: f32| [p.x + x * r, p.y + y * r];
    ui.circle(p.x, p.y, r + 2.0, INK, 10);
    match kind {
        MarkerKind::Player => {
            let side = Vec2::new(-forward.y, forward.x);
            let tip = (p + forward * r).to_array();
            let tail = p - forward * (r * 0.66);
            let notch = (p - forward * (r * 0.24)).to_array();
            ui.tri(tip, (tail + side * (r * 0.65)).to_array(), notch, col);
            ui.tri(tip, notch, (tail - side * (r * 0.65)).to_array(), col);
        }
        MarkerKind::Police => {
            ui.rect(p.x - r * 0.62, p.y - r * 0.70, r * 1.24, r * 0.75, col);
            ui.tri(point(-0.62, 0.05), point(0.62, 0.05), point(0.0, 0.78), col);
        }
        MarkerKind::Paramedic => {
            ui.rect(p.x - r * 0.16, p.y - r * 0.75, r * 0.32, r * 1.50, col);
            ui.rect(p.x - r * 0.75, p.y - r * 0.16, r * 1.50, r * 0.32, col);
        }
        MarkerKind::Weapons => {
            ui.ring(p.x, p.y, r * 0.42, r * 0.70, 0.0, TAU, col, 10);
            ui.rect(p.x - r * 0.10, p.y - r * 0.88, r * 0.20, r * 1.76, col);
            ui.rect(p.x - r * 0.88, p.y - r * 0.10, r * 1.76, r * 0.20, col);
        }
        MarkerKind::Clothes => {
            ui.rect(p.x - r * 0.45, p.y - r * 0.64, r * 0.90, r * 1.36, col);
            ui.rect(p.x - r * 0.79, p.y - r * 0.61, r * 1.58, r * 0.57, col);
            ui.rect(p.x - r * 0.19, p.y - r * 0.64, r * 0.38, r * 0.22, INK);
        }
        MarkerKind::Taxi => {
            ui.rect(p.x - r * 0.75, p.y - r * 0.17, r * 1.50, r * 0.64, col);
            ui.rect(p.x - r * 0.49, p.y - r * 0.59, r * 0.98, r * 0.54, col);
            for x in [-0.55, 0.28] {
                ui.rect(p.x + r * x, p.y + r * 0.40, r * 0.27, r * 0.28, col);
            }
        }
        MarkerKind::Courier => {
            ui.rect(p.x - r * 0.64, p.y - r * 0.60, r * 1.28, r * 1.20, col);
            ui.rect(p.x - r * 0.14, p.y - r * 0.60, r * 0.28, r * 0.64, INK);
        }
        MarkerKind::Transfer => {
            for (dir, y) in [(1.0, -0.33), (-1.0, 0.33)] {
                ui.rect(
                    p.x - r * 0.71,
                    p.y + r * (y - 0.13),
                    r * 1.42,
                    r * 0.26,
                    col,
                );
                ui.tri(
                    point(0.82 * dir, y),
                    point(0.25 * dir, y - 0.32),
                    point(0.25 * dir, y + 0.32),
                    col,
                );
            }
        }
        MarkerKind::Destination => {
            ui.tri(point(0.0, -0.85), point(-0.82, 0.0), point(0.82, 0.0), col);
            ui.tri(point(0.0, 0.85), point(0.82, 0.0), point(-0.82, 0.0), col);
            ui.circle(p.x, p.y, r * 0.20, INK, 6);
        }
        MarkerKind::Waypoint => {
            ui.tri(point(-0.49, 0.02), point(0.49, 0.02), point(0.0, 0.91), col);
            ui.circle(p.x, p.y - r * 0.22, r * 0.56, col, 10);
            ui.circle(p.x, p.y - r * 0.22, r * 0.23, INK, 8);
        }
        MarkerKind::Grocery => {
            ui.rect(p.x - r * 0.62, p.y - r * 0.42, r * 1.24, r * 1.05, col);
            ui.ring(p.x, p.y - r * 0.42, r * 0.28, r * 0.48, PI, TAU, col, 10);
        }
        MarkerKind::BusStop => {
            ui.rect(p.x - r * 0.78, p.y - r * 0.40, r * 1.56, r * 0.78, col);
            ui.rect(p.x - r * 0.55, p.y - r * 0.72, r * 1.10, r * 0.38, col);
            ui.rect(p.x - r * 0.48, p.y - r * 0.61, r * 0.35, r * 0.24, INK);
            ui.rect(p.x + r * 0.13, p.y - r * 0.61, r * 0.35, r * 0.24, INK);
            ui.circle(p.x - r * 0.48, p.y + r * 0.48, r * 0.19, INK, 8);
            ui.circle(p.x + r * 0.48, p.y + r * 0.48, r * 0.19, INK, 8);
        }
        MarkerKind::Pool => {
            for y in [-0.35, 0.18] {
                ui.line(
                    p.x - r * 0.75,
                    p.y + r * y,
                    p.x + r * 0.75,
                    p.y + r * y,
                    r * 0.22,
                    col,
                );
            }
        }
        MarkerKind::Amusement => {
            ui.ring(p.x, p.y, r * 0.25, r * 0.78, 0.0, TAU, col, 12);
            for a in [0.0, PI * 0.5, PI, PI * 1.5] {
                ui.line(
                    p.x,
                    p.y,
                    p.x + a.cos() * r * 0.76,
                    p.y + a.sin() * r * 0.76,
                    r * 0.12,
                    col,
                );
            }
        }
        MarkerKind::Gang => {
            ui.rect(p.x - r * 0.18, p.y - r * 0.82, r * 0.36, r * 1.64, col);
            ui.rect(p.x - r * 0.82, p.y - r * 0.18, r * 1.64, r * 0.36, col);
        }
        MarkerKind::Abandoned => {
            ui.tri(
                point(-0.86, -0.10),
                point(0.0, -0.86),
                point(0.86, -0.10),
                col,
            );
            ui.rect(p.x - r * 0.62, p.y - r * 0.08, r * 1.24, r * 0.82, col);
            ui.rect(p.x - r * 0.16, p.y + r * 0.22, r * 0.32, r * 0.52, INK);
        }
        MarkerKind::Secret => {
            ui.tri(point(0.0, -0.9), point(0.72, 0.0), point(0.0, 0.9), col);
            ui.tri(point(0.0, -0.9), point(-0.72, 0.0), point(0.0, 0.9), col);
            ui.text(
                FONT_BOLD,
                p.x,
                p.y - r * 0.52,
                r * 1.1,
                INK,
                Align::Center,
                "?",
            );
        }
        MarkerKind::Restaurant => {
            ui.rect(p.x - r * 0.18, p.y - r * 0.85, r * 0.36, r * 1.7, col);
            ui.ring(p.x, p.y + r * 0.52, r * 0.14, r * 0.34, PI, TAU, col, 8);
            ui.line(
                p.x - r * 0.68,
                p.y - r * 0.28,
                p.x + r * 0.68,
                p.y - r * 0.28,
                r * 0.18,
                col,
            );
        }
        MarkerKind::CarDealership => {
            ui.rect(p.x - r * 0.75, p.y - r * 0.22, r * 1.5, r * 0.62, col);
            ui.rect(p.x - r * 0.46, p.y - r * 0.58, r * 0.92, r * 0.42, col);
            ui.circle(p.x - r * 0.48, p.y + r * 0.42, r * 0.2, col, 8);
            ui.circle(p.x + r * 0.48, p.y + r * 0.42, r * 0.2, col, 8);
        }
        MarkerKind::NuclearSite => {
            ui.circle(p.x, p.y, r * 0.22, INK, 8);
            for a in [0.0, PI / 3.0, PI * 2.0 / 3.0] {
                let direction = Vec2::new(a.cos(), a.sin());
                let start = p + direction * r * 0.34;
                let end = p + direction * r * 0.82;
                ui.line(start.x, start.y, end.x, end.y, r * 0.30, col);
            }
        }
        MarkerKind::HorrorHouse => {
            ui.tri(
                point(-0.86, -0.08),
                point(0.0, -0.82),
                point(0.86, -0.08),
                col,
            );
            ui.rect(p.x - r * 0.62, p.y - r * 0.05, r * 1.24, r * 0.84, col);
            ui.rect(p.x - r * 0.14, p.y + r * 0.22, r * 0.28, r * 0.57, INK);
        }
        MarkerKind::DangerZone => {
            ui.tri(
                point(0.0, -0.88),
                point(-0.82, 0.72),
                point(0.82, 0.72),
                col,
            );
            ui.rect(p.x - r * 0.10, p.y - r * 0.30, r * 0.20, r * 0.62, INK);
            ui.circle(p.x, p.y + r * 0.52, r * 0.10, INK, 8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(view: &mut MapView, p: Vec2) {
        view.update(p, true, 0.0);
        view.update(p, false, 0.0);
    }

    #[test]
    fn opening_with_button_held_ignores_release_and_reset_preserves_waypoint() {
        let mut view = MapView::default();
        let center = rect_center(FULL_MAP_RECT);
        view.update(center, true, 0.0);
        view.update(center, false, 0.0);
        assert_eq!(view.waypoint(), None);
        click(&mut view, center);
        assert_eq!(view.waypoint(), Some(Vec3::ZERO));
        view.update(center, false, 4.0);
        view.reset_view();
        assert_eq!(view.waypoint(), Some(Vec3::ZERO));
        assert_eq!(
            view.full_projection().visible_uv(),
            Some((Vec2::ZERO, Vec2::ONE))
        );
    }

    #[test]
    fn zoom_anchors_cursor_and_pan_stays_inside_texture() {
        let mut view = MapView::default();
        let p = rect_center(FULL_MAP_RECT) + Vec2::new(123.0, -89.0);
        let before = view.full_projection().uv_at(p);
        view.update(p, false, 2.0);
        assert!(view.full_projection().uv_at(p).distance(before) < 1e-6);
        view.update(p, true, 0.0);
        view.update(p + Vec2::splat(2000.0), true, 0.0);
        assert!(
            view.full_projection()
                .uv_at(rect_center(FULL_MAP_RECT) - Vec2::splat(300.0))
                .length()
                < 1e-6
        );
        view.update(p, true, 0.0);
        view.update(p, false, 0.0);
        assert_eq!(
            view.waypoint(),
            None,
            "a drag returning to its origin must not place a waypoint"
        );
    }

    #[test]
    fn click_uses_world_coordinates_and_clear_button_respects_press_origin() {
        let mut view = MapView::new(240.0);
        let p = rect_center(FULL_MAP_RECT) + Vec2::new(150.0, -150.0);
        view.update(p, false, 0.0);
        click(&mut view, Vec2::ZERO);
        assert_eq!(view.waypoint(), None);
        click(&mut view, p);
        assert_eq!(view.waypoint(), Some(Vec3::new(120.0, 0.0, -120.0)));
        let clear = rect_center(CLEAR_WAYPOINT_RECT);
        view.update(Vec2::ZERO, true, 0.0);
        view.update(clear, false, 0.0);
        assert!(view.waypoint().is_some());
        click(&mut view, clear);
        assert_eq!(view.waypoint(), None);
    }

    #[test]
    fn programmatic_waypoint_is_finite_and_clamped_to_the_city() {
        let mut view = MapView::new(240.0);
        view.set_waypoint(Vec3::new(50.0, 99.0, -80.0));
        assert_eq!(view.waypoint(), Some(Vec3::new(50.0, 0.0, -80.0)));
        view.set_waypoint(Vec3::new(1000.0, 0.0, -1000.0));
        assert_eq!(view.waypoint(), Some(Vec3::new(240.0, 0.0, -240.0)));
        view.set_waypoint(Vec3::new(f32::NAN, 0.0, 0.0));
        assert_eq!(view.waypoint(), Some(Vec3::new(240.0, 0.0, -240.0)));
    }

    #[test]
    fn minimap_projection_is_camera_up_and_uvs_are_cropped_to_the_texture() {
        let rect = [22.0, 20.0, 196.0, 196.0];
        let center = Vec2::new(0.02, 0.97);
        let yaw = 0.63_f32;
        let view = Projection::new(rect, center, 616.0, PI + yaw);
        let ahead = center + Vec2::new(yaw.sin(), yaw.cos()) * 0.12;
        let p = view.project(ahead) - view.center();
        assert!(p.x.abs() < 1e-4 && p.y < 0.0);
        let right = center + Vec2::new(-yaw.cos(), yaw.sin()) * 0.12;
        let p = view.project(right) - view.center();
        assert!(p.y.abs() < 1e-4 && p.x > 0.0);
        let (lo, hi) = view.visible_uv().unwrap();
        assert_eq!(lo.x, 0.0);
        assert_eq!(hi.y, 1.0);
        assert!(lo.y > 0.0 && hi.x < 1.0);
    }

    #[test]
    fn danger_overlay_accepts_only_valid_world_rectangles() {
        let mut view = MapView::default();
        let zone = [-438.0, -438.0, -334.0, -334.0];
        view.set_danger_zone(Some(zone));
        assert_eq!(view.danger_zone, Some(zone));
        view.set_danger_zone(Some([0.0, 0.0, -1.0, 2.0]));
        assert_eq!(view.danger_zone, None);
        view.set_danger_zone(Some([0.0, f32::NAN, 1.0, 2.0]));
        assert_eq!(view.danger_zone, None);
    }

    #[test]
    fn new_landmark_markers_have_distinct_colours() {
        let colors = [
            MarkerKind::Restaurant.color(),
            MarkerKind::CarDealership.color(),
            MarkerKind::NuclearSite.color(),
            MarkerKind::HorrorHouse.color(),
            MarkerKind::DangerZone.color(),
        ];
        for (i, color) in colors.iter().enumerate() {
            assert!(color[3] > 0.99);
            assert!(!colors[..i].contains(color));
        }
    }
}
