use bevy::app::AppExit;
use bevy::prelude::*;

use crate::statistic::ProjectileStatistics;
use crate::systems::ControllerState;
use crate::systems::patrol::PatrolRobot;

#[derive(Resource, Clone, Debug)]
pub struct BenchmarkState {
    pub running: bool,
    pub target_duration: f32,
    pub elapsed_time: f32,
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
            target_duration: 30.0,
            elapsed_time: 0.0,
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
        self.elapsed_time = 0.0;
        self.start_launch_count = stats.launch_count;
        self.start_accurate_count = stats.accurate_count;
        self.session_shots = 0;
        self.session_hits = 0;
        self.is_finished = false;
    }

    pub fn stop(&mut self) {
        self.running = false;
    }

    pub fn reset(&mut self, stats: &mut ProjectileStatistics) {
        self.running = false;
        self.elapsed_time = 0.0;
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
    if benchmark.running {
        controller.controlled.shoot = true;
    }
}

pub fn update_benchmark_system(
    time: Res<Time>,
    stats: Res<ProjectileStatistics>,
    mut benchmark: ResMut<BenchmarkState>,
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

    if !benchmark.running {
        return;
    }

    benchmark.elapsed_time += time.delta_secs();
    benchmark.session_shots = stats.launch_count.saturating_sub(benchmark.start_launch_count);
    benchmark.session_hits = stats.accurate_count.saturating_sub(benchmark.start_accurate_count);

    if benchmark.elapsed_time >= benchmark.target_duration {
        benchmark.running = false;
        benchmark.is_finished = true;
        info!(
            "BENCHMARK_COMPLETE duration={:.2}s shots={} hits={} accuracy={:.2}%",
            benchmark.elapsed_time,
            benchmark.session_shots,
            benchmark.session_hits,
            benchmark.accuracy_pct(),
        );
        if benchmark.auto_exit {
            exit.write(AppExit::Success);
        }
    }
}
