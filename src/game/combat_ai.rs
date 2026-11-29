//! Shared sight query for in-game actors.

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
