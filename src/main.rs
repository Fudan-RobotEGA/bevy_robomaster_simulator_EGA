#![allow(dead_code)]
mod capture;
mod components;
mod config;
mod handler;
mod robomaster;
mod scene;
mod setup;
mod shot_trace;
mod statistic;
mod systems;
mod telemetry;
mod testing;
mod util;

#[cfg(feature = "ros2")]
mod ros2;
#[cfg(feature = "talos")]
mod talos;

use avian3d::prelude::*;
use bevy::diagnostic::{FrameTimeDiagnosticsPlugin, LogDiagnosticsPlugin};
use bevy::app::{ScheduleRunnerPlugin, TaskPoolOptions, TaskPoolPlugin, TaskPoolThreadAssignmentPolicy};
use bevy::window::ExitCondition;
use bevy::prelude::*;
use bevy::render::diagnostic::RenderDiagnosticsPlugin;
use bevy::render::settings::{InstanceFlags, RenderCreation, WgpuSettings, WgpuSettingsPriority};
use bevy::render::{RenderPlugin, RenderSystems};
use bevy::window::PresentMode;
use bevy::winit::WinitSettings;
use bevy_inspector_egui::bevy_egui::EguiPlugin;
use bevy_inspector_egui::quick::WorldInspectorPlugin;
use clap::Parser;
use std::sync::atomic::AtomicBool;

use crate::components::{
    AutoAimFireAdvice, CameraMode, FollowingType, PendingProjectileLaunches, ProjectileCooldown,
    SubscribeAutoAim,
};
use crate::config::{ConfigPlugin, SimulationConfig};
use crate::handler::{on_activate, on_hit};
use crate::robomaster::prelude::RoboMasterPlugins;
use crate::setup::setup;
use crate::shot_trace::ShotTrace;
use crate::statistic::ProjectileStatistics;
use crate::systems::{
    ChassisObservationFrame, ControllerState, GameplaySystems, PreviousKinematicState,
    RustDeskKeyboard,
    change_appearance, cleanup_projectiles, clear_controller_input, controller_dart_just_pressed,
    controller_shoot_pressed, dart_launch, dispatch_pending_projectile_launches, following_controls,
    freecam_controls, gimbal_controls,
    gimbal_pid_controls, projectile_aerodynamics, projectile_launch, remote_gimbal_controls,
    remote_vehicle_controls, sample_gamepad_controller, sample_keyboard_controller,
    screenshot_on_f2, screenshot_saving, setup_projectile, switch_slapper_control,
    tick_projectile_cooldown, uav_launch,
    auto_screenshot_at_frame,
    update_auto_aim_subscription, update_chassis_observation, update_help_text, vehicle_controls,
};
use bevy_metalfx::MetalFxPlugin;

#[cfg(feature = "ros2")]
use crate::ros2::plugin::ROS2Plugin;
#[cfg(feature = "talos")]
use talos::TalosPlugin;

fn present_mode_from_config(value: &str) -> Option<PresentMode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "auto_vsync" | "vsync" => Some(PresentMode::AutoVsync),
        "auto_no_vsync" | "no_vsync" | "novsync" => Some(PresentMode::AutoNoVsync),
        "fifo" => Some(PresentMode::Fifo),
        "fifo_relaxed" | "fifo-relaxed" => Some(PresentMode::FifoRelaxed),
        "mailbox" => Some(PresentMode::Mailbox),
        "immediate" => Some(PresentMode::Immediate),
        _ => None,
    }
}

fn is_wsl() -> bool {
    std::env::var_os("WSL_DISTRO_NAME").is_some()
        || std::env::var_os("WSL_INTEROP").is_some()
        || std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .map(|release| release.to_ascii_lowercase().contains("microsoft"))
            .unwrap_or(false)
}

fn render_plugin_for_platform() -> RenderPlugin {
    if cfg!(target_os = "linux") && is_wsl() {
        return RenderPlugin {
            render_creation: RenderCreation::Automatic(Box::new(WgpuSettings {
                instance_flags: InstanceFlags::default()
                    | InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER,
                priority: WgpuSettingsPriority::Functionality,
                ..default()
            })),
            ..default()
        };
    }

    RenderPlugin::default()
}

fn fixed_time_from_config(config: &SimulationConfig) -> Time<Fixed> {
    Time::<Fixed>::from_hz(config.physics.fixed_hz.max(1.0))
}

