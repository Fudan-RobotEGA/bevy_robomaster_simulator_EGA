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
        let translation = matches!(profile, Profile::Translation | Profile::Combined);
        let rotation = matches!(profile, Profile::Rotation | Profile::Combined);
        Self {
            translation: segments(
                seed,
                steps,
                step_s,
                translation.then_some((ticks(0.65, step_s), ticks(1.35, step_s))),
                |index, rng| {
                    let (kind, speed, heading, turn) = if translation {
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
                rotation.then_some((ticks(0.95, step_s), ticks(1.75, step_s))),
                |index, rng| {
                    let mut command = RotationCommand {
                        kind: "stationary",
                        base_rad_s: 0.0,
                        amplitude_rad_s: 0.0,
                        frequency_hz: 0.0,
                        sweep_hz_s: 0.0,
                        phase_rad: 0.0,
                    };
                    if rotation {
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

fn ticks(seconds: f64, step_s: f64) -> u32 {
    ((seconds / step_s).round() as u32).max(1)
}

pub const PLANE_MIN: Vec2 = Vec2::new(-0.95, -6.4);
pub const PLANE_MAX: Vec2 = Vec2::new(0.95, -3.6);

pub fn smooth_velocity(position: Vec2, current: Vec2, desired: Vec2, dt: f32) -> Vec2 {
    // Reserve equal braking authority on both axes. Bound speed by the distance
    // needed for this step and the subsequent stop, even after a command changes.
    let axis_accel = LINEAR_ACCEL_LIMIT * std::f32::consts::FRAC_1_SQRT_2;
    let safe_speed = |remaining: Vec2| {
        let term = axis_accel * dt;
        let speed = |d: f32| (term * term + 2.0 * axis_accel * d.max(0.0)).sqrt() - term;
        Vec2::new(speed(remaining.x), speed(remaining.y))
    };
    let low = -safe_speed(position - PLANE_MIN);
    let high = safe_speed(PLANE_MAX - position);
    let gain = -(-dt / LAG_S).exp_m1();
    let step = Vec2::splat(axis_accel * dt);
    (current + ((desired - current) * gain).clamp(-step, step))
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
