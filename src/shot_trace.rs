use avian3d::prelude::{CollisionEnd, CollisionStart, LinearVelocity};
use bevy::prelude::*;
use std::collections::BTreeMap;
use std::fs::{create_dir_all, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::components::{Controlled, Infantry, InfantryChassis, InfantryGimbal};
use crate::robomaster::prelude::Armor;
use crate::testing::kinematics::{RotationMode, TargetKinematicsConfig};
use crate::systems::patrol::PatrolRobot;

/// Attached to fired projectiles only when a shot trace is requested.
#[derive(Component, Clone, Copy, Debug)]
pub struct ShotTraceTag {
    pub shot_id: u64,
}

#[derive(Clone, Debug, Default)]
struct ClosestArmor {
    distance: f32,
    age_s: f32,
    armor_pos: Vec3,
    armor_rot: Quat,
    projectile_pos: Vec3,
    projectile_vel: Vec3,
    target_center: Vec3,
    target_omega: f32,
    armor_label: u8,
    armor_type: u8,
    armor_name: String,
}

#[derive(Clone, Debug)]
struct ShotRecord {
    shot_id: u64,
    benchmark_active: bool,
    requested_wall_ns: u64,
    spawned_wall_ns: u64,
    ended_wall_ns: u64,
    requested_real_s: f64,
    spawned_real_s: f64,
    ended_real_s: f64,
    requested_sim_s: f64,
    spawned_sim_s: f64,
    ended_sim_s: f64,
    sampled_delay_s: f64,
    actual_delay_s: f64,
    launch_pos: Vec3,
    launch_dir: Vec3,
    launch_vel: Vec3,
    gimbal_local_yaw: f32,
    gimbal_pitch: f32,
    target_omega: f32,
    target_sim_elapsed: f32,
    configured_speed: f32,
    outcome: &'static str,
    outcome_label: &'static str,
    closest: Option<ClosestArmor>,
    emitted: bool,
}

#[derive(Resource)]
pub struct ShotTrace {
    enabled: bool,
    output: Option<BufWriter<File>>,
    truth_output: Option<BufWriter<File>>,
    next_id: u64,
    records: BTreeMap<u64, ShotRecord>,
    write_errors: u64,
}

impl ShotTrace {
    pub fn new(path: Option<&Path>, truth_path: Option<&Path>) -> Self {
        let output = path.and_then(|path| {
            if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
                if let Err(error) = create_dir_all(parent) {
                    error!("Shot trace cannot create {}: {error}", parent.display());
                    return None;
                }
            }
            match File::create(path) {
                Ok(file) => {
                    info!("Shot trace -> {}", path.display());
                    let mut writer = BufWriter::new(file);
                    let header = CSV_HEADER;
                    if writeln!(writer, "{header}").is_err() {
                        error!("Shot trace cannot write header");
                        return None;
                    }
                    Some(writer)
                }
                Err(error) => {
                    error!("Shot trace cannot create {}: {error}", path.display());
                    None
                }
            }
        });
        let truth_output = truth_path.and_then(|path| {
            if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
                let _ = create_dir_all(parent);
            }
            match File::create(path) {
                Ok(file) => {
                    let mut writer = BufWriter::new(file);
                    if writeln!(writer, "wall_ns,sim_s,armor_name,world_x,world_y,world_z,rel_x,rel_y,rel_z,range_m").is_err() {
                        return None;
                    }
                    info!("Target truth trace -> {}", path.display());
                    Some(writer)
                }
                Err(error) => {
                    error!("Target truth trace cannot create {}: {error}", path.display());
                    None
                }
            }
        });
        Self {
            enabled: output.is_some(),
            output,
            truth_output,
            next_id: 1,
            records: BTreeMap::new(),
            write_errors: 0,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn next_shot_id(&mut self) -> Option<u64> {
        if !self.enabled {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        Some(id)
    }

    pub fn record_launch(
        &mut self,
        shot_id: Option<u64>,
        benchmark_active: bool,
        requested_wall_ns: u64,
        spawned_wall_ns: u64,
        requested_real_s: f64,
        spawned_real_s: f64,
        requested_sim_s: f64,
        spawned_sim_s: f64,
        sampled_delay_s: f64,
        launch_pos: Vec3,
        launch_dir: Vec3,
        launch_vel: Vec3,
        gimbal_local_yaw: f32,
        gimbal_pitch: f32,
        kinematics: &TargetKinematicsConfig,
        configured_speed: f32,
    ) -> Option<u64> {
        let shot_id = shot_id?;
        let dir = if kinematics.clockwise { -1.0 } else { 1.0 };
        let target_omega = match kinematics.rotation_mode {
            RotationMode::Constant => dir * kinematics.constant_speed,
            RotationMode::Harmonic => {
                let sine = (2.0 * std::f32::consts::PI * kinematics.elapsed_time
                    / kinematics.harmonic_period.max(0.1))
                .sin();
                dir * (kinematics.harmonic_base_speed + kinematics.harmonic_amplitude * sine).max(0.0)
            }
            RotationMode::SpinStop => kinematics.current_spin_stop_omega(),
            _ => 0.0,
        };
        self.records.insert(
            shot_id,
            ShotRecord {
                shot_id,
                benchmark_active,
                requested_wall_ns,
                spawned_wall_ns,
                ended_wall_ns: 0,
                requested_real_s,
                spawned_real_s,
                ended_real_s: 0.0,
                requested_sim_s,
                spawned_sim_s,
                ended_sim_s: 0.0,
                sampled_delay_s,
                actual_delay_s: spawned_real_s - requested_real_s,
                launch_pos,
                launch_dir,
                launch_vel,
                gimbal_local_yaw,
                gimbal_pitch,
                target_omega,
                target_sim_elapsed: kinematics.elapsed_time,
                configured_speed,
                outcome: "inflight_at_exit",
                outcome_label: "",
                closest: None,
                emitted: false,
            },
        );
        Some(shot_id)
    }

    pub fn update_closest(
        &mut self,
        shot_id: u64,
        age_s: f32,
        armor_pos: Vec3,
        armor_rot: Quat,
        projectile_pos: Vec3,
        projectile_vel: Vec3,
        target_center: Vec3,
        target_omega: f32,
        armor_label: u8,
        armor_type: u8,
        armor_name: &str,
    ) {
        let Some(record) = self.records.get_mut(&shot_id) else {
            return;
        };
        let distance = (armor_pos - projectile_pos).length();
        if record.closest.as_ref().is_none_or(|old| distance < old.distance) {
            record.closest = Some(ClosestArmor {
                distance,
                age_s,
                armor_pos,
                armor_rot,
                projectile_pos,
                projectile_vel,
                target_center,
                target_omega,
                armor_label,
                armor_type,
                armor_name: armor_name.to_owned(),
            });
        }
    }

    fn mark_collision(
        &mut self,
        shot_id: u64,
        is_armor: bool,
        label: &'static str,
        wall_ns: u64,
        real_s: f64,
        sim_s: f64,
    ) {
        let Some(record) = self.records.get_mut(&shot_id) else {
            return;
        };
        if is_armor {
            record.outcome = "hit";
            record.outcome_label = label;
        } else if record.outcome != "hit" {
            record.outcome = "collision_non_armor";
            record.outcome_label = label;
        }
        if record.ended_wall_ns == 0 {
            record.ended_wall_ns = wall_ns;
            record.ended_real_s = real_s;
            record.ended_sim_s = sim_s;
        }
    }

    pub fn finish_lifetime(&mut self, shot_id: u64, wall_ns: u64, real_s: f64, sim_s: f64) {
        let Some(record) = self.records.get_mut(&shot_id) else {
            return;
        };
        if record.ended_wall_ns != 0 {
            return;
        }
        record.outcome = "expired_no_collision";
        record.ended_wall_ns = wall_ns;
        record.ended_real_s = real_s;
        record.ended_sim_s = sim_s;
    }

    /// Closes all still-unresolved shots at benchmark completion. Shots that are
    /// still airborne there are counted as shots but have not produced a hit,
    /// matching the existing launch/hit accounting.
    pub fn finalize_unresolved(&mut self, wall_ns: u64, real_s: f64, sim_s: f64) {
        for record in self.records.values_mut() {
            if record.ended_wall_ns == 0 {
                record.ended_wall_ns = wall_ns;
                record.ended_real_s = real_s;
                record.ended_sim_s = sim_s;
            }
        }
        self.emit_all();
    }

    fn emit_all(&mut self) {
        let Some(output) = self.output.as_mut() else {
            return;
        };
        for record in self.records.values_mut() {
            if record.emitted {
                continue;
            }
            let row = format_row(record);
            if writeln!(output, "{row}").is_err() {
                self.write_errors += 1;
            } else {
                record.emitted = true;
            }
        }
        if let Err(error) = output.flush() {
            self.write_errors += 1;
            error!("Shot trace flush failed: {error}");
        }
    }
}

impl Drop for ShotTrace {
    fn drop(&mut self) {
        let wall_ns = unix_ns();
        for record in self.records.values_mut() {
            if record.ended_wall_ns == 0 {
                record.ended_wall_ns = wall_ns;
            }
        }
        self.emit_all();
        if let Some(output) = self.truth_output.as_mut() {
            let _ = output.flush();
        }
        if self.enabled() {
            info!(
                "Shot trace closed shots={} write_errors={}",
                self.records.len(),
                self.write_errors
            );
        }
    }
}

const CSV_HEADER: &str = "shot_id,benchmark_active,outcome,outcome_label,request_wall_ns,spawn_wall_ns,end_wall_ns,request_real_s,spawn_real_s,end_real_s,request_sim_s,spawn_sim_s,end_sim_s,sampled_delay_s,actual_delay_s,configured_speed,launch_x,launch_y,launch_z,dir_x,dir_y,dir_z,vel_x,vel_y,vel_z,gimbal_local_yaw,gimbal_pitch,target_omega_rad_s,target_sim_elapsed,closest_found,closest_age_s,closest_distance_m,closest_projectile_x,closest_projectile_y,closest_projectile_z,closest_armor_x,closest_armor_y,closest_armor_z,closest_miss_x,closest_miss_y,closest_miss_z,closest_miss_local_x,closest_miss_local_y,closest_miss_local_z,closest_vel_x,closest_vel_y,closest_vel_z,target_center_x,target_center_y,target_center_z,closest_target_omega_rad_s,closest_armor_label,closest_armor_type,closest_armor_name";

fn format_row(r: &ShotRecord) -> String {
    let c = r.closest.clone().unwrap_or_default();
    let miss = c.armor_pos - c.projectile_pos;
    let local = c.armor_rot.inverse() * miss;
    format!(
        "{},{},{},{},{},{},{},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.4},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{},{},{}",
        r.shot_id,
        u8::from(r.benchmark_active),
        r.outcome,
        r.outcome_label,
        r.requested_wall_ns,
        r.spawned_wall_ns,
        r.ended_wall_ns,
        r.requested_real_s,
        r.spawned_real_s,
        r.ended_real_s,
        r.requested_sim_s,
        r.spawned_sim_s,
        r.ended_sim_s,
        r.sampled_delay_s,
        r.actual_delay_s,
        r.configured_speed,
        r.launch_pos.x, r.launch_pos.y, r.launch_pos.z,
        r.launch_dir.x, r.launch_dir.y, r.launch_dir.z,
        r.launch_vel.x, r.launch_vel.y, r.launch_vel.z,
        r.gimbal_local_yaw,
        r.gimbal_pitch,
        r.target_omega,
        r.target_sim_elapsed,
        u8::from(r.closest.is_some()),
        c.age_s,
        c.distance,
        c.projectile_pos.x, c.projectile_pos.y, c.projectile_pos.z,
        c.armor_pos.x, c.armor_pos.y, c.armor_pos.z,
        miss.x, miss.y, miss.z,
        local.x, local.y, local.z,
        c.projectile_vel.x, c.projectile_vel.y, c.projectile_vel.z,
        c.target_center.x, c.target_center.y, c.target_center.z,
        c.target_omega,
        c.armor_label,
        c.armor_type,
        c.armor_name,
    )
}

pub fn unix_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

/// Samples the closest approach of each traced projectile to every non-self
/// vehicle armor. This is observation only and does not alter physics.
pub fn update_shot_trace(
    time: Res<Time>,
    mut trace: ResMut<ShotTrace>,
    projectiles: Query<(&ShotTraceTag, &GlobalTransform, &LinearVelocity)>,
    armor_query: Query<(&Armor, &GlobalTransform)>,
    own: Single<&Infantry, With<Controlled>>,
    target_center: Single<&GlobalTransform, (With<PatrolRobot>, Without<Controlled>)>,
) {
    if !trace.enabled() {
        return;
    }
    let now_s = time.elapsed_secs_f64();
    for (tag, projectile_tf, velocity) in &projectiles {
        let Some((spawned_sim_s, omega)) = trace
            .records
            .get(&tag.shot_id)
            .map(|record| (record.spawned_sim_s, record.target_omega))
        else {
            continue;
        };
        let age_s = (now_s - spawned_sim_s).max(0.0);
        let pos = projectile_tf.translation();
        let vel = velocity.0;
        let center = target_center.translation();
        for (armor, armor_tf) in &armor_query {
            // Armor is also attached to lights, bases and trim meshes. Only the
            // four canonical armor-face meshes are meaningful hit targets.
            if armor.team == own.team || !armor.name.ends_with("_ARMOR_C") {
                continue;
            }
            trace.update_closest(
                tag.shot_id,
                age_s as f32,
                armor_tf.translation(),
                armor_tf.rotation(),
                pos,
                vel,
                center,
                omega,
                armor.label as u8,
                armor.spec.armor_type() as u8,
                armor.name.as_str(),
            );
        }
    }
}

fn projectile_shot_id(
    body1: Option<Entity>,
    body2: Option<Entity>,
    collider1: Entity,
    collider2: Entity,
    tags: &Query<&ShotTraceTag>,
) -> Option<(u64, Entity)> {
    for entity in [body1, body2, Some(collider1), Some(collider2)].into_iter().flatten() {
        if let Ok(tag) = tags.get(entity) {
            return Some((tag.shot_id, entity));
        }
    }
    None
}

fn other_entity(
    projectile_entity: Entity,
    body1: Option<Entity>,
    _body2: Option<Entity>,
    collider1: Entity,
    collider2: Entity,
) -> Entity {
    if body1 == Some(projectile_entity) || collider1 == projectile_entity {
        collider2
    } else {
        collider1
    }
}

fn armor_label(entity: Entity, armors: &Query<&Armor>, child_of: &Query<&ChildOf>) -> Option<&'static str> {
    if let Ok(armor) = armors.get(entity) {
        return Some(armor_label_str(armor.label));
    }
    child_of
        .iter_ancestors(entity)
        .find_map(|ancestor| armors.get(ancestor).ok().map(|armor| armor_label_str(armor.label)))
}

fn armor_label_str(label: crate::robomaster::prelude::ArmorLabel) -> &'static str {
    use crate::robomaster::prelude::ArmorLabel;
    match label {
        ArmorLabel::Sentry => "sentry",
        ArmorLabel::One => "one",
        ArmorLabel::Two => "two",
        ArmorLabel::Three => "three",
        ArmorLabel::Four => "four",
        ArmorLabel::Five => "five",
        ArmorLabel::Outpost => "outpost",
        ArmorLabel::Base => "base",
    }
}

