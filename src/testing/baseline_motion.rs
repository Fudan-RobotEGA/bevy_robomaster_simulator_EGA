use bevy::prelude::{Resource, Vec2, Vec3};
use clap::ValueEnum;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use serde::Serialize;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub const LINEAR_ACCEL_LIMIT: f32 = 6.0;
pub const ANGULAR_ACCEL_LIMIT: f32 = 20.0;
const LAG_S: f32 = 0.18;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Stationary,
    Linear,
    Spin,
    Translation,
    Rotation,
    Combined,
    LinearMulti,
    SpinMulti,
    PeriodicSpin,
    StartStopReversal,
    #[serde(rename = "combined")]
    CombinedLong,
    PeriodicStrafe,
    OrbitArc,
    EvasiveCombined,
    AsymmetricStrafeSpin,
    ExtremeRangeCombined,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Segment<T> {
    pub start_tick: u32,
    pub end_tick: u32,
    pub start_time_s: f64,
    pub end_time_s: f64,
    #[serde(flatten)]
    pub command: T,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Translation {
    kind: &'static str,
    speed_m_s: f32,
    heading_rad: f32,
    turn_rad_s: f32,
}

impl Translation {
    fn velocity(&self, time_s: f32) -> Vec3 {
        let (sin, cos) = (self.heading_rad + self.turn_rad_s * time_s).sin_cos();
        self.speed_m_s * Vec3::new(sin, 0.0, cos)
    }
}

#[derive(Debug, PartialEq, Serialize)]
pub struct RotationCommand {
    kind: &'static str,
    base_rad_s: f32,
    amplitude_rad_s: f32,
    frequency_hz: f32,
    sweep_hz_s: f32,
    phase_rad: f32,
}

impl RotationCommand {
    fn rate(&self, time_s: f32) -> f32 {
        let phase = self.phase_rad
            + TAU * time_s * (self.frequency_hz + 0.5 * self.sweep_hz_s * time_s);
        self.base_rad_s + self.amplitude_rad_s * phase.sin()
    }
}

#[derive(Resource, Debug, PartialEq, Serialize)]
pub struct MotionPlan {
    translation: Vec<Segment<Translation>>,
    rotation: Vec<Segment<RotationCommand>>,
}

fn segments<T>(
    seed: u64,
    steps: u32,
    step_s: f64,
    random_duration: Option<(u32, u32)>,
    mut command: impl FnMut(usize, &mut StdRng) -> T,
) -> Vec<Segment<T>> {
    let mut rng = StdRng::seed_from_u64(seed);
    let mut plan = Vec::new();
    let mut start = 0_u32;
    while start < steps {
        let duration = random_duration.map_or(steps, |(lo, hi)| rng.random_range(lo..=hi));
        let end = start.saturating_add(duration).min(steps);
        plan.push(Segment {
            start_tick: start,
            end_tick: end,
            start_time_s: f64::from(start) * step_s,
            end_time_s: f64::from(end) * step_s,
            command: command(plan.len(), &mut rng),
        });
        start = end;
    }
    plan
}

impl MotionPlan {
    pub fn new(profile: Profile, seed: u64, steps: u32, step_s: f64) -> Self {
        let translation = matches!(profile, Profile::Translation | Profile::Combined | Profile::CombinedLong);
        let reversal = profile == Profile::StartStopReversal;
        let periodic = matches!(profile, Profile::PeriodicSpin | Profile::CombinedLong);
        let rotation = matches!(profile, Profile::Rotation | Profile::Combined);
        Self {
            translation: segments(
                seed,
                steps,
                step_s,
                if reversal {
                    Some((ticks(0.55, step_s), ticks(0.95, step_s)))
                } else {
                    translation.then_some((ticks(0.65, step_s), ticks(1.35, step_s)))
                },
                |index, rng| {
                    let (kind, speed, heading, turn) = if reversal {
                        let direction = if seed % 2 == 0 { 0.35 } else { -0.35 };
                        match index % 6 {
                            0 => ("start", 2.4, direction, 0.0),
                            1 => ("reverse", 2.4, direction + PI, 0.0),
                            2 => ("stop", 0.0, 0.0, 0.0),
                            3 => ("start", 2.4, direction + PI, 0.0),
                            4 => ("reverse", 2.4, direction, 0.0),
                            _ => ("stop", 0.0, 0.0, 0.0),
                        }
                    } else if profile == Profile::LinearMulti {
                        let (speed, heading) = [
                            (0.6, FRAC_PI_2), (1.25, 0.0), (1.7, 0.36),
                            (2.15, -FRAC_PI_2), (2.5, PI - 0.25), (3.0, PI),
                        ][(seed % 6) as usize];
                        ("constant_lane", speed, heading, 0.0)
                    } else if translation {
                        let speed = rng.random_range(1.0..3.5);
                        match index % 5 {
                            0 => ("forward", speed, 0.0, 0.0),
                            1 => ("reverse", speed, PI, 0.0),
                            2 => ("diagonal", speed, rng.random_range(0.35..1.2) * sign(rng), 0.0),
                            3 => ("arc", speed, rng.random_range(0.0..TAU), rng.random_range(0.8..1.7) * sign(rng)),
                            _ => ("pause", 0.0, 0.0, 0.0),
                        }
                    } else if matches!(profile, Profile::Linear) {
                        ("linear", 1.0, FRAC_PI_2, 0.0)
                    } else {
                        ("stationary", 0.0, 0.0, 0.0)
                    };
                    Translation {
                        kind,
                        speed_m_s: speed,
                        heading_rad: heading,
                        turn_rad_s: turn,
                    }
                },
            ),
            rotation: segments(
                seed ^ 0xa076_1d64_78bd_642f,
                steps,
                step_s,
                if periodic {
                    Some((ticks(10., step_s), ticks(10., step_s)))
                } else {
                    (rotation || reversal).then_some((ticks(0.95, step_s), ticks(1.75, step_s)))
                },
                |index, rng| {
                    let mut command = RotationCommand {
                        kind: "stationary",
                        base_rad_s: 0.0,
                        amplitude_rad_s: 0.0,
                        frequency_hz: 0.0,
                        sweep_hz_s: 0.0,
                        phase_rad: 0.0,
                    };
                    if periodic && index == 0 {
                        const FREQUENCIES: [f32; 6] = [0.5, 0.7, 0.9, 1.1, 1.3, 1.5];
                        let frequency = FREQUENCIES[(seed % 6) as usize];
                        command.kind = "long_harmonic";
                        command.base_rad_s = rng.random_range(3.0..5.5) * sign(rng);
                        command.amplitude_rad_s = rng.random_range(1.5_f32..4.0).min(20.0 / (TAU * frequency));
                        command.frequency_hz = frequency;
                    } else if reversal {
                        let direction = if index % 4 == 0 { 1. } else { -1. };
                        if index % 4 != 2 {
                            command.kind = if index % 4 == 1 { "reverse" } else { "start" };
                            command.base_rad_s = 7. * direction;
                        } else {
                            command.kind = "stop";
                        }
                    } else if profile == Profile::SpinMulti {
                        command.kind = "constant_spin";
                        command.base_rad_s = [-2., 4., -6., 8., -10., 12.][(seed % 6) as usize];
                    } else if rotation {
                        let direction = sign(rng);
                        match index % 5 {
                            0 => {
                                command.kind = "spin";
                                command.base_rad_s = rng.random_range(3.0..9.0);
                            }
                            1 => {
                                command.kind = "reverse";
                                command.base_rad_s = -rng.random_range(3.0..9.0);
                            }
                            2 => command.kind = "pause",
                            phase => {
                                command.kind = if phase == 3 { "harmonic" } else { "chirp" };
                                command.base_rad_s = rng.random_range(3.0..5.0) * direction;
                                command.amplitude_rad_s = rng.random_range(1.5..4.0);
                                command.frequency_hz = rng.random_range(0.6..1.4);
                                command.phase_rad = rng.random_range(0.0..TAU);
                                if phase == 4 {
                                    command.sweep_hz_s = rng.random_range(0.5..1.1);
                                }
                            }
                        }
                    } else if matches!(profile, Profile::Spin) {
                        command.kind = "constant_spin";
                        command.base_rad_s = 6.0;
                    }
                    command
                },
            ),
        }
    }

    pub fn commands(&self, tick: u32, step_s: f32) -> (Vec3, f32) {
        let translation = &self.translation[self.translation.partition_point(|part| part.end_tick <= tick)];
        let rotation = &self.rotation[self.rotation.partition_point(|part| part.end_tick <= tick)];
        (
            translation.command.velocity((tick - translation.start_tick) as f32 * step_s),
            rotation.command.rate((tick - rotation.start_tick) as f32 * step_s),
        )
    }
}

fn sign(rng: &mut StdRng) -> f32 {
    if rng.random::<bool>() { 1.0 } else { -1.0 }
}

/// Change lane direction inside the braking envelope, preserving the programmed speed.
pub fn lane_velocity(position: Vec2, commanded: Vec2, direction: &mut f32) -> Vec2 {
    let axis = commanded.normalize();
    let center = Vec2::new(0., -5.);
    let endpoint = (0.95 / axis.x.abs()).min(1.4 / axis.y.abs());
    if (position - center).dot(axis) * *direction >= endpoint - 0.04 {
        *direction = -*direction;
    }
    commanded * *direction
}

fn lane_splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn lane_next_unit(state: &mut u64) -> f32 {
    ((lane_splitmix64(state) >> 40) as f32) / ((1u32 << 24) as f32)
}

/// Stage 8 steady corridor (extended in Stage 28 with optional deterministic random ADAD turnarounds).
#[derive(Clone, Copy)]
pub(crate) struct CruiseLane {
    center: Vec2,
    axis: Vec2,
    half_length: f32,
    acceleration: f32,
    random_turnaround: bool,
    target_s: f32,
    rng_state: u64,
}

impl CruiseLane {
    pub(crate) fn new(center: Vec2, seed: u64, distance: f32) -> Self {
        let (half_length, max_angle) = if distance < 3.2 {
            (2.16, 0.024)
        } else if distance < 5. {
            (3.25, 0.080)
        } else {
            (3.80, 0.110)
        };
        let angle = ((seed % 17) as f32 / 8. - 1.) * max_angle;
        let (sin, cos) = angle.sin_cos();
        Self {
            center,
            axis: Vec2::new(cos, sin),
            half_length,
            acceleration: 36.,
            random_turnaround: false,
            target_s: half_length,
            rng_state: 0,
        }
    }

    pub(crate) fn custom(center: Vec2, axis: Vec2, half_length: f32, acceleration: f32) -> Self {
        let hl = half_length.max(0.4);
        Self {
            center,
            axis: axis.normalize_or(Vec2::X),
            half_length: hl,
            acceleration: acceleration.max(4.0),
            random_turnaround: false,
            target_s: hl,
            rng_state: 0,
        }
    }

    pub(crate) fn custom_random(
        center: Vec2, axis: Vec2, half_length: f32, acceleration: f32, seed: u64, initial_dir: f32,
    ) -> Self {
        let hl = half_length.max(0.4);
        let mut rng_state = seed ^ 0x517C_C1B7_2722_0A95;
        let target_s = Self::pick_target(0.0, initial_dir, hl, &mut rng_state);
        Self {
            center,
            axis: axis.normalize_or(Vec2::X),
            half_length: hl,
            acceleration: acceleration.max(4.0),
            random_turnaround: true,
            target_s,
            rng_state,
        }
    }

    fn pick_target(from_s: f32, dir: f32, half_length: f32, rng: &mut u64) -> f32 {
        let wall = dir * half_length;
        let avail = ((wall - from_s) * dir).max(0.0);
        if avail <= 0.05 {
            return wall;
        }
        let min_leg = (0.35 * (2.0 * half_length)).max(0.45).min(avail);
        let u = lane_next_unit(rng);
        let leg = min_leg + u * (avail - min_leg).max(0.0);
        (from_s + dir * leg).clamp(-half_length, half_length)
    }

    pub(crate) fn axis(self) -> Vec2 {
        self.axis
    }

    pub(crate) fn half_length(self) -> f32 {
        self.half_length
    }

    pub(crate) fn velocity(&mut self, position: Vec2, velocity: Vec2, speed: f32, direction: &mut f32, dt: f32) -> Vec2 {
        let accel = self.acceleration;
        let pos_s = (position - self.center).dot(self.axis);
        let current = velocity.dot(self.axis);
        let goal_s = if self.random_turnaround { self.target_s } else { *direction * self.half_length };
        let mut remaining = (goal_s - pos_s) * *direction;
        if remaining < 0.008 && current.abs() <= accel * dt * 1.5 {
            *direction = -*direction;
            if self.random_turnaround {
                self.target_s = Self::pick_target(pos_s, *direction, self.half_length, &mut self.rng_state);
            }
            let next_goal = if self.random_turnaround { self.target_s } else { *direction * self.half_length };
            remaining = (next_goal - pos_s) * *direction;
        }
        let step = accel * dt;
        let safe = (step * step + 2. * accel * remaining.max(0.)).sqrt() - step;
        let demand = *direction * speed.min(safe);
        self.axis * (current + (demand - current).clamp(-step, step))
    }
}

fn ticks(seconds: f64, step_s: f64) -> u32 {
    ((seconds / step_s).round() as u32).max(1)
}

pub const PLANE_MIN: Vec2 = Vec2::new(-0.95, -6.4);
pub const PLANE_MAX: Vec2 = Vec2::new(0.95, -3.6);

pub fn smooth_velocity(position: Vec2, current: Vec2, desired: Vec2, dt: f32) -> Vec2 {
    let gain = -(-dt / LAG_S).exp_m1();
    bounded_velocity(position, current, (desired - current) * gain, dt)
}

/// The steady-data preset reaches the exact cruise rate within the same braking envelope.
pub fn cruise_velocity(position: Vec2, current: Vec2, desired: Vec2, dt: f32) -> Vec2 {
    bounded_velocity(position, current, desired - current, dt)
}

fn bounded_velocity(position: Vec2, current: Vec2, correction: Vec2, dt: f32) -> Vec2 {
    bounded_velocity_at(position, current, correction, dt, LINEAR_ACCEL_LIMIT)
}

pub(crate) fn scripted_strafe_velocity(
    position: Vec2, current: Vec2, desired: Vec2, dt: f32, acceleration: f32,
) -> Vec2 {
    bounded_velocity_at(position, current, desired - current, dt, acceleration)
}

fn bounded_velocity_at(
    position: Vec2, current: Vec2, correction: Vec2, dt: f32, acceleration: f32,
) -> Vec2 {
    // Reserve equal braking authority on both axes. Bound speed by the distance
    // needed for this step and the subsequent stop, even after a command changes.
    let axis_accel = acceleration * std::f32::consts::FRAC_1_SQRT_2;
    let safe_speed = |remaining: Vec2| {
        let term = axis_accel * dt;
        let speed = |d: f32| (term * term + 2.0 * axis_accel * d.max(0.0)).sqrt() - term;
        Vec2::new(speed(remaining.x), speed(remaining.y))
    };
    let low = -safe_speed(position - PLANE_MIN);
    let high = safe_speed(PLANE_MAX - position);
    let step = Vec2::splat(axis_accel * dt);
    (current + correction.clamp(-step, step))
        .clamp(low, high)
        .clamp_length_max(3.5)
}

pub fn smooth_rate(current: f32, desired: f32, dt: f32) -> f32 {
    let gain = -(-dt / LAG_S).exp_m1();
    let limit = ANGULAR_ACCEL_LIMIT * dt;
    current + ((desired - current) * gain).clamp(-limit, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage8_corridor_has_sustained_cruise_for_every_speed() {
        const STEPS: usize = 2160;
        let dt = 1. / 120.;
        for distance in [2.1, 3.43, 5.22] {
            for seed in 0..6 {
                let center = Vec2::new(0., -distance);
                let mut lane = CruiseLane::new(center, seed, distance);
                let plan = MotionPlan::new(Profile::LinearMulti, seed, STEPS as u32, dt as f64);
                let speed = plan.commands(0, dt).0.length();
                let (mut position, mut velocity, mut direction) = (center, Vec2::ZERO, 1.);
                let mut truth = vec![];
                for _ in 0..STEPS {
                    velocity = lane.velocity(position, velocity, speed, &mut direction, dt);
                    position += velocity * dt;
                    truth.push(velocity);
                }
                let steady = (0..STEPS).filter(|&i| {
                    truth[i.saturating_sub(42)..=(i + 36).min(STEPS - 1)].iter()
                        .all(|&v| (v - truth[i]).length() <= 0.05)
                }).count();
                assert!(steady * 5 > STEPS * 2, "seed={seed}, range={distance}, steady={steady}");
                for sign in [-1., 1.] {
                    let longest = truth.split(|v| (v.dot(lane.axis) - sign * speed).abs() > 0.01)
                        .map(<[Vec2]>::len).max().unwrap();
                    assert!(longest as f32 * dt > 1.2, "seed={seed}, range={distance}, cruise={longest}");
                }
            }
        }
    }

    #[test]
    fn stage4_presets_cover_speed_bands_and_sustained_periods() {
        let dt = 1.0 / 120.0;
        for seed in 0..6 {
            let linear = MotionPlan::new(Profile::LinearMulti, seed, 1440, dt);
            let spin = MotionPlan::new(Profile::SpinMulti, seed, 1440, dt);
            let periodic = MotionPlan::new(Profile::PeriodicSpin, seed, 1440, dt);
            let command = linear.commands(0, dt as f32).0;
            assert!((0.6..=3.001).contains(&command.length()));
            let mut position = Vec2::new(0., -5.);
            let mut velocity = Vec2::ZERO;
            let mut direction = 1.;
            let mut peak = 0_f32;
            for _ in 0..1440 {
                let goal = lane_velocity(position, Vec2::new(command.x, command.z), &mut direction);
                velocity = cruise_velocity(position, velocity, goal, dt as f32);
                peak = peak.max(velocity.length());
                position += velocity * dt as f32;
                assert!((position.cmpge(PLANE_MIN) & position.cmple(PLANE_MAX)).all());
            }
            assert!((peak - command.length()).abs() < 0.005);
            assert!((2.0..=12.0).contains(&spin.commands(0, dt as f32).1.abs()));
            let wave = &periodic.rotation[0];
            assert_eq!(wave.end_tick, 1200);
            assert!((5.0..=15.0).contains(&(10.0 * wave.command.frequency_hz)));
            assert_eq!(wave.command.kind, "long_harmonic");
            assert_eq!(periodic.rotation[1].command.kind, "stationary");
        }
    }

    #[test]
    fn seeded_schedules_are_independent_and_bounded() {
        let dt = 1.0 / 120.0;
        for seed in [1, 93, 94] {
            let plan = MotionPlan::new(Profile::Combined, seed, 3600, dt);
            assert_eq!(plan, MotionPlan::new(Profile::Combined, seed, 3600, dt));
            assert_ne!(plan, MotionPlan::new(Profile::Combined, seed + 1, 3600, dt));
            assert_eq!(plan.translation, MotionPlan::new(Profile::Translation, seed, 3600, dt).translation);
            assert_eq!(plan.rotation, MotionPlan::new(Profile::Rotation, seed, 3600, dt).rotation);
            let mut position = Vec2::new(0.0, -5.0);
            let mut velocity = Vec2::ZERO;
            let mut rate = 0.0;
            let dt = dt as f32;
            for tick in 0..3600 {
                let (desired, desired_rate) = plan.commands(tick, dt);
                let previous_velocity = velocity;
                let previous_rate = rate;
                velocity = smooth_velocity(position, velocity, Vec2::new(desired.x, desired.z), dt);
                rate = smooth_rate(rate, desired_rate, dt);
                position += velocity * dt;
                assert!((position.cmpge(PLANE_MIN) & position.cmple(PLANE_MAX)).all());
                assert!(velocity.length() <= 3.5001);
                assert!((velocity - previous_velocity).length() <= LINEAR_ACCEL_LIMIT * dt + 1e-4);
                assert!(rate.abs() <= 9.0001);
                assert!((rate - previous_rate).abs() <= ANGULAR_ACCEL_LIMIT * dt + 1e-4);
            }
        }
    }
}
