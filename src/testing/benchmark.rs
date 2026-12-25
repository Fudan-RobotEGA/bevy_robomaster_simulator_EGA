use avian3d::prelude::CollisionEnd;
use bevy::app::AppExit;
use bevy::prelude::*;

use crate::components::{InFlightProjectile, PendingProjectileLaunches};
use crate::shot_trace::{unix_ns, ShotTrace};
use crate::statistic::ProjectileStatistics;
use crate::systems::ControllerState;
use crate::systems::patrol::PatrolRobot;

#[derive(Resource, Clone, Debug)]
pub struct BenchmarkState {
    pub running: bool,
    /// True after `target_duration` has elapsed while waiting for already-triggered
    /// pending launches and airborne projectiles to finish flying before finalizing.
    pub draining: bool,
    pub target_duration: f32,
    pub elapsed_time: f32,
    pub drain_elapsed_time: f32,
    pub start_launch_count: u32,
    pub start_accurate_count: u32,
    pub session_shots: u32,
    pub session_hits: u32,
    pub is_finished: bool,
    pub pending_auto_start: Option<f32>,
    pub auto_fire: bool,
    pub auto_exit: bool,
    pub warmup_remaining: f32,
}

impl Default for BenchmarkState {
    fn default() -> Self {
        Self {
            running: false,
            draining: false,
            target_duration: 30.0,
            elapsed_time: 0.0,
            drain_elapsed_time: 0.0,
            start_launch_count: 0,
            start_accurate_count: 0,
            session_shots: 0,
            session_hits: 0,
            is_finished: false,
            pending_auto_start: None,
            auto_fire: false,
            auto_exit: false,
            warmup_remaining: 0.0,
        }
    }
}

impl BenchmarkState {
    pub fn start(&mut self, stats: &ProjectileStatistics) {
        self.running = true;
        self.draining = false;
        self.elapsed_time = 0.0;
        self.drain_elapsed_time = 0.0;
        self.start_launch_count = stats.launch_count;
        self.start_accurate_count = stats.accurate_count;
        self.session_shots = 0;
        self.session_hits = 0;
        self.is_finished = false;
    }

    pub fn stop(&mut self) {
        self.running = false;
        self.draining = false;
    }

    pub fn reset(&mut self, stats: &mut ProjectileStatistics) {
        self.running = false;
        self.draining = false;
        self.elapsed_time = 0.0;
        self.drain_elapsed_time = 0.0;
        self.session_shots = 0;
        self.session_hits = 0;
        self.is_finished = false;
        stats.launch_count = 0;
        stats.accurate_count = 0;
        self.start_launch_count = 0;
        self.start_accurate_count = 0;
    }

    pub fn accuracy_pct(&self) -> f32 {
        if self.session_shots == 0 {
            0.0
        } else {
            (self.session_hits as f32 / self.session_shots as f32) * 100.0
        }
    }

    pub fn remaining_time(&self) -> f32 {
        (self.target_duration - self.elapsed_time).max(0.0)
    }
}

pub fn apply_auto_benchmark_input(
    benchmark: Res<BenchmarkState>,
    mut controller: ResMut<ControllerState>,
) {
    if !benchmark.auto_fire {
        return;
    }
    controller.controlled.auto_aim = true;
    controller.controlled.shoot = benchmark.running;
}

/// Clears `InFlightProjectile` once a projectile completes its first collision
/// (armor hit, chassis hit, wall, or ground). Armor hit counting also happens
/// on `CollisionEnd` in the same physics step before `Update` runs.
pub fn on_projectile_flight_end(
    event: On<CollisionEnd>,
    mut commands: Commands,
    in_flight: Query<Entity, With<InFlightProjectile>>,
) {
    for body in [event.body1, event.body2].into_iter().flatten() {
        if in_flight.contains(body) {
            commands.entity(body).remove::<InFlightProjectile>();
        }
    }
}