/// High-rate physical target truth in the actual gimbal origin frame. Used only
/// to measure raw Solver/PnP and EKF distance errors against known geometry.
pub fn record_target_truth(
    time: Res<Time>,
    mut trace: ResMut<ShotTrace>,
    gimbal: Single<&GlobalTransform, (With<Controlled>, With<InfantryGimbal>, Without<InfantryChassis>)>,
    armor_query: Query<(&Armor, &GlobalTransform)>,
    own: Single<&Infantry, With<Controlled>>,
) {
    let Some(output) = trace.truth_output.as_mut() else {
        return;
    };
    let wall_ns = unix_ns();
    let gimbal_pos = gimbal.translation();
    for (armor, armor_tf) in &armor_query {
        if armor.team == own.team
            || !matches!(armor.name.as_str(), "_ARMOR_C" | "1_ARMOR_C" | "2_ARMOR_C" | "3_ARMOR_C")
        {
            continue;
        }
        let world = armor_tf.translation();
        let rel = world - gimbal_pos;
        let _ = writeln!(
            output,
            "{wall_ns},{:.9},{},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7},{:.7}",
            time.elapsed_secs_f64(), armor.name,
            world.x, world.y, world.z,
            rel.x, rel.y, rel.z, rel.length()
        );
    }
}