#[cfg(feature = "talos")]
fn should_enable_talos_plugin(_app: &App) -> bool {
    #[cfg(feature = "ros2")]
    let ros_capture_active = _app
        .world()
        .contains_resource::<crate::ros2::capture::RosCaptureContext>();
    #[cfg(not(feature = "ros2"))]
    let ros_capture_active = false;

    let force_talos_capture = std::env::var("DAEDALUS_FORCE_TALOS_CAPTURE")
        .map(|v| v == "1")
        .unwrap_or(false);

    !ros_capture_active || force_talos_capture
}

#[cfg(feature = "talos")]
pub(crate) fn use_talos_local_capture() -> bool {
    std::env::var("DAEDALUS_TALOS_LOCAL").is_ok_and(|value| value == "1")
}

#[cfg(target_os = "linux")]
fn parse_cpu_list(spec: &str) -> Vec<usize> {
    let mut cpus = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((start, end)) = part.split_once('-') {
            if let (Ok(s), Ok(e)) = (start.trim().parse::<usize>(), end.trim().parse::<usize>()) {
                if s <= e {
                    cpus.extend(s..=e);
                }
            }
        } else if let Ok(cpu) = part.parse::<usize>() {
            cpus.push(cpu);
        }
    }
    cpus.sort_unstable();
    cpus.dedup();
    cpus
}

#[cfg(target_os = "linux")]
fn apply_linux_cpu_affinity() -> Option<usize> {
    let env_val = std::env::var("DAEDALUS_CPU_AFFINITY").ok();
    let spec: String = match env_val.as_deref().map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("none") => {
            return None;
        }
        Some(v) if !v.is_empty() => v.to_owned(),
        _ => {
            // Default on 12+ core Linux aarch64 (e.g. AGX Orin 3x4-core DVFS clusters):
            // concentrate Bevy on cluster 0 (cores 0-3) so schedutil holds peak clock
            // without cross-cluster L2/L3 cache thrashing.
            let ncpus = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(0);
            if cfg!(target_arch = "aarch64") && ncpus >= 12 {
                "0-3".to_owned()
            } else {
                return None;
            }
        }
    };

    let cpus = parse_cpu_list(&spec);
    if cpus.is_empty() {
        return None;
    }

    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_ZERO(&mut set);
        for &cpu in &cpus {
            if cpu < libc::CPU_SETSIZE as usize {
                libc::CPU_SET(cpu, &mut set);
            }
        }
        if libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0 {
            return Some(cpus.len());
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn apply_linux_cpu_affinity() -> Option<usize> {
    None
}

fn task_pool_plugin_for_cores(pinned_cores: Option<usize>) -> TaskPoolPlugin {
    if let Some(n) = pinned_cores {
        if n <= 6 {
            let compute_threads = std::env::var("DAEDALUS_COMPUTE_THREADS")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|&v| v >= 1 && v <= 8)
                .unwrap_or_else(|| n.saturating_sub(2).max(1));
            return TaskPoolPlugin {
                task_pool_options: TaskPoolOptions {
                    min_total_threads: 1,
                    max_total_threads: n + 2,
                    io: TaskPoolThreadAssignmentPolicy {
                        min_threads: 1,
                        max_threads: 1,
                        percent: 0.25,
                        on_thread_spawn: None,
                        on_thread_destroy: None,
                    },
                    async_compute: TaskPoolThreadAssignmentPolicy {
                        min_threads: 1,
                        max_threads: 1,
                        percent: 0.25,
                        on_thread_spawn: None,
                        on_thread_destroy: None,
                    },
                    compute: TaskPoolThreadAssignmentPolicy {
                        min_threads: compute_threads,
                        max_threads: compute_threads,
                        percent: 1.0,
                        on_thread_spawn: None,
                        on_thread_destroy: None,
                    },
                },
            };
        }
    }
    TaskPoolPlugin::default()
}

