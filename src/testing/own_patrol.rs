use bevy::prelude::*;

struct Route {
    entity: Entity,
    center: Vec3,
    right: Vec3,
    direction: f32,
}

#[derive(Resource)]
pub struct OwnPatrol {
    pub speed_mps: f32,
    pub span_m: f32,
    enabled: bool,
    route: Option<Route>,
}

impl Default for OwnPatrol {
    fn default() -> Self {
        Self { speed_mps: 1.5, span_m: 3.0, enabled: false, route: None }
    }
}

impl OwnPatrol {
    pub fn active(&self) -> bool {
        self.enabled
    }

    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        self.route = None;
    }

    pub fn stop(&mut self) {
        self.enabled = false;
        self.route = None;
    }

    pub fn velocity(
        &mut self,
        entity: Entity,
        position: Vec3,
        initial_right: Vec3,
        max_speed: f32,
        acceleration: f32,
    ) -> Option<Vec3> {
        if !self.enabled {
            return None;
        }
        if self.route.as_ref().is_some_and(|route| route.entity != entity) {
            self.stop();
            return None;
        }
        let position = position.with_y(0.0);
        let route = self.route.get_or_insert_with(|| Route {
            entity,
            center: position,
            right: initial_right.with_y(0.0).normalize_or_zero(),
            direction: 1.0,
        });
        let offset = position - route.center;
        let along = offset.dot(route.right);
        let half_span = self.span_m * 0.5;
        let mut remaining = half_span - along * route.direction;
        if remaining <= 0.015 {
            route.direction = -route.direction;
            remaining = half_span - along * route.direction;
        }
        let speed = self.speed_mps.min(max_speed);
        let limit = (2.0 * acceleration * remaining.max(0.0)).sqrt().min(speed);
        let cross_track = offset - along * route.right;
        Some((route.right * (limit * route.direction) - cross_track * 2.0).clamp_length_max(speed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_center_reverses_and_stops_on_vehicle_change() {
        let mut world = World::new();
        let vehicle = world.spawn_empty().id();
        let other = world.spawn_empty().id();
        let mut patrol = OwnPatrol::default();
        patrol.toggle();
        assert_eq!(patrol.velocity(vehicle, Vec3::ZERO, Vec3::X, 4.0, 8.0), Some(Vec3::X * 1.5));
        assert_eq!(patrol.velocity(vehicle, Vec3::X * 1.5, Vec3::Z, 4.0, 8.0), Some(-Vec3::X * 1.5));
        assert!(patrol.velocity(other, Vec3::ZERO, Vec3::Z, 4.0, 8.0).is_none());
        assert!(!patrol.active());
    }
}
