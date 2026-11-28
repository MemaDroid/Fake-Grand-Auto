//! Shared sight query for in-game actors.

use std::f32::consts::PI;

use glam::Vec3;

use super::world::World;

/// Tests 3D range first, then world occlusion. Pass eye/target heights in the endpoints.
/// This has no facing, memory, or wanted-level policy.
pub fn has_sight(world: &World, eye: Vec3, target: Vec3, max_distance: f32) -> bool {
    max_distance.is_finite()
        && max_distance > 0.0
        && eye.distance_squared(target) < max_distance * max_distance
        && !world.seg_blocked(eye, target)
}

pub fn pursuit_direction(world: &World, position: Vec3, target: Vec3, allies: &[Vec3], phase: f32) -> Vec3 {
    let desired = Vec3::new(target.x - position.x, 0.0, target.z - position.z).normalize_or_zero();
    if desired == Vec3::ZERO {
        return Vec3::ZERO;
    }
    let side = if phase.sin() >= 0.0 { 1.0 } else { -1.0 };
    let mut best = desired;
    let mut best_score = f32::NEG_INFINITY;
    for offset in [0.0, side * PI / 3.0, -side * PI / 3.0, side * PI / 2.0, -side * PI / 2.0, PI] {
        let candidate = Vec3::new(desired.x * offset.cos() + desired.z * offset.sin(), 0.0, desired.z * offset.cos() - desired.x * offset.sin());
        let blocked = world.seg_blocked(position + Vec3::Y * 0.8, position + candidate * 4.5 + Vec3::Y * 0.8);
        let score = candidate.dot(desired) - if blocked { 2.5 } else { 0.0 } - offset.abs() * 0.06;
        if score > best_score {
            best_score = score;
            best = candidate;
        }
    }
    let mut separation = Vec3::ZERO;
    let mut center = Vec3::ZERO;
    let mut count = 0.0;
    for ally in allies {
        let away = position - *ally;
        let distance = away.length();
        if distance > 0.01 && distance < 1.6 {
            separation += away / distance * (1.6 - distance);
        }
        if away.length() < 30.0 {
            center += *ally;
            count += 1.0;
        }
    }
    if count > 0.0 {
        let cohesion = center / count - position;
        if cohesion.length() > 7.0 {
            best += Vec3::new(cohesion.x, 0.0, cohesion.z).normalize_or_zero() * 0.22;
        }
    }
    (best + separation * 1.8).normalize_or_zero()
}
