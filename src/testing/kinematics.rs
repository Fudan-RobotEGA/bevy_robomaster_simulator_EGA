use avian3d::prelude::*;
use bevy::prelude::*;
use core::f32::consts::{PI, TAU};

use crate::components::{Controlled, GameLayer, Infantry, InfantryChassis, SlapperInfantry};
use crate::systems::patrol::{PatrolRobot, PatrolState};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TranslationMode {
    #[default]
    Static,
    Patrol,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RotationMode {
    #[default]
    Off,
    Constant,
    Harmonic,
    Wobble,
    SpinStop,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct SecondEnemyRobot;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MapSelection {
    #[default]
    MatchArena,
    FlatArena,
}

#[derive(Resource, Clone, Debug)]
pub struct TargetKinematicsConfig {
    pub selected_map: MapSelection,

    // Translation
    pub translation_mode: TranslationMode,
    pub distance: f32,
    pub static_x: f32,
    pub jump_after_s: Option<f32>,
    pub jump_static_x: Option<f32>,
    pub patrol_span: f32,
    pub patrol_speed: f32,
    pub patrol_random: bool,
    pub patrol_seed: u64,
    pub patrol_min_leg: Option<f32>,
    pub patrol_max_leg: Option<f32>,

    // Optional second enemy robot for multi-robot target priority benchmarks
    pub second_enemy_number: Option<u8>,
    pub second_enemy_x: f32,
    pub second_enemy_distance: f32,
    pub second_enemy_rot_speed: f32,

    // Rotation
    pub rotation_mode: RotationMode,

    // Constant rotation
    pub constant_speed: f32,
    pub clockwise: bool,

    // Harmonic rotation: w(t) = dir * (w0 + A * sin(2*pi*t / T))
    pub harmonic_base_speed: f32,
    pub harmonic_amplitude: f32,
    pub harmonic_period: f32,
    pub harmonic_periodic_reverse: bool,
    pub harmonic_reverse_interval: f32,

    // Wobble: theta(t) = theta_face + max_angle * sin(2*pi*t / T)
    pub wobble_max_angle_deg: f32,
    pub wobble_period: f32,
    pub wobble_auto_face_shooter: bool,

    // SpinStop: spin at constant_speed for spin_stop_run_s, then hold 0 rad/s for spin_stop_hold_s
    pub spin_stop_run_s: f32,
    pub spin_stop_hold_s: f32,

    // Runtime state
    pub translation_phase: f32,
    pub random_patrol_x: f32,
    pub random_patrol_target_x: f32,
    pub random_patrol_dir: f32,
    pub random_patrol_rng: u64,
    pub random_patrol_initialized: bool,
    pub elapsed_time: f32,
    pub last_applied_distance: f32,
    pub pending_reset: bool,
    pub pending_reposition: bool,
    pub pending_map_clamp: bool,

    // Floor heights populated by probe_arena_floor_heights
    pub target_floor_y: Option<f32>,
    pub clamp_floor_targets: Vec<(Entity, f32)>,
}

impl Default for TargetKinematicsConfig {
    fn default() -> Self {
        let patrol_span = 5.0;
        Self {
            selected_map: MapSelection::MatchArena,
            translation_mode: TranslationMode::Static,
            distance: 5.0,
            static_x: 0.0,
            jump_after_s: None,
            jump_static_x: None,
            patrol_span,
            patrol_speed: 1.5,
            patrol_random: false,
            patrol_seed: 1,
            patrol_min_leg: None,
            patrol_max_leg: None,

            second_enemy_number: None,
            second_enemy_x: 1.2,
            second_enemy_distance: 5.2,
            second_enemy_rot_speed: 0.0,

            rotation_mode: RotationMode::Off,
            constant_speed: 6.0,
            clockwise: false,

            harmonic_base_speed: 6.0,
            harmonic_amplitude: 3.0,
            harmonic_period: 2.0,
            harmonic_periodic_reverse: false,
            harmonic_reverse_interval: 3.0,

            wobble_max_angle_deg: 30.0,
            wobble_period: 1.2,
            wobble_auto_face_shooter: true,

            spin_stop_run_s: 3.5,
            spin_stop_hold_s: 1.8,

            // Phase = span * 0.5 corresponds to x = 0.0 center of patrol
            translation_phase: patrol_span * 0.5,
            random_patrol_x: 0.0,
            random_patrol_target_x: 0.0,
            random_patrol_dir: 1.0,
            random_patrol_rng: 0,
            random_patrol_initialized: false,
            elapsed_time: 0.0,
            last_applied_distance: 5.0,
            pending_reset: false,
            pending_reposition: false,
            pending_map_clamp: false,

            target_floor_y: None,
            clamp_floor_targets: Vec::new(),
        }
    }
}

fn wrap_angle(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

fn compute_patrol_target_x(phase: f32, span: f32) -> f32 {
    let half_span = span * 0.5;
    let cycle = span * 2.0;
    let rem = phase.rem_euclid(cycle);
    if rem < span {
        -half_span + rem
    } else {
        half_span - (rem - span)
    }
}

fn patrol_splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn patrol_next_unit(state: &mut u64) -> f32 {
    ((patrol_splitmix64(state) >> 40) as f32) / ((1u32 << 24) as f32)
}

impl TargetKinematicsConfig {
    pub fn current_static_x(&self) -> f32 {
        match (self.jump_after_s, self.jump_static_x) {
            (Some(t_jump), Some(jx)) if self.elapsed_time >= t_jump => jx,
            _ => self.static_x,
        }
    }

    pub fn current_spin_stop_omega(&self) -> f32 {
        let run_s = self.spin_stop_run_s.max(0.1);
        let hold_s = self.spin_stop_hold_s.max(0.1);
        let cycle = run_s + hold_s;
        let t_mod = self.elapsed_time.rem_euclid(cycle);
        if t_mod < run_s {
            let dir = if self.clockwise { -1.0 } else { 1.0 };
            dir * self.constant_speed
        } else {
            0.0
        }
    }

    fn pick_random_patrol_target(&mut self, from_x: f32, dir: f32, span: f32) -> f32 {
        let half_span = span * 0.5;
        let wall = dir * half_span;
        let avail = ((wall - from_x) * dir).max(0.0);
        if avail <= 0.05 {
            return wall;
        }
        let default_min = (0.35 * span).max(0.45);
        let min_leg = self.patrol_min_leg.unwrap_or(default_min).clamp(0.15, span);
        let max_leg = self.patrol_max_leg.unwrap_or(span).clamp(min_leg, span);
        let hi = max_leg.min(avail);
        let lo = min_leg.min(hi);
        let u = patrol_next_unit(&mut self.random_patrol_rng);
        let leg = lo + u * (hi - lo).max(0.0);
        (from_x + dir * leg).clamp(-half_span, half_span)
    }

    pub fn reset_random_patrol(&mut self) {
        let span = self.patrol_span.max(0.5);
        self.random_patrol_rng = self.patrol_seed ^ 0x517C_C1B7_2722_0A95;
        self.random_patrol_dir = if (patrol_splitmix64(&mut self.random_patrol_rng) & 1) == 0 {
            1.0
        } else {
            -1.0
        };
        self.random_patrol_x = 0.0;
        self.random_patrol_target_x =
            self.pick_random_patrol_target(0.0, self.random_patrol_dir, span);
        self.random_patrol_initialized = true;
    }

    pub fn step_random_patrol(&mut self, dt: f32) -> f32 {
        let span = self.patrol_span.max(0.5);
        let half_span = span * 0.5;
        if !self.random_patrol_initialized {
            self.reset_random_patrol();
        }
        let speed = self.patrol_speed.max(0.1);
        let mut remaining_dist = speed * dt.max(0.0);
        for _ in 0..4 {
            let to_target = (self.random_patrol_target_x - self.random_patrol_x) * self.random_patrol_dir;
            if remaining_dist < to_target {
                self.random_patrol_x =
                    (self.random_patrol_x + self.random_patrol_dir * remaining_dist)
                        .clamp(-half_span, half_span);
                break;
            }
            self.random_patrol_x = self.random_patrol_target_x.clamp(-half_span, half_span);
            remaining_dist = (remaining_dist - to_target.max(0.0)).max(0.0);
            self.random_patrol_dir = -self.random_patrol_dir;
            self.random_patrol_target_x =
                self.pick_random_patrol_target(self.random_patrol_x, self.random_patrol_dir, span);
            if remaining_dist <= 1e-6 {
                break;
            }
        }
        self.random_patrol_x
    }
}

fn find_floor_y(spatial_query: &SpatialQuery, x: f32, z: f32, fallback_y: f32) -> f32 {
    let filter = SpatialQueryFilter::from_mask(GameLayer::Environment);
    if let Some(hit) = spatial_query.cast_ray(Vec3::new(x, 3.0, z), Dir3::NEG_Y, 6.0, true, &filter)
    {
        3.0 - hit.distance + 0.25
    } else {
        fallback_y
    }
}

/// Read-only raycast pass to resolve floor Y heights before `apply_target_kinematics` mutates Positions.
pub fn probe_arena_floor_heights(
    mut config: ResMut<TargetKinematicsConfig>,
    spatial_query: SpatialQuery,
    added_infantry: Query<(), Added<Infantry>>,
    added_patrol: Query<(), Added<PatrolRobot>>,
    other_robots: Query<(Entity, &Position), (With<Infantry>, Without<PatrolRobot>)>,
) {
    config.target_floor_y = None;
    config.clamp_floor_targets.clear();

    if !added_infantry.is_empty() && config.selected_map == MapSelection::FlatArena {
        config.pending_map_clamp = true;
    }
    if !added_patrol.is_empty()
        && ((config.distance - 6.0).abs() > 0.01 || config.selected_map == MapSelection::FlatArena)
    {
        config.pending_reposition = true;
    }

    let needs_target_probe = config.pending_reset
        || config.pending_reposition
        || (config.distance - config.last_applied_distance).abs() > 0.01;

    if needs_target_probe {
        let target_z = -config.distance;
        let span = config.patrol_span.max(0.5);
        let desired_x = if config.pending_reset {
            config.static_x
        } else {
            match config.translation_mode {
                TranslationMode::Static => config.current_static_x(),
                TranslationMode::Patrol => compute_patrol_target_x(config.translation_phase, span),
            }
        };
        config.target_floor_y = Some(find_floor_y(&spatial_query, desired_x, target_z, 0.35));
    }

    if config.pending_map_clamp {
        for (entity, pos) in &other_robots {
            let safe_y = find_floor_y(&spatial_query, pos.0.x, pos.0.z, pos.0.y.max(0.4));
            config.clamp_floor_targets.push((entity, safe_y));
        }
    }
}

/// Applies real-time kinematics (translation and rotation/wobble) to the target robot in FixedUpdate.
pub fn apply_target_kinematics(
    time: Res<Time<Fixed>>,
    patrol_state: Res<PatrolState>,
    mut config: ResMut<TargetKinematicsConfig>,
    mut target_query: Query<
        (
            Entity,
            &mut Transform,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut AngularVelocity,
        ),
        (
            With<PatrolRobot>,
            With<SlapperInfantry>,
            Without<Controlled>,
            Without<InfantryChassis>,
        ),
    >,
    mut other_robots_query: Query<
        (
            Entity,
            &mut Transform,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut AngularVelocity,
            Has<Controlled>,
            Has<SecondEnemyRobot>,
        ),
        (
            With<Infantry>,
            Without<PatrolRobot>,
            Without<InfantryChassis>,
        ),
    >,
    children_query: Query<&Children>,
    mut chassis_query: Query<
        (&mut Transform, &mut InfantryChassis),
        (
            With<InfantryChassis>,
            Without<Infantry>,
            Without<Controlled>,
            Without<PatrolRobot>,
        ),
    >,
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    config.elapsed_time += dt;

    // 1. If map switched, ensure non-patrol robots (player/hero/second-enemy) stay above the new arena floor and upright
    let mut shooter_pos = Vec3::new(0.0, 0.25, 0.0);
    for (entity, mut tf, mut pos, mut rot, mut vel, mut ang_vel, is_controlled, is_second_enemy) in
        &mut other_robots_query
    {
        if config.pending_map_clamp {
            if let Some(&(_, safe_y)) = config
                .clamp_floor_targets
                .iter()
                .find(|&&(e, _)| e == entity)
            {
                if pos.0.y < safe_y {
                    pos.0.y = safe_y;
                    tf.translation.y = safe_y;
                    vel.0.y = 0.0;
                }
            }
            rot.0 = Quat::IDENTITY;
            ang_vel.0 = Vec3::ZERO;
        }
        if is_second_enemy {
            rot.0 = Quat::IDENTITY;
            ang_vel.0 = Vec3::ZERO;
            let desired_x = config.second_enemy_x;
            let desired_z = -config.second_enemy_distance;
            if (pos.0.x - desired_x).abs() > 0.01 || (pos.0.z - desired_z).abs() > 0.01 {
                pos.0.x = desired_x;
                pos.0.z = desired_z;
                tf.translation.x = desired_x;
                tf.translation.z = desired_z;
            }
            vel.0.x = 0.0;
            vel.0.z = 0.0;
            let w2 = config.second_enemy_rot_speed;
            for descendant in children_query.iter_descendants(entity) {
                if let Ok((mut chassis_tf, mut chassis_data)) = chassis_query.get_mut(descendant) {
                    chassis_data.yaw_velocity = w2;
                    if w2.abs() > 0.0 {
                        chassis_data.yaw = wrap_angle(chassis_data.yaw + w2 * dt);
                    }
                    chassis_data.pitch = 0.0;
                    chassis_data.roll = 0.0;
                    chassis_tf.rotation =
                        Quat::from_euler(EulerRot::YXZ, chassis_data.yaw, 0.0, 0.0);
                    break;
                }
            }
        }
        if is_controlled {
            shooter_pos = pos.0;
        }
    }
    config.pending_map_clamp = false;
    config.clamp_floor_targets.clear();

    let Ok((
        target_entity,
        mut target_tf,
        mut target_pos,
        mut target_rot,
        mut target_vel,
        mut target_ang_vel,
    )) = target_query.single_mut()
    else {
        return;
    };

    // Always enforce upright root orientation and zero angular drift on the target rigid body
    target_rot.0 = Quat::IDENTITY;
    target_ang_vel.0 = Vec3::ZERO;

    let target_z = -config.distance;
    let span = config.patrol_span.max(0.5);

    // 2. Explicit full reset or immediate reposition (distance/map/preset change)
    if config.pending_reset {
        config.pending_reset = false;
        config.pending_reposition = false;
        config.last_applied_distance = config.distance;
        config.translation_phase = span * 0.5;
        config.reset_random_patrol();
        config.elapsed_time = 0.0;

        let safe_y = config.target_floor_y.take().unwrap_or(0.35);
        let reset_pos = Vec3::new(config.static_x, safe_y, target_z);
        target_pos.0 = reset_pos;
        target_tf.translation = reset_pos;
        target_tf.rotation = Quat::IDENTITY;
        target_vel.0 = Vec3::ZERO;

        for descendant in children_query.iter_descendants(target_entity) {
            if let Ok((mut chassis_tf, mut chassis_data)) = chassis_query.get_mut(descendant) {
                chassis_data.yaw = 0.0;
                chassis_data.yaw_velocity = 0.0;
                chassis_data.pitch = 0.0;
                chassis_data.roll = 0.0;
                chassis_tf.rotation = Quat::IDENTITY;
                break;
            }
        }
        return;
    }

    if config.pending_reposition || (config.distance - config.last_applied_distance).abs() > 0.01 {
        config.pending_reposition = false;
        config.last_applied_distance = config.distance;

        let desired_x = match config.translation_mode {
            TranslationMode::Static => config.current_static_x(),
            TranslationMode::Patrol if config.patrol_random => {
                if !config.random_patrol_initialized {
                    config.reset_random_patrol();
                }
                config.random_patrol_x
            }
            TranslationMode::Patrol => compute_patrol_target_x(config.translation_phase, span),
        };
        let safe_y = config.target_floor_y.take().unwrap_or(0.35);
        let new_pos = Vec3::new(desired_x, safe_y, target_z);
        target_pos.0 = new_pos;
        target_tf.translation = new_pos;
        target_tf.rotation = Quat::IDENTITY;
        target_vel.0 = Vec3::ZERO;
    }

    // 3. Velocity-driven translation (preserves target_vel.0.y so gravity & floor contact resolve naturally)
    if !patrol_state.active() {
        let desired_x = match config.translation_mode {
            TranslationMode::Static => config.current_static_x(),
            TranslationMode::Patrol if config.patrol_random => config.step_random_patrol(dt),
            TranslationMode::Patrol => {
                let speed = config.patrol_speed.max(0.1);
                config.translation_phase += dt * speed;
                compute_patrol_target_x(config.translation_phase, span)
            }
        };

        let dx = desired_x - target_pos.0.x;
        let dz = target_z - target_pos.0.z;
        let max_track_speed = 8.0;

        if config.translation_mode == TranslationMode::Static && dx.abs() > 0.25 {
            target_pos.0.x = desired_x;
            target_tf.translation.x = desired_x;
            target_vel.0.x = 0.0;
        } else {
            target_vel.0.x = if dx.abs() < 0.002 && config.translation_mode == TranslationMode::Static {
                0.0
            } else {
                (dx / dt).clamp(-max_track_speed, max_track_speed)
            };
        }
        target_vel.0.z = if dz.abs() < 0.002 {
            0.0
        } else {
            (dz / dt).clamp(-max_track_speed, max_track_speed)
        };
    }

    // 4. Chassis Rotation Handling (on descendant InfantryChassis / BASE)
    for descendant in children_query.iter_descendants(target_entity) {
        if let Ok((mut chassis_tf, mut chassis_data)) = chassis_query.get_mut(descendant) {
            match config.rotation_mode {
                RotationMode::Off => {
                    chassis_data.yaw_velocity = 0.0;
                    chassis_data.pitch = 0.0;
                    chassis_data.roll = 0.0;
                    chassis_tf.rotation =
                        Quat::from_euler(EulerRot::YXZ, chassis_data.yaw, 0.0, 0.0);
                }
                RotationMode::Constant => {
                    let dir = if config.clockwise { -1.0 } else { 1.0 };
                    let w = dir * config.constant_speed;
                    chassis_data.yaw_velocity = w;
                    chassis_data.yaw = wrap_angle(chassis_data.yaw + w * dt);
                    chassis_data.pitch = 0.0;
                    chassis_data.roll = 0.0;
                    chassis_tf.rotation =
                        Quat::from_euler(EulerRot::YXZ, chassis_data.yaw, 0.0, 0.0);
                }
                RotationMode::Harmonic => {
                    let mut dir = if config.clockwise { -1.0 } else { 1.0 };
                    if config.harmonic_periodic_reverse && config.harmonic_reverse_interval > 0.1 {
                        let cycle = config.harmonic_reverse_interval * 2.0;
                        let t_mod = config.elapsed_time.rem_euclid(cycle);
                        if t_mod > config.harmonic_reverse_interval {
                            dir = -dir;
                        }
                    }

                    let t = config.elapsed_time;
                    let period = config.harmonic_period.max(0.1);
                    let sine_part = (2.0 * PI * t / period).sin();
                    let speed = (config.harmonic_base_speed + config.harmonic_amplitude * sine_part)
                        .max(0.0);
                    let w = dir * speed;

                    chassis_data.yaw_velocity = w;
                    chassis_data.yaw = wrap_angle(chassis_data.yaw + w * dt);
                    chassis_data.pitch = 0.0;
                    chassis_data.roll = 0.0;
                    chassis_tf.rotation =
                        Quat::from_euler(EulerRot::YXZ, chassis_data.yaw, 0.0, 0.0);
                }
                RotationMode::Wobble => {
                    let base_angle = if config.wobble_auto_face_shooter {
                        let diff = shooter_pos - target_pos.0;
                        // Local -Z is forward; yaw around +Y turns (-sin(yaw), 0, -cos(yaw))
                        (-diff.x).atan2(-diff.z)
                    } else {
                        0.0
                    };

                    let period = config.wobble_period.max(0.1);
                    let max_rad = config.wobble_max_angle_deg.to_radians();
                    let wobble_offset = max_rad * (2.0 * PI * config.elapsed_time / period).sin();
                    let target_yaw = wrap_angle(base_angle + wobble_offset);

                    let delta_yaw = wrap_angle(target_yaw - chassis_data.yaw);
                    chassis_data.yaw_velocity = delta_yaw / dt;
                    chassis_data.yaw = target_yaw;
                    chassis_data.pitch = 0.0;
                    chassis_data.roll = 0.0;
                    chassis_tf.rotation =
                        Quat::from_euler(EulerRot::YXZ, chassis_data.yaw, 0.0, 0.0);
                }
                RotationMode::SpinStop => {
                    let w = config.current_spin_stop_omega();
                    chassis_data.yaw_velocity = w;
                    if w.abs() > 0.0 {
                        chassis_data.yaw = wrap_angle(chassis_data.yaw + w * dt);
                    }
                    chassis_data.pitch = 0.0;
                    chassis_data.roll = 0.0;
                    chassis_tf.rotation =
                        Quat::from_euler(EulerRot::YXZ, chassis_data.yaw, 0.0, 0.0);
                }
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::robomaster::prelude::{INFANTRY_THREE_CONFIG, Team};
    use bevy::time::TimeUpdateStrategy;

    fn setup_kinematics_test_app() -> (App, Entity, Entity) {
        let fixed = Time::<Fixed>::from_hz(120.0);
        let step = fixed.timestep();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            bevy::mesh::MeshPlugin,
            PhysicsPlugins::default(),
        ))
        .init_resource::<TargetKinematicsConfig>()
        .init_resource::<PatrolState>()
        .insert_resource(fixed)
        .insert_resource(TimeUpdateStrategy::ManualDuration(step))
        .add_systems(
            FixedUpdate,
            (probe_arena_floor_heights, apply_target_kinematics).chain(),
        );

        app.finish();
        app.cleanup();

        // Spawn flat floor with friction
        app.world_mut().spawn((
            RigidBody::Static,
            Collider::cuboid(80.0, 0.2, 80.0),
            Friction::new(0.5),
            GameLayer::environment_collision_layers(),
            Transform::from_xyz(0.0, -0.1, 0.0),
        ));

        // Spawn shooter
        app.world_mut().spawn((
            Controlled,
            Infantry::new(Team::Red, INFANTRY_THREE_CONFIG),
            RigidBody::Dynamic,
            LockedAxes::ROTATION_LOCKED,
            Collider::cylinder(0.25, 0.23),
            Transform::from_xyz(0.0, 0.25, 0.0),
        ));

        // Spawn target robot + chassis child
        let chassis = app
            .world_mut()
            .spawn((InfantryChassis::default(), Transform::IDENTITY))
            .id();
        let target = app
            .world_mut()
            .spawn((
                PatrolRobot,
                SlapperInfantry,
                Infantry::new(Team::Blue, INFANTRY_THREE_CONFIG),
                RigidBody::Dynamic,
                LockedAxes::ROTATION_LOCKED,
                Collider::compound(vec![(
                    Vec3::new(0.0, -0.115649, 0.0),
                    Quat::IDENTITY,
                    Collider::cylinder(0.2593615, 0.231298),
                )]),
                Mass(15.0),
                Transform::from_xyz(0.0, 0.35, -5.0),
            ))
            .add_child(chassis)
            .id();

        // Advance two frames so Time<Fixed> triggers and Avian syncs initial transforms/colliders
        app.update();
        app.update();

        (app, target, chassis)
    }

    #[test]
    fn patrol_translation_and_spin_never_flips_robot() {
        let (mut app, target, chassis) = setup_kinematics_test_app();

        {
            let mut cfg = app.world_mut().resource_mut::<TargetKinematicsConfig>();
            cfg.translation_mode = TranslationMode::Patrol;
            cfg.rotation_mode = RotationMode::Constant;
            cfg.constant_speed = 6.0;
        }

        let mut min_x = f32::MAX;
        let mut max_x = f32::MIN;
        for _ in 0..600 {
            app.update();
            let rot = app.world().get::<Rotation>(target).unwrap().0;
            // Up vector must remain strictly upright
            let up = rot * Vec3::Y;
            assert!(up.y > 0.999, "robot tilted/flipped: up={up:?}");
            let pos = app.world().get::<Position>(target).unwrap().0;
            min_x = min_x.min(pos.x);
            max_x = max_x.max(pos.x);
            assert!((pos.z + 5.0).abs() < 0.05, "z drifted: {}", pos.z);
        }

        assert!(
            min_x < -2.3 && max_x > 2.3,
            "expected full patrol range, got [{min_x}, {max_x}]"
        );
        assert!(app.world().get::<InfantryChassis>(chassis).unwrap().yaw_velocity.abs() > 5.0);
    }

    #[test]
    fn reset_restores_upright_position_and_zeroes_chassis() {
        let (mut app, target, chassis) = setup_kinematics_test_app();

        // Corrupt target state artificially as if tipped & displaced
        {
            let world = app.world_mut();
            world.get_mut::<Position>(target).unwrap().0 = Vec3::new(3.0, 2.0, -9.0);
            world.get_mut::<Rotation>(target).unwrap().0 = Quat::from_rotation_x(PI);
            world.get_mut::<LinearVelocity>(target).unwrap().0 = Vec3::new(5.0, -3.0, 2.0);
            world.get_mut::<InfantryChassis>(chassis).unwrap().yaw = 1.5;

            let mut cfg = world.resource_mut::<TargetKinematicsConfig>();
            cfg.distance = 5.0;
            cfg.rotation_mode = RotationMode::Off;
            cfg.translation_mode = TranslationMode::Static;
            cfg.pending_reset = true;
        }

        app.update();

        let pos = app.world().get::<Position>(target).unwrap().0;
        let rot = app.world().get::<Rotation>(target).unwrap().0;
        let ch = app.world().get::<InfantryChassis>(chassis).unwrap();

        assert!((pos.x).abs() < 0.01, "x not reset: {pos:?}");
        assert!((pos.z + 5.0).abs() < 0.01, "z not reset: {pos:?}");
        assert!(
            (rot * Vec3::Y).y > 0.999,
            "rotation not reset upright: {rot:?}"
        );
        assert_eq!(ch.yaw, 0.0);
        assert_eq!(ch.yaw_velocity, 0.0);
    }

    #[test]
    fn wobble_base_angle_faces_shooter_across_x_offset() {
        let (mut app, target, chassis) = setup_kinematics_test_app();
        {
            let world = app.world_mut();
            world.get_mut::<Position>(target).unwrap().0 = Vec3::new(2.0, 0.25, -5.0);
            let mut cfg = world.resource_mut::<TargetKinematicsConfig>();
            cfg.rotation_mode = RotationMode::Wobble;
            cfg.wobble_max_angle_deg = 0.0;
        }

        app.update();

        let tf = app.world().get::<Transform>(chassis).unwrap();
        // Local -Z rotated by chassis yaw should point towards shooter (0, 0.25, 0), i.e., (-2, 0, +5)
        let forward = tf.rotation * Vec3::NEG_Z;
        assert!(
            forward.x < -0.3 && forward.z > 0.8,
            "wobble forward vector wrong: {forward:?}"
        );
    }

    #[test]
    fn random_patrol_is_deterministic_aperiodic_and_stays_in_corridor() {
        let run = |seed: u64| {
            let mut cfg = TargetKinematicsConfig {
                translation_mode: TranslationMode::Patrol,
                patrol_span: 2.0,
                patrol_speed: 2.2,
                patrol_random: true,
                patrol_seed: seed,
                patrol_min_leg: Some(0.55),
                patrol_max_leg: Some(1.8),
                ..Default::default()
            };
            cfg.reset_random_patrol();
            let mut xs = Vec::new();
            let mut turn_times = Vec::new();
            let mut prev_dir = cfg.random_patrol_dir;
            for step in 0..1200 {
                let x = cfg.step_random_patrol(0.01);
                assert!(x.abs() <= 1.0001, "escaped corridor: {x}");
                if cfg.random_patrol_dir != prev_dir {
                    turn_times.push(step as f32 * 0.01);
                    prev_dir = cfg.random_patrol_dir;
                }
                xs.push(x);
            }
            (xs, turn_times)
        };
        let (x1, t1) = run(77);
        let (x2, _) = run(77);
        let (x3, _) = run(78);
        assert_eq!(x1, x2);
        assert_ne!(x1, x3);
        assert!(t1.len() >= 10, "expected >=10 juke turns in 12s, got {}", t1.len());
        let dts: Vec<f32> = t1.windows(2).map(|w| w[1] - w[0]).collect();
        let dt_min = dts.iter().copied().fold(f32::INFINITY, f32::min);
        let dt_max = dts.iter().copied().fold(0.0f32, f32::max);
        assert!(dt_max - dt_min > 0.15, "expected aperiodic intervals, got {dt_min}..{dt_max}");
    }
}
