use avian3d::prelude::*;
use bevy::input::gamepad::{GamepadRumbleIntensity, GamepadRumbleRequest};
use bevy::prelude::*;
use core::{f32::consts::PI, time::Duration};
use rand::RngExt;

use crate::components::{
    Controlled, DartLaunch, DartProjectile, DartSetting, GameLayer, InFlightProjectile, Infantry,
    InfantryChassis, InfantryGimbal, InfantryLaunchOffset, PendingProjectileLaunch,
    PendingProjectileLaunches, ProjectileCooldown, ProjectileLifetime, ProjectileSetting,
};
use crate::config::{ProjectileConfig, SimulationConfig};
use crate::shot_trace::{unix_ns, ShotTrace, ShotTraceTag};
use crate::testing::kinematics::TargetKinematicsConfig;
use crate::testing::benchmark::BenchmarkState;
use crate::robomaster::prelude::Projectile;
use crate::statistic::ProjectileStatistics;
use crate::systems::{ControllerState, request_controller_rumble};

pub fn setup_projectile(
    mut commands: Commands,
    config: Res<SimulationConfig>,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(ProjectileSetting(
        meshes.add(Sphere::new(config.projectile.diameter / 2.0)),
        materials.add(StandardMaterial {
            base_color: Color::srgba(0.132866, 1.0, 0.132869, 0.85),
            emissive: LinearRgba::new(0.132866, 1.0, 0.132869, 0.85),
            emissive_exposure_weight: -1.0,
            alpha_mode: AlphaMode::Opaque,
            ..default()
        }),
    ));
    commands.insert_resource(DartSetting(
        asset_server.load(GltfAssetLabel::Scene(0).from_asset("DART.glb")),
    ));
}

pub fn tick_projectile_cooldown(time: Res<Time>, mut cooldown: ResMut<ProjectileCooldown>) {
    cooldown.tick(time.delta());
}