fn main() {
    let pinned_cores = apply_linux_cpu_affinity();
    let cli = crate::testing::SimulatorCli::parse();
    let cli_armor_style = cli.armor_style.map(crate::config::ArmorStyle::from);
    let shot_trace = ShotTrace::new(cli.shot_trace.as_deref(), cli.target_truth_trace.as_deref());
    if cli.baseline.is_some() {
        #[cfg(not(feature = "talos"))]
        {
            eprintln!("--baseline requires the talos Cargo feature");
            std::process::exit(2);
        }
        #[cfg(all(feature = "talos", feature = "ros2"))]
        if !use_talos_local_capture() {
            eprintln!("--baseline requires DAEDALUS_TALOS_LOCAL=1 in a ROS2 build");
            std::process::exit(2);
        }
    }
    let config = SimulationConfig::default();
    let present_mode = present_mode_from_config(&config.window.present_mode).unwrap_or_else(|| {
        warn!(
            "Unknown window.present_mode {:?}, falling back to auto_no_vsync",
            config.window.present_mode
        );
        PresentMode::AutoNoVsync
    });
    let headless = std::env::var("DAEDALUS_HEADLESS").is_ok_and(|v| v == "1");
    let mut app = App::new();
    if headless {
        app.add_plugins((
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<bevy::winit::WinitPlugin>()
                .disable::<bevy::audio::AudioPlugin>()
                .set(render_plugin_for_platform())
                .set(task_pool_plugin_for_cores(pinned_cores)),
            ScheduleRunnerPlugin::run_loop(std::time::Duration::ZERO),
            PhysicsPlugins::default(),
        ));
        info!("Running in headless mode (DAEDALUS_HEADLESS=1)");
    } else {
        app.add_plugins((
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        present_mode,
                        desired_maximum_frame_latency: std::num::NonZero::new(3),
                        fit_canvas_to_parent: true,
                        ..default()
                    }),
                    ..default()
                })
                .disable::<bevy::audio::AudioPlugin>()
                .set(render_plugin_for_platform())
                .set(task_pool_plugin_for_cores(pinned_cores)),
            PhysicsPlugins::default(),
        ));
        app.insert_resource(WinitSettings::continuous());
    }

    if std::env::var_os("DAEDALUS_RUSTDESK_KEYBOARD").is_some_and(|value| value == "1") {
        app.init_resource::<RustDeskKeyboard>();
        info!("RustDesk keyboard compatibility enabled");
    }

    if config.debug.inspector {
        app.add_plugins(EguiPlugin::default());
        app.add_plugins(WorldInspectorPlugin::new());
    }

    app.add_plugins(RoboMasterPlugins)
        .add_plugins(systems::patrol::PatrolPlugin)
        .add_plugins(crate::testing::TestingPlugin::from_cli(cli))
        .insert_resource(shot_trace)
        .add_plugins(MetalFxPlugin)
        .add_plugins(crate::scene::ScenePlugin)
        .add_plugins(ConfigPlugin);
    if let Some(style) = cli_armor_style {
        app.world_mut()
            .resource_mut::<SimulationConfig>()
            .armor
            .style = style;
        info!("Armor style overridden from CLI: {:?}", style);
    }
    app.init_resource::<CameraMode>()
        .init_resource::<ProjectileStatistics>()
        .init_resource::<ChassisObservationFrame>()
        .init_resource::<PreviousKinematicState>()
        .init_resource::<ControllerState>()
        .register_type::<ProjectileStatistics>()
        .insert_resource(Gravity(Vec3::NEG_Y * 9.81))
        .insert_resource(SubstepCount(config.physics.substep_count))
        .insert_resource(fixed_time_from_config(&config))
        .insert_resource(SubscribeAutoAim(AtomicBool::new(false)))
        .insert_resource(AutoAimFireAdvice::default())
        .init_resource::<PendingProjectileLaunches>()
        .insert_resource(ProjectileCooldown(Timer::from_seconds(
            config.projectile.cooldown,
            TimerMode::Once,
        )))
        .add_systems(Startup, (setup, setup_projectile))
        .add_systems(PreUpdate, tick_projectile_cooldown)
        .add_systems(PostStartup, crate::setup::ensure_active_camera_fallback)
        .add_observer(on_hit)
        .add_observer(on_activate)
        .add_observer(shot_trace::on_shot_collision)
        .add_observer(shot_trace::on_shot_collision_end)
        .configure_sets(
            Update,
            (
                GameplaySystems::Input,
                GameplaySystems::GameLogic,
                GameplaySystems::Camera,
                GameplaySystems::Cleanup,
            )
                .chain(),
        )
        .add_systems(
            Update,
            (
                // Input phase
                (
                    clear_controller_input,
                    sample_keyboard_controller,
                    sample_gamepad_controller,
                    crate::testing::benchmark::apply_auto_benchmark_input,
                    update_auto_aim_subscription,
                    following_controls,
                    switch_slapper_control,
                    vehicle_controls,
                    remote_vehicle_controls,
                    gimbal_controls,
                    gimbal_pid_controls.run_if(|enabled: Res<SubscribeAutoAim>| {
                        enabled.load(std::sync::atomic::Ordering::Acquire)
                    }),
                    remote_gimbal_controls,
                )
                    .chain()
                    .in_set(GameplaySystems::Input)
                    .run_if(crate::testing::baseline_inactive),
                // Allow real closed-loop aiming & projectile firing during
                // `--baseline --auto-benchmark-fire` captures once benchmark warmup ends,
                // so training traces experience genuine 20-35% projectile occlusion and
                // authentic EKF phase lag paired with exact baseline ground truth.
                (
                    clear_controller_input,
                    crate::testing::benchmark::apply_auto_benchmark_input,
                    update_auto_aim_subscription,
                    gimbal_pid_controls.run_if(|enabled: Res<SubscribeAutoAim>| {
                        enabled.load(std::sync::atomic::Ordering::Acquire)
                    }),
                )
                    .chain()
                    .in_set(GameplaySystems::Input)
                    .run_if(
                        |mode: Option<Res<crate::testing::BaselineMode>>,
                         bench: Option<Res<crate::testing::benchmark::BenchmarkState>>| {
                            mode.is_some()
                                && bench.is_some_and(|b| b.auto_fire && b.running)
                        },
                    ),
                // GameLogic phase
                (change_appearance, update_help_text).in_set(GameplaySystems::GameLogic),
                // Camera phase
                (
                    freecam_controls.run_if(|mode: Res<CameraMode>| mode.0 == FollowingType::Free),
                    systems::update_camera_follow
                        .run_if(|mode: Res<CameraMode>| mode.0 != FollowingType::Free),
                )
                    .in_set(GameplaySystems::Camera)
                    .before(RenderSystems::Render),
                // Cleanup phase
                (
                    cleanup_projectiles,
                    screenshot_on_f2
                        .run_if(|input: Res<ButtonInput<KeyCode>>| input.just_pressed(KeyCode::F2)),
                    auto_screenshot_at_frame,
                    screenshot_saving,
                )
                    .in_set(GameplaySystems::Cleanup),
            ),
        )
        .add_systems(
            PostUpdate,
            update_chassis_observation.after(TransformSystems::Propagate),
        )
        .add_systems(
            PostUpdate,
            (
                shot_trace::update_shot_trace,
                shot_trace::record_target_truth,
                dispatch_pending_projectile_launches,
                projectile_launch.run_if(controller_shoot_pressed),
            )
                .chain()
                .after(TransformSystems::Propagate),
        )
        .add_systems(
            PostUpdate,
            dart_launch
                .after(TransformSystems::Propagate)
                .run_if(controller_dart_just_pressed),
        )
        .add_systems(PostUpdate, uav_launch.after(TransformSystems::Propagate))
        .add_systems(FixedUpdate, projectile_aerodynamics);

    app.add_systems(Update, capture::limit_preview_frame_rate);

    if std::env::var_os("DAEDALUS_RENDER_DIAGNOSTICS").is_some_and(|value| value == "1") {
        app.add_plugins(RenderDiagnosticsPlugin);
        if !config.debug.diagnostics {
            app.add_plugins(LogDiagnosticsPlugin::default());
        }
        info!("GPU render diagnostics enabled");
    }

    if config.debug.diagnostics {
        app.add_plugins((
            FrameTimeDiagnosticsPlugin::default(),
            LogDiagnosticsPlugin::default(),
        ));
    }

    #[cfg(feature = "ros2")]
    {
        app.add_plugins(ROS2Plugin::default());
        info!("ROS2 integration enabled");
    }
    #[cfg(not(feature = "ros2"))]
    {
        info!("ROS2 integration disabled");
    }

    #[cfg(feature = "talos")]
    {
        if should_enable_talos_plugin(&app) {
            app.add_plugins(TalosPlugin::default());
            info!("talos integration enabled");
        } else {
            info!(
                "talos integration skipped: ROS2 capture already active \
                 (set DAEDALUS_FORCE_TALOS_CAPTURE=1 to override)"
            );
        }
    }

    let exit = app.run();
    if let AppExit::Error(code) = exit {
        std::process::exit(i32::from(code.get()));
    }
}