pub fn update_benchmark_system(
    time: Res<Time>,
    real_time: Res<Time<Real>>,
    stats: Res<ProjectileStatistics>,
    mut shot_trace: ResMut<ShotTrace>,
    mut benchmark: ResMut<BenchmarkState>,
    pending: Option<Res<PendingProjectileLaunches>>,
    in_flight: Query<(), With<InFlightProjectile>>,
    target_ready: Query<(), With<PatrolRobot>>,
    mut exit: MessageWriter<AppExit>,
) {
    if let Some(duration) = benchmark.pending_auto_start {
        if !target_ready.is_empty() {
            if benchmark.warmup_remaining > 0.0 {
                benchmark.warmup_remaining =
                    (benchmark.warmup_remaining - time.delta_secs()).max(0.0);
                return;
            }
            benchmark.pending_auto_start = None;
            benchmark.target_duration = duration;
            benchmark.start(&stats);
            info!("Auto-started benchmark from CLI ({:.1}s)", duration);
        }
    }

    if !benchmark.running && !benchmark.draining {
        return;
    }

    if benchmark.running {
        benchmark.elapsed_time += time.delta_secs();
        if benchmark.elapsed_time >= benchmark.target_duration {
            benchmark.running = false;
            benchmark.draining = true;
            benchmark.drain_elapsed_time = 0.0;
            let pending_count = pending.as_ref().map_or(0, |p| p.launches.len());
            let inflight_count = in_flight.iter().count();
            if pending_count > 0 || inflight_count > 0 {
                info!(
                    "Benchmark firing window ended ({:.2}s); waiting for {} pending + {} in-flight projectiles",
                    benchmark.elapsed_time, pending_count, inflight_count
                );
            }
        }
    } else if benchmark.draining {
        benchmark.drain_elapsed_time += time.delta_secs();
    }

    benchmark.session_shots = stats.launch_count.saturating_sub(benchmark.start_launch_count);
    benchmark.session_hits = stats.accurate_count.saturating_sub(benchmark.start_accurate_count);

    if benchmark.draining {
        let pending_empty = pending.as_ref().is_none_or(|p| p.launches.is_empty());
        let inflight_empty = in_flight.is_empty();
        if pending_empty && inflight_empty {
            benchmark.draining = false;
            benchmark.is_finished = true;
            info!(
                "BENCHMARK_COMPLETE duration={:.2}s shots={} hits={} accuracy={:.2}% drain={:.2}s",
                benchmark.elapsed_time,
                benchmark.session_shots,
                benchmark.session_hits,
                benchmark.accuracy_pct(),
                benchmark.drain_elapsed_time,
            );
            shot_trace.finalize_unresolved(
                unix_ns(),
                real_time.elapsed().as_secs_f64(),
                time.elapsed_secs_f64(),
            );
            if benchmark.auto_exit {
                exit.write(AppExit::Success);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn make_world() -> World {
        let mut world = World::new();
        world.init_resource::<Time>();
        world.init_resource::<Time<Real>>();
        world.init_resource::<ProjectileStatistics>();
        world.insert_resource(ShotTrace::new(None, None));
        world.init_resource::<PendingProjectileLaunches>();
        world.init_resource::<ControllerState>();
        world.init_resource::<Messages<AppExit>>();
        let mut bench = BenchmarkState::default();
        bench.target_duration = 1.0;
        bench.auto_fire = true;
        bench.auto_exit = true;
        bench.start(&ProjectileStatistics::default());
        world.insert_resource(bench);
        world
    }

    #[test]
    fn benchmark_waits_for_inflight_projectiles_and_counts_late_hits() {
        let mut world = make_world();
        let mut schedule = Schedule::default();
        schedule.add_systems((apply_auto_benchmark_input, update_benchmark_system).chain());

        // Simulate 1 shot fired before window ends, still in flight.
        world.resource_mut::<ProjectileStatistics>().increase_launch();
        let proj = world.spawn(InFlightProjectile).id();

        // Advance past target_duration (1.0s): must enter draining, stop shooting, NOT finish yet.
        world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(1.05));
        schedule.run(&mut world);
        {
            let b = world.resource::<BenchmarkState>();
            assert!(!b.running);
            assert!(b.draining);
            assert!(!b.is_finished);
            assert_eq!(b.session_shots, 1);
            assert_eq!(b.session_hits, 0);
        }
        // Next frame apply_auto_benchmark_input must clear shoot=false while draining.
        world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(0.10));
        schedule.run(&mut world);
        assert!(!world.resource::<ControllerState>().controlled.shoot);
        assert!(world.resource::<BenchmarkState>().draining);
        assert!(!world.resource::<BenchmarkState>().is_finished);

        // Now the in-flight projectile lands and hits the armor!
        world.resource_mut::<ProjectileStatistics>().increase_accurate();
        world.entity_mut(proj).remove::<InFlightProjectile>();
        world.resource_mut::<Time>().advance_by(Duration::from_secs_f32(0.05));
        schedule.run(&mut world);
        {
            let b = world.resource::<BenchmarkState>();
            assert!(!b.running);
            assert!(!b.draining);
            assert!(b.is_finished);
            assert_eq!(b.session_shots, 1);
            assert_eq!(b.session_hits, 1);
            assert!((b.elapsed_time - 1.05).abs() < 1e-4, "elapsed_time must stay frozen at firing window");
            assert!(b.drain_elapsed_time >= 0.14);
        }
    }
}