pub fn sample_launch_delay_s(config: &ProjectileConfig, rng: &mut impl RngExt) -> f32 {
    let mean = config.launch_delay_mean_s;
    let std = config.launch_delay_std_s;
    if !mean.is_finite() || !std.is_finite() || (mean <= 0.0 && std <= 0.0) {
        return 0.0;
    }
    let raw = if std > 0.0 {
        let u1 = rng.random::<f32>().clamp(1e-7, 1.0);
        let u2 = rng.random::<f32>();
        let z = (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos();
        mean + std * z
    } else {
        mean
    };
    let min_s = if config.launch_delay_min_s.is_finite() {
        config.launch_delay_min_s.max(0.0)
    } else {
        0.0
    };
    if config.launch_delay_max_s.is_finite() && config.launch_delay_max_s > 0.0 {
        let max_s = config.launch_delay_max_s.max(min_s);
        raw.clamp(min_s, max_s)
    } else {
        raw.max(min_s)
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_projectile_now(
    stats: &mut ProjectileStatistics,
    trace: &mut ShotTrace,
    config: &SimulationConfig,
    commands: &mut Commands,
    controller: Option<&ControllerState>,
    rumble_requests: &mut MessageWriter<GamepadRumbleRequest>,
    setting: &ProjectileSetting,
    infantry: (&Transform, &LinearVelocity, &AngularVelocity),
    gimbal_transform: &GlobalTransform,
    gimbal_local_yaw: f32,
    gimbal_pitch: f32,
    launch_offset: &Transform,
    request: &PendingProjectileLaunch,
    benchmark_active: bool,
    kinematics: &TargetKinematicsConfig,
    sim_s: f64,
    real_s: f64,
) {
    let direction = (gimbal_transform.rotation() * launch_offset.rotation)
        .mul_vec3(Vec3::Y)
        .normalize_or_zero();
    if direction == Vec3::ZERO {
        return;
    }
    stats.increase_launch();
    let vel = infantry.1.0 + direction * config.projectile.speed;
    let launch_pos =
        infantry.0.translation + (gimbal_transform.rotation() * launch_offset.translation);
    let shot_id = trace.next_shot_id();
    let mut entity_commands = commands.spawn((
        RigidBody::Dynamic,
        Collider::sphere(config.projectile.diameter / 2.0),
        Mass(config.projectile.mass),
        Friction::new(config.projectile.friction),
        Restitution::new(0.3),
        LinearDamping(config.projectile.linear_damping),
        GameLayer::projectile_collision_layers(true),
        Mesh3d(setting.0.clone()),
        MeshMaterial3d(setting.1.clone()),
        LinearVelocity(vel),
        AngularVelocity(infantry.2.0),
        (
            Position(launch_pos),
            Transform::IDENTITY.with_translation(launch_pos),
        ),
        ProjectileLifetime(Timer::from_seconds(
            config.projectile.lifetime,
            TimerMode::Once,
        )),
        Projectile,
        InFlightProjectile,
    ));
    if let Some(shot_id) = shot_id {
        entity_commands.insert(ShotTraceTag { shot_id });
    }
    // Register after spawn so the ID is only consumed when a projectile exists.
    trace.record_launch(
        shot_id,
        benchmark_active,
        request.requested_wall_ns,
        unix_ns(),
        request.requested_real_s,
        real_s,
        request.requested_sim_s,
        sim_s,
        request.sampled_delay_s,
        launch_pos,
        direction,
        vel,
        gimbal_local_yaw,
        gimbal_pitch,
        kinematics,
        config.projectile.speed,
    );
    request_controller_rumble(
        controller,
        rumble_requests,
        GamepadRumbleIntensity {
            strong_motor: 0.45,
            weak_motor: 0.2,
        },
        Duration::from_millis(80),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn projectile_launch(
    time: Res<Time>,
    real_time: Res<Time<Real>>,
    mut trace: ResMut<ShotTrace>,
    benchmark: Option<Res<BenchmarkState>>,
    kinematics: Res<TargetKinematicsConfig>,
    mut cooldown: ResMut<ProjectileCooldown>,
    mut pending: ResMut<PendingProjectileLaunches>,
    mut stats: ResMut<ProjectileStatistics>,
    config: Res<SimulationConfig>,
    mut commands: Commands,
    controller: Option<Res<ControllerState>>,
    mut rumble_requests: MessageWriter<GamepadRumbleRequest>,
    setting: Res<ProjectileSetting>,
    infantry: Single<
        (&Transform, &LinearVelocity, &AngularVelocity),
        (With<Infantry>, With<Controlled>),
    >,
    gimbal: Single<
        (&GlobalTransform, &InfantryGimbal),
        (With<Controlled>, Without<InfantryChassis>),
    >,
    launch_offset: Single<&Transform, (With<Controlled>, With<InfantryLaunchOffset>)>,
) {
    if benchmark.as_ref().is_some_and(|b| b.draining) {
        return;
    }
    if !cooldown.is_finished() {
        return;
    }
    cooldown.reset();

    let mut rng = rand::rng();
    let delay_s = sample_launch_delay_s(&config.projectile, &mut rng);
    let request = PendingProjectileLaunch {
        timer: Timer::from_seconds(delay_s, TimerMode::Once),
        requested_wall_ns: unix_ns(),
        requested_real_s: real_time.elapsed().as_secs_f64(),
        requested_sim_s: time.elapsed_secs_f64(),
        sampled_delay_s: f64::from(delay_s),
    };
    let benchmark_active = benchmark
        .as_ref()
        .is_some_and(|benchmark| benchmark.running || benchmark.draining);
    if delay_s <= 0.0 {
        spawn_projectile_now(
            &mut stats,
            &mut trace,
            &config,
            &mut commands,
            controller.as_deref(),
            &mut rumble_requests,
            &setting,
            (infantry.0, infantry.1, infantry.2),
            gimbal.0,
            gimbal.1.local_yaw,
            gimbal.1.pitch,
            &launch_offset,
            &request,
            benchmark_active,
            &kinematics,
            request.requested_sim_s,
            request.requested_real_s,
        );
    } else {
        pending.launches.push(request);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn dispatch_pending_projectile_launches(
    time: Res<Time>,
    real_time: Res<Time<Real>>,
    mut trace: ResMut<ShotTrace>,
    benchmark: Option<Res<BenchmarkState>>,
    kinematics: Res<TargetKinematicsConfig>,
    mut pending: ResMut<PendingProjectileLaunches>,
    mut stats: ResMut<ProjectileStatistics>,
    config: Res<SimulationConfig>,
    mut commands: Commands,
    controller: Option<Res<ControllerState>>,
    mut rumble_requests: MessageWriter<GamepadRumbleRequest>,
    setting: Res<ProjectileSetting>,
    infantry: Single<
        (&Transform, &LinearVelocity, &AngularVelocity),
        (With<Infantry>, With<Controlled>),
    >,
    gimbal: Single<
        (&GlobalTransform, &InfantryGimbal),
        (With<Controlled>, Without<InfantryChassis>),
    >,
    launch_offset: Single<&Transform, (With<Controlled>, With<InfantryLaunchOffset>)>,
) {
    if pending.launches.is_empty() {
        return;
    }
    let delta = time.delta();
    let mut ready = Vec::new();
    pending.launches.retain_mut(|launch| {
        launch.timer.tick(delta);
        if launch.timer.is_finished() {
            ready.push(launch.clone());
            false
        } else {
            true
        }
    });
    let benchmark_active = benchmark
        .as_ref()
        .is_some_and(|benchmark| benchmark.running || benchmark.draining);
    for request in ready {
        spawn_projectile_now(
            &mut stats,
            &mut trace,
            &config,
            &mut commands,
            controller.as_deref(),
            &mut rumble_requests,
            &setting,
            (infantry.0, infantry.1, infantry.2),
            gimbal.0,
            gimbal.1.local_yaw,
            gimbal.1.pitch,
            &launch_offset,
            &request,
            benchmark_active,
            &kinematics,
            time.elapsed_secs_f64(),
            real_time.elapsed().as_secs_f64(),
        );
    }
}

pub fn projectile_aerodynamics(
    config: Res<SimulationConfig>,
    mut projectiles: Query<Forces, (With<Projectile>, Without<DartProjectile>)>,
) {
    let aero = &config.projectile.aerodynamics;
    if !aero.enabled {
        return;
    }

    let diameter = config.projectile.diameter;
    if diameter <= 0.0 {
        return;
    }
    let air_density = aero.air_density.max(0.0);
    let drag_coefficient = aero.drag_coefficient.max(0.0);
    if air_density == 0.0 || drag_coefficient == 0.0 {
        return;
    }

    let area = PI * (diameter * 0.5).powi(2);
    let wind = Vec3::new(aero.wind[0], aero.wind[1], aero.wind[2]);
    let k = 0.5 * air_density * drag_coefficient * area;

    for mut forces in projectiles.iter_mut() {
        let v_rel = forces.linear_velocity() - wind;
        let speed = v_rel.length();
        if speed <= 1e-3 {
            continue;
        }
        forces.apply_force(-k * speed * v_rel);
    }
}

pub fn dart_launch(
    mut commands: Commands,
    config: Res<SimulationConfig>,
    mut stats: ResMut<ProjectileStatistics>,
    controller: Option<Res<ControllerState>>,
    mut rumble_requests: MessageWriter<GamepadRumbleRequest>,
    setting: Res<DartSetting>,
    launchers: Query<&GlobalTransform, With<DartLaunch>>,
) {
    const DART_FORWARD: Vec3 = Vec3::Y;
    const DART_MODEL_FORWARD: Vec3 = Vec3::NEG_Y;
    const DART_SPEED_MPS: f32 = 17.0;
    const DART_MASS_KG: f32 = 0.25;
    const DART_COLLIDER_RADIUS_M: f32 = 0.001;
    const DART_COLLIDER_LENGTH_M: f32 = 0.001;
    const DART_SPAWN_OFFSET_M: f32 = 0.00;

    let Ok(launcher) = launchers.single() else {
        return;
    };

    let direction = launcher
        .rotation()
        .mul_vec3(DART_FORWARD)
        .normalize_or_zero();
    if direction == Vec3::ZERO {
        return;
    }

    stats.increase_launch();

    let transform =
        Transform::from_translation(launcher.translation() + direction * DART_SPAWN_OFFSET_M)
            .with_rotation(
                launcher.rotation() * Quat::from_rotation_arc(DART_MODEL_FORWARD, DART_FORWARD),
            );
    let voxel = |size| {
        ColliderConstructorHierarchy::new(ColliderConstructor::VoxelizedTrimeshFromMesh {
            voxel_size: size,
            fill_mode: FillMode::FloodFill {
                detect_cavities: true,
            },
        })
        .with_default_layers(GameLayer::projectile_collision_layers(true))
    };
    commands.spawn((
        RigidBody::Dynamic,
        voxel(0.005),
        Mass(DART_MASS_KG),
        Friction::new(config.projectile.friction),
        Restitution::new(0.55),
        LinearDamping(config.projectile.linear_damping),
        GameLayer::projectile_collision_layers(true),
        WorldAssetRoot(setting.0.clone()),
        transform,
        LinearVelocity(direction * DART_SPEED_MPS),
        ProjectileLifetime(Timer::from_seconds(
            config.projectile.lifetime,
            TimerMode::Once,
        )),
        Projectile,
        DartProjectile,
    ));
    request_controller_rumble(
        controller.as_deref(),
        &mut rumble_requests,
        GamepadRumbleIntensity {
            strong_motor: 0.65,
            weak_motor: 0.35,
        },
        Duration::from_millis(140),
    );
}

pub fn cleanup_projectiles(
    time: Res<Time>,
    real_time: Res<Time<Real>>,
    mut trace: ResMut<ShotTrace>,
    mut commands: Commands,
    mut projectiles: Query<(Entity, &mut ProjectileLifetime, Option<&ShotTraceTag>)>,
) {
    for (entity, mut lifetime, shot) in &mut projectiles {
        lifetime.tick(time.delta());
        if lifetime.is_finished() {
            if let Some(shot) = shot {
                trace.finish_lifetime(
                    shot.shot_id,
                    unix_ns(),
                    real_time.elapsed().as_secs_f64(),
                    time.elapsed_secs_f64(),
                );
            }
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProjectileAerodynamicsConfig;
    use rand::{SeedableRng, rngs::StdRng};

    fn test_config(mean: f32, std: f32, min: f32, max: f32) -> ProjectileConfig {
        ProjectileConfig {
            lifetime: 5.0,
            speed: 25.0,
            cooldown: 0.05,
            diameter: 0.017,
            uav_size: 0.5,
            uav_vel: 5.0,
            mass: 0.0032,
            friction: 1.1,
            linear_damping: 0.0,
            launch_delay_mean_s: mean,
            launch_delay_std_s: std,
            launch_delay_min_s: min,
            launch_delay_max_s: max,
            aerodynamics: ProjectileAerodynamicsConfig::default(),
        }
    }

    #[test]
    fn zero_delay_returns_immediate() {
        let cfg = test_config(0.0, 0.0, 0.0, 0.0);
        let mut rng = StdRng::seed_from_u64(42);
        for _ in 0..100 {
            assert_eq!(sample_launch_delay_s(&cfg, &mut rng), 0.0);
        }
    }

    #[test]
    fn real_robot_delay_distribution_respects_bounds_and_moments() {
        let cfg = test_config(0.075, 0.005, 0.060, 0.090);
        let mut rng = StdRng::seed_from_u64(2027);
        let n = 4000;
        let mut sum = 0.0_f64;
        let mut sum_sq = 0.0_f64;
        for _ in 0..n {
            let d = sample_launch_delay_s(&cfg, &mut rng);
            assert!((0.060..=0.090).contains(&d), "delay out of bounds: {d}");
            sum += f64::from(d);
            sum_sq += f64::from(d) * f64::from(d);
        }
        let mean = sum / f64::from(n);
        let std = (sum_sq / f64::from(n) - mean * mean).sqrt();
        assert!((mean - 0.075).abs() < 0.0005, "mean={mean}");
        assert!((std - 0.005).abs() < 0.0005, "std={std}");
    }
}
