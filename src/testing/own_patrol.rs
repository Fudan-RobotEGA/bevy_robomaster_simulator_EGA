use bevy::prelude::*;

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn next_unit_f32(state: &mut u64) -> f32 {
    ((splitmix64(state) >> 40) as f32) / ((1u32 << 24) as f32)
}

struct Route {
    entity: Entity,
    center: Vec3,
    right: Vec3,
    direction: f32,
    target_along: f32,
    rng_state: u64,
}

#[derive(Resource)]
pub struct OwnPatrol {
    pub speed_mps: f32,
    pub span_m: f32,
    pub accel_override_mps2: Option<f32>,
    pub random_turnaround: bool,
    pub seed: u64,
    enabled: bool,
    route: Option<Route>,
}

impl Default for OwnPatrol {
    fn default() -> Self {
        Self {
            speed_mps: 1.5,
            span_m: 3.0,
            accel_override_mps2: None,
            random_turnaround: false,
            seed: 1,
            enabled: false,
            route: None,
        }
    }
}

impl OwnPatrol {
    pub fn active(&self) -> bool {
        self.enabled
    }

    pub fn effective_acceleration(&self, default_acceleration: f32) -> f32 {
        self.accel_override_mps2.unwrap_or(default_acceleration).max(0.1)
    }

    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        self.route = None;
    }

    pub fn stop(&mut self) {
        self.enabled = false;
        self.route = None;
    }

    fn pick_next_target(along: f32, direction: f32, half_span: f32, rng: &mut u64) -> f32 {
        let wall = direction * half_span;
        let avail = (wall - along) * direction;
        if avail <= 0.05 {
            return wall;
        }
        let min_leg = (0.35 * (half_span * 2.0)).max(0.45).min(avail);
        let u = next_unit_f32(rng);
        let leg = min_leg + u * (avail - min_leg).max(0.0);
        (along + direction * leg).clamp(-half_span, half_span)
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
        let half_span = self.span_m * 0.5;
        let random_mode = self.random_turnaround;
        let seed = self.seed;
        let eff_accel = self.effective_acceleration(acceleration);
        let route = self.route.get_or_insert_with(|| {
            let mut rng_state = seed ^ 0xA5A5_5A5A_1234_5678;
            let direction = if random_mode && (splitmix64(&mut rng_state) & 1) == 1 {
                -1.0
            } else {
                1.0
            };
            let target_along = if random_mode {
                Self::pick_next_target(0.0, direction, half_span, &mut rng_state)
            } else {
                direction * half_span
            };
            Route {
                entity,
                center: position,
                right: initial_right.with_y(0.0).normalize_or_zero(),
                direction,
                target_along,
                rng_state,
            }
        });
        let offset = position - route.center;
        let along = offset.dot(route.right);
        let mut remaining = (route.target_along - along) * route.direction;
        if remaining <= 0.015 {
            route.direction = -route.direction;
            route.target_along = if random_mode {
                Self::pick_next_target(along, route.direction, half_span, &mut route.rng_state)
            } else {
                route.direction * half_span
            };
            remaining = (route.target_along - along) * route.direction;
        }
        let speed = self.speed_mps.min(max_speed);
        let limit = (2.0 * eff_accel * remaining.max(0.0)).sqrt().min(speed);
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

    #[test]
    fn random_turnaround_is_deterministic_and_bounded() {
        let mut world = World::new();
        let vehicle = world.spawn_empty().id();
        let run = |seed: u64| {
            let mut patrol = OwnPatrol {
                speed_mps: 2.2,
                span_m: 1.8,
                accel_override_mps2: Some(15.0),
                random_turnaround: true,
                seed,
                ..Default::default()
            };
            patrol.toggle();
            assert_eq!(patrol.effective_acceleration(6.0), 15.0);
            let mut pos = Vec3::ZERO;
            let mut xs = Vec::new();
            for _ in 0..400 {
                let v = patrol.velocity(vehicle, pos, Vec3::X, 4.0, 6.0).unwrap();
                pos += v * 0.02;
                assert!(pos.x.abs() <= 0.95, "own patrol escaped span: {}", pos.x);
                xs.push(pos.x);
            }
            xs
        };
        let a = run(42);
        let b = run(42);
        let c = run(99);
        assert_eq!(a, b);
        assert_ne!(a, c);
    }
}