pub fn on_shot_collision(
    event: On<CollisionStart>,
    time: Res<Time<Real>>,
    sim_time: Res<Time>,
    mut trace: ResMut<ShotTrace>,
    tags: Query<&ShotTraceTag>,
    armors: Query<&Armor>,
    child_of: Query<&ChildOf>,
) {
    if !trace.enabled() {
        return;
    }
    let Some((shot_id, projectile_entity)) = projectile_shot_id(
        event.body1,
        event.body2,
        event.collider1,
        event.collider2,
        &tags,
    ) else {
        return;
    };
    let other = other_entity(
        projectile_entity,
        event.body1,
        event.body2,
        event.collider1,
        event.collider2,
    );
    // Armor hits are committed on CollisionEnd, exactly like the benchmark's
    // ProjectileStatistics counter. Other contacts are recorded on Start so a
    // miss that bounces off the arena is still attributed to its first contact.
    if armor_label(other, &armors, &child_of).is_none() {
        trace.mark_collision(
            shot_id,
            false,
            "non_armor",
            unix_ns(),
            time.elapsed().as_secs_f64(),
            sim_time.elapsed_secs_f64(),
        );
    }
}

/// Fallback for builds where only the end event reaches the observer.
pub fn on_shot_collision_end(
    event: On<CollisionEnd>,
    time: Res<Time<Real>>,
    sim_time: Res<Time>,
    mut trace: ResMut<ShotTrace>,
    tags: Query<&ShotTraceTag>,
    armors: Query<&Armor>,
    child_of: Query<&ChildOf>,
) {
    if !trace.enabled() {
        return;
    }
    let Some((shot_id, projectile_entity)) = projectile_shot_id(
        event.body1,
        event.body2,
        event.collider1,
        event.collider2,
        &tags,
    ) else {
        return;
    };
    let other = other_entity(
        projectile_entity,
        event.body1,
        event.body2,
        event.collider1,
        event.collider2,
    );
    let label = armor_label(other, &armors, &child_of);
    if let Some(label) = label {
        trace.mark_collision(
            shot_id,
            true,
            label,
            unix_ns(),
            time.elapsed().as_secs_f64(),
            sim_time.elapsed_secs_f64(),
        );
    }
}
