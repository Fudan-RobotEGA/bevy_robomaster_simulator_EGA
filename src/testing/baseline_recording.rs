use avian3d::prelude::*;
use bevy::prelude::*;
use serde::Serialize;
use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::PathBuf,
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    thread::{self, JoinHandle},
};

use crate::{
    components::{Controlled, Infantry, InfantryChassis, InfantryGimbal, InfantryLaunchOffset},
    robomaster::prelude::ArmorRoot,
    systems::patrol::PatrolRobot,
    talos::{to_ros_quat, to_ros_translation},
    testing::{baseline_motion::{self, CruiseLane, MotionPlan, Profile}, cli::SimulatorCli, domain_motion::{DistanceBand, Domain}},
};

// The real detector has intermittent observations when a plate faces the camera
// exactly head-on. Use the same visibly oblique initial phase in all six profiles.
const INITIAL_YAW_RAD: f32 = std::f32::consts::FRAC_PI_6;

#[derive(Clone, Copy, Debug, Serialize)]
struct Geometry {
    center_local: Vec3,
    radius_even_m: f32,
    radius_odd_m: f32,
    height_even_m: f32,
    height_odd_m: f32,
    yaw_offset_rad: f32,
}

impl Geometry {
    fn from_plates(plates: [Transform; 4]) -> Result<Self, String> {
        let center = plates.iter().map(|p| p.translation).sum::<Vec3>() / 4.0;
        let offsets = plates.map(|p| to_ros_translation(p.translation - center));
        let inward = to_ros_translation(plates[0].rotation * Vec3::Y);
        let geometry = Self {
            center_local: center,
            radius_even_m: (offsets[0].xy().length() + offsets[2].xy().length()) / 2.0,
            radius_odd_m: (offsets[1].xy().length() + offsets[3].xy().length()) / 2.0,
            height_even_m: (offsets[0].z + offsets[2].z) / 2.0,
            height_odd_m: (offsets[1].z + offsets[3].z) / 2.0,
            yaw_offset_rad: inward.y.atan2(inward.x),
        };
        // Plate 0 has its inward normal on chassis +ROS X. Derive yaw from
        // that normal, then check all four CENTER nodes against the EKF model.
        geometry.validate(plates)?;
        Ok(geometry)
    }

    fn validate(self, plates: [Transform; 4]) -> Result<(), String> {
        for (id, plate) in plates.iter().enumerate() {
            let angle = self.yaw_offset_rad + id as f32 * std::f32::consts::FRAC_PI_2;
            let (sin, cos) = angle.sin_cos();
            let (radius, height) = if id % 2 == 0 {
                (self.radius_even_m, self.height_even_m)
            } else {
                (self.radius_odd_m, self.height_odd_m)
            };
            let expected = Vec3::new(-radius * cos, -radius * sin, height);
            let actual = to_ros_translation(plate.translation - self.center_local);
            let inward = to_ros_translation(plate.rotation * Vec3::Y).xy().normalize();
            let normal = Vec2::new(cos, sin);
            if (expected - actual).length() > 0.001 || inward.distance(normal) > 0.001 {
                return Err(format!(
                    "plate {id} CENTER/normal disagrees with the four-plate model: {actual:?}, {inward:?}"
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Sample {
    tick: u32,
    sim_time_s: f64,
    position: Vec3,
    velocity: Vec3,
    yaw: f32,
    vyaw: f32,
}

impl Sample {
    fn new(run: &BaselineRun, root: Vec3, chassis_rotation: Quat, velocity: Vec3, vyaw: f32) -> Self {
        let geometry = run.geometry.unwrap();
        let offset = chassis_rotation * geometry.center_local;
        let position = root + offset;
        let velocity = velocity + (Vec3::Y * vyaw).cross(offset);
        let forward = to_ros_translation(chassis_rotation * Vec3::NEG_Z);
        Self {
            tick: run.tick,
            sim_time_s: f64::from(run.tick) * run.step_s,
            position: to_ros_translation(position),
            velocity: to_ros_translation(velocity),
            yaw: forward.y.atan2(forward.x) + geometry.yaw_offset_rad,
            vyaw,
        }
    }

    fn write(self, file: &mut impl Write) -> io::Result<()> {
        let [x, y, z] = self.position.to_array();
        let [vx, vy, vz] = self.velocity.to_array();
        writeln!(file, "{x},{y},{z},{vx},{vy},{vz},{},{}", self.yaw, self.vyaw)
    }
}

#[derive(Clone)]
pub(crate) struct FrameSnapshot {
    state: Sample,
    camera: Vec3,
    orientation: Quat,
    odom: Vec3,
    recorder: Arc<Recorder>,
}

impl FrameSnapshot {
    pub(crate) fn publish(self, sequence: u64, timestamp_ns: u64) {
        self.recorder.push(Row::Frame {
            state: self.state,
            camera: self.camera,
            orientation: self.orientation,
            odom: self.odom,
            sequence,
            timestamp_ns,
        });
    }
}

enum Row {
    Truth(Sample),
    Frame {
        state: Sample,
        camera: Vec3,
        orientation: Quat,
        odom: Vec3,
        sequence: u64,
        timestamp_ns: u64,
    },
}

#[derive(Serialize)]
struct Manifest {
    run_id: String,
    seed: u64,
    motion_profile: Profile,
    coordinate_system: &'static str,
    fixed_step_s: f64,
    initial_yaw_rad: f32,
    steps: u32,
    segments: MotionPlan,
    geometry: Geometry,
    #[serde(skip_serializing_if = "Option::is_none")]
    domain: Option<Domain>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    maneuver_events_s: Vec<f32>,
}

pub(crate) struct Recorder {
    sender: crossbeam_channel::Sender<Row>,
    worker: std::sync::Mutex<Option<JoinHandle<io::Result<(u32, u64)>>>>,
    failed: Arc<AtomicBool>,
}

impl Recorder {
    fn start(directory: PathBuf, manifest: Manifest) -> io::Result<Self> {
        if let Some(parent) = directory.parent().filter(|path| !path.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir(&directory)?;
        let truth = File::create_new(directory.join("target_truth.csv"))?;
        let frames = File::create_new(directory.join("frame_index.csv"))?;
        let (sender, receiver) = crossbeam_channel::bounded(4096);
        let failed = Arc::new(AtomicBool::new(false));
        let worker_failed = failed.clone();
        let worker = thread::Builder::new().name("ekf-baseline-csv".into()).spawn(move || {
            let mut truth = BufWriter::new(truth);
            let mut frames = BufWriter::new(frames);
            writeln!(truth, "run_id,target_id,tick,sim_time_s,x,y,z,vx,vy,vz,yaw,vyaw")?;
            writeln!(frames, "run_id,frame_seq,sim_time_s,wall_timestamp_ns,fixed_tick,cam_x,cam_y,cam_z,cam_qx,cam_qy,cam_qz,cam_qw,odom_x,odom_y,odom_z,snap_x,snap_y,snap_z,snap_vx,snap_vy,snap_vz,snap_yaw,snap_vyaw")?;
            let mut truth_count = 0;
            let mut frame_count = 0;
            let run_id = &manifest.run_id;
            for row in receiver {
                match row {
                    Row::Truth(state) => {
                        write!(truth, "{run_id},infantry,{},{:.12},", state.tick, state.sim_time_s)?;
                        state.write(&mut truth)?;
                        truth_count += 1;
                    }
                    Row::Frame { state, camera, orientation, odom, sequence, timestamp_ns } => {
                        let [x, y, z] = camera.to_array();
                        let [qx, qy, qz, qw] = orientation.to_array();
                        let [ox, oy, oz] = odom.to_array();
                        write!(frames, "{run_id},{sequence},{:.12},{timestamp_ns},{},{x},{y},{z},{qx},{qy},{qz},{qw},{ox},{oy},{oz},", state.sim_time_s, state.tick)?;
                        state.write(&mut frames)?;
                        frame_count += 1;
                    }
                }
            }
            truth.flush()?;
            frames.flush()?;
            if worker_failed.load(Ordering::Relaxed) || truth_count != manifest.steps || frame_count == 0 {
                return Err(io::Error::other("baseline did not complete or has no Talos frames"));
            }
            let staged = directory.join(".run_meta.json.part");
            let mut file = BufWriter::new(File::create_new(&staged)?);
            let mut json = serde_json::to_value(&manifest)?;
            json["frame_count"] = frame_count.into();
            serde_json::to_writer_pretty(&mut file, &json)?;
            writeln!(file)?;
            file.flush()?;
            drop(file);
            fs::rename(staged, directory.join("run_meta.json"))?;
            Ok((truth_count, frame_count))
        })?;
        Ok(Self {
            sender,
            worker: std::sync::Mutex::new(Some(worker)),
            failed,
        })
    }

    fn push(&self, row: Row) {
        if self.sender.try_send(row).is_err() {
            self.failed.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let (replacement, _) = crossbeam_channel::bounded(0);
        drop(std::mem::replace(&mut self.sender, replacement));
        let result = self.worker.get_mut().unwrap().take().unwrap().join();
        match result {
            Ok(Ok((truth, frames))) if !self.failed.load(Ordering::Relaxed) => {
                info!("EKF baseline recorded {truth} physics samples and {frames} Talos frames");
            }
            _ => error!("EKF baseline recording incomplete: {result:?}"),
        }
    }
}

#[derive(Resource)]
pub(crate) struct BaselineRun {
    directory: PathBuf,
    profile: Profile,
    seed: u64,
    seconds: u32,
    steps: u32,
    step_s: f64,
    tick: u32,
    plan: Option<MotionPlan>,
    geometry: Option<Geometry>,
    recorder: Option<Arc<Recorder>>,
    last: Option<Sample>,
    linear_sign: f32,
    cruise_lane: Option<CruiseLane>,
    domain: Option<Domain>,
}

impl BaselineRun {
    pub(crate) fn from_cli(cli: &SimulatorCli) -> Option<Self> {
        Some(Self {
            directory: cli.truth_dir.clone()?,
            profile: cli.baseline?,
            seed: cli.baseline_seed,
            seconds: cli.baseline_seconds,
            steps: 0,
            step_s: 0.0,
            tick: 0,
            plan: None,
            geometry: None,
            recorder: None,
            last: None,
            linear_sign: 1.0,
            cruise_lane: None,
            domain: cli.baseline_domain(),
        })
    }

    pub(crate) fn snapshot(&self, camera: &GlobalTransform, gimbal: &GlobalTransform) -> Option<FrameSnapshot> {
        Some(FrameSnapshot {
            state: self.last?,
            camera: to_ros_translation(camera.translation()),
            orientation: to_ros_quat(camera.rotation()),
            odom: to_ros_translation(gimbal.translation()),
            recorder: self.recorder.clone()?,
        })
    }
}

fn initialize(
    mut commands: Commands,
    mut run: ResMut<BaselineRun>,
    fixed: Res<Time<Fixed>>,
    target: Query<(Entity, &Position), (With<PatrolRobot>, With<Infantry>)>,
    observer: Query<(Entity, &Position), (With<Controlled>, With<Infantry>)>,
    children: Query<&Children>,
    chassis: Query<&GlobalTransform, With<InfantryChassis>>,
    armor: Query<(&Name, &GlobalTransform), With<ArmorRoot>>,
    centers: Query<(&Name, &GlobalTransform)>,
    mut exit: MessageWriter<AppExit>,
) {
    if run.geometry.is_some() {
        return;
    }
    let (Ok((entity, target_position)), Ok((observer_entity, observer_position))) =
        (target.single(), observer.single()) else { return };
    if target_position.0.y > 0.26 || observer_position.0.y > 0.26 {
        return; // Wait for both rigid bodies to settle on the flat floor.
    }
    let Some(base) = children.iter_descendants(entity).find_map(|child| chassis.get(child).ok()) else {
        return;
    };
    let mut plates = [None; 4];
    for descendant in children.iter_descendants(entity) {
        let Ok((name, root)) = armor.get(descendant) else { continue };
        let id = match name.as_str() {
            "2_ARMOR_ROOT" => 0,
            "3_ARMOR_ROOT" => 1,
            "1_ARMOR_ROOT" => 2,
            "_ARMOR_ROOT" => 3,
            _ => continue,
        };
        if let Some(center) = children.iter_descendants(descendant).find_map(|e| {
            let (name, pose) = centers.get(e).ok()?;
            name.as_str().ends_with("CENTER").then_some(pose)
        }) {
            plates[id] = Some(
                center.reparented_to(base).with_rotation(root.reparented_to(base).rotation),
            );
        }
    }
    let [Some(a), Some(b), Some(c), Some(d)] = plates else { return };
    if let Some(domain) = run.domain {
        if let Some(span) = domain.patrol_span_m {
            let center = Vec2::new(observer_position.0.x, observer_position.0.z - domain.distance_m);
            let (sin, cos) = domain.patrol_heading_rad.unwrap_or(0.0).sin_cos();
            let accel = domain.patrol_accel_m_s2.unwrap_or(36.0);
            run.linear_sign = if (run.seed & 1) == 0 { 1.0 } else { -1.0 };
            run.cruise_lane = Some(if domain.patrol_random {
                CruiseLane::custom_random(center, Vec2::new(cos, sin), 0.5 * span, accel, run.seed, run.linear_sign)
            } else {
                CruiseLane::custom(center, Vec2::new(cos, sin), 0.5 * span, accel)
            });
        }
    }
    if run.cruise_lane.is_none() && run.profile == Profile::LinearMulti {
        let seed = run.seed;
        if let Some(domain) = run.domain.as_mut() {
            let jitter = ((seed % 13) as f32 / 12. - 0.5) * 0.04;
            domain.distance_m = match domain.band {
                DistanceBand::Near => 2.10 + jitter,
                DistanceBand::Mid => 3.43 + jitter,
                DistanceBand::Far => 5.22 + jitter,
                _ => domain.distance_m,
            };
            run.cruise_lane = Some(CruiseLane::new(
                Vec2::new(observer_position.0.x, observer_position.0.z - domain.distance_m),
                seed, domain.distance_m,
            ));
        }
    }
    let start = || -> Result<_, Box<dyn std::error::Error>> {
        let geometry = Geometry::from_plates([a, b, c, d])?;
        let step_s = fixed.timestep().as_secs_f64();
        let steps = (f64::from(run.seconds) / step_s).round() as u32;
        let run_id = format!("{:?}-{}-{}", run.profile, run.seed,
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()).to_lowercase();
        let recorder = Recorder::start(run.directory.clone(), Manifest {
            run_id, seed: run.seed, motion_profile: run.profile,
            coordinate_system: "ROS map; Bevy (-z,-x,y), metres/radians; origin offset recorded as odom_xyz; z is the mean plate height",
            fixed_step_s: step_s, initial_yaw_rad: run.domain.map_or(INITIAL_YAW_RAD, |d| d.yaw_rad), steps,
            segments: MotionPlan::new(run.profile, run.seed, steps, step_s),
            geometry,
            domain: run.domain,
            maneuver_events_s: run.domain.map_or_else(Vec::new, |domain|
                domain.event_times(run.profile, run.seconds as f32)),
        })?;
        Ok((geometry, step_s, steps, recorder))
    };
    match start() {
        Ok((geometry, step_s, steps, recorder)) => {
            // Use the same scene bodies and models with deterministic velocity integration.
            for body in [entity, observer_entity] {
                commands.entity(body).insert((RigidBody::Kinematic, LinearVelocity::ZERO));
            }
            if let Some(domain) = run.domain {
                let mut position = Vec3::new(observer_position.0.x, target_position.0.y,
                    observer_position.0.z - domain.distance_m);
                if domain.patrol_span_m.is_some() {
                    if let Some(lane) = run.cruise_lane {
                        // Start inside initial camera FOV (~+/-22 deg) so tracking locks from Frame 0.
                        let max_fov_off = (0.38 * domain.distance_m).min(0.65 * lane.half_length());
                        let signed_off = if lane.half_length() >= 6.0 {
                            -max_fov_off * run.linear_sign
                        } else {
                            ((domain.phase_rad / std::f32::consts::TAU) - 0.5) * 2.0 * max_fov_off
                        };
                        let off = lane.axis() * signed_off;
                        position.x += off.x;
                        position.z += off.y;
                    }
                }
                commands.entity(entity).insert(Position(position));
            }
            run.geometry = Some(geometry);
            run.step_s = step_s;
            run.steps = steps;
            run.plan = Some(MotionPlan::new(run.profile, run.seed, steps, step_s));
            run.recorder = Some(Arc::new(recorder));
            info!("EKF baseline started with {steps} fixed steps");
        }
        Err(error) => {
            error!("Cannot initialize EKF baseline: {error}");
            exit.write(AppExit::error());
        }
    }
}

fn drive(
    mut run: ResMut<BaselineRun>,
    mut target: Query<(Entity, &Position, &mut LinearVelocity), With<PatrolRobot>>,
    children: Query<&Children>,
    mut chassis: Query<(&mut Transform, &mut InfantryChassis)>,
) {
    let Some(plan) = &run.plan else { return };
    if run.tick >= run.steps { return }
    let Ok((entity, position, mut velocity)) = target.single_mut() else { return };
    let dt = run.step_s as f32;
    let (requested, requested_rate) = plan.commands(run.tick, dt);
    let distance = run.domain.map_or(5., |d| d.distance_m);
    let p = Vec2::new(position.0.x, position.0.z + distance - 5.);
    let v = Vec2::new(velocity.0.x, velocity.0.z);
    let desired = if run.cruise_lane.is_some() {
        Vec2::ZERO // The corridor integrates its own exact cruise and braking rate.
    } else if let Some(demand) = run.domain.and_then(|domain| domain.maneuver(run.profile, run.tick as f32 * dt)) {
        let center = Vec2::new(0., -5.);
        let offset = p - center;
        // Keep the whole orbit inside the visible patch. The correction
        // begins outside its centre region and leaves short strafes intact.
        let inward = offset.signum() * (offset.abs() - Vec2::new(0.60, 0.85)).max(Vec2::ZERO) * 4.;
        let desired = demand - inward;
        if run.profile == Profile::ExtremeRangeCombined {
            let limits = if distance < 2. { (1.6, 2.0) } else { (5.8, 6.8) };
            let range = -position.0.z;
            let correction = ((range - limits.1).max(0.) - (limits.0 - range).max(0.)) * 10.;
            Vec2::new(desired.x, desired.y.clamp(-0.7, 0.7) + correction)
        } else { desired }
    } else if run.profile == Profile::Linear {
        if p.x.abs() > 0.92 && p.x.signum() == run.linear_sign {
            run.linear_sign = -run.linear_sign;
        }
        Vec2::new(requested.x * run.linear_sign, 0.0)
    } else if run.profile == Profile::LinearMulti {
        baseline_motion::lane_velocity(p, Vec2::new(requested.x, requested.z), &mut run.linear_sign)
    } else {
        Vec2::new(requested.x, requested.z)
    };
    let v = if let Some(mut lane) = run.cruise_lane {
        let cruise_speed = run.domain.and_then(|d| d.patrol_speed_m_s).unwrap_or_else(|| requested.length());
        let out = lane.velocity(Vec2::new(position.0.x, position.0.z), v, cruise_speed, &mut run.linear_sign, dt);
        run.cruise_lane = Some(lane);
        out
    } else if let Some(domain) = run.domain {
        if domain.stage9_speed_band.is_some() && run.profile == Profile::StartStopReversal {
            baseline_motion::scripted_strafe_velocity(p, v, desired, dt, 30.)
        } else if domain.uses_strafe(run.profile) {
            baseline_motion::scripted_strafe_velocity(p, v, desired, dt, domain.strafe_acceleration())
        } else {
            let desired = Vec2::new(domain.smooth(v.x, desired.x, dt), domain.smooth(v.y, desired.y, dt));
            baseline_motion::cruise_velocity(p, v, desired, dt)
        }
    } else if run.profile == Profile::LinearMulti {
        baseline_motion::cruise_velocity(p, v, desired, dt)
    } else {
        baseline_motion::smooth_velocity(p, v, desired, dt)
    };
    velocity.0 = Vec3::new(v.x, 0.0, v.y);
    for child in children.iter_descendants(entity) {
        if let Ok((mut tf, mut base)) = chassis.get_mut(child) {
            if run.tick == 0 {
                base.yaw = run.domain.map_or(INITIAL_YAW_RAD, |d| d.yaw_rad);
            }
            let exact_rate = matches!(run.profile, Profile::Spin | Profile::SpinMulti) ||
                (matches!(run.profile, Profile::PeriodicSpin | Profile::CombinedLong) &&
                 f64::from(run.tick) * run.step_s < 10.);
            let w = if let Some(domain) = run.domain {
                let want = domain.rate(run.tick as f32 * dt).unwrap_or(requested_rate);
                if run.profile == Profile::SpinMulti || domain.stage9_speed_band.is_some() { want }
                else { domain.smooth(base.yaw_velocity, want, dt) }
            } else if exact_rate {
                requested_rate
            } else {
                baseline_motion::smooth_rate(base.yaw_velocity, requested_rate, dt)
            };
            base.yaw_velocity = w;
            base.yaw = (base.yaw + w * dt).rem_euclid(std::f32::consts::TAU);
            tf.rotation = Quat::from_rotation_y(base.yaw);
            break;
        }
    }
    run.tick += 1;
}

fn domain_observer(
    run: Res<BaselineRun>,
    bench: Option<Res<crate::testing::benchmark::BenchmarkState>>,
    target: Query<(&Position, &LinearVelocity), (With<PatrolRobot>, Without<Controlled>)>,
    observer: Query<(&Position, &Transform, &mut LinearVelocity), (With<Controlled>, With<Infantry>, Without<InfantryGimbal>)>,
    gimbal: Query<&mut Transform, (With<Controlled>, With<InfantryGimbal>, Without<InfantryLaunchOffset>)>,
    launch_mount: Query<&Transform, (With<Controlled>, With<InfantryLaunchOffset>, Without<InfantryGimbal>)>,
) {
    let Some(domain) = run.domain else { return };
    if run.tick == 0 { return; }
    let (mut observer, mut gimbal) = (observer, gimbal);
    let (Ok((target, target_velocity)), Ok((origin, root, mut velocity)), Ok(mut gimbal), Ok(mount)) =
        (target.single(), observer.single_mut(), gimbal.single_mut(), launch_mount.single()) else { return };
    let dt = run.step_s as f32;
    let t = run.tick as f32 * dt;
    velocity.0 = if run.cruise_lane.is_some() && domain.observer_speed_m_s > 0. {
        // The test observer moves parallel to the lane at a fraction of the
        // target speed so the entire cruise remains in the assigned annulus.
        target_velocity.0 * (domain.observer_speed_m_s * 0.22).clamp(0.22, 0.45)
    } else {
        domain.observer_velocity(t)
    };
    if bench.is_some_and(|b| b.auto_fire && b.running) {
        return;
    }
    let eye = origin.0 + Vec3::Y * 0.17;
    let interest = target.0 + Vec3::new(0.12 * (1.1 * t + domain.phase_rad).sin(), -0.05, 0.);
    let sight = Transform::from_translation(eye).looking_at(interest, Vec3::Y).rotation;
    let optical_mount = mount.rotation * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let desired = root.rotation.inverse() * sight * optical_mount.inverse();
    let fraction = (2.0 * dt / gimbal.rotation.angle_between(desired).max(1e-6)).min(1.0);
    gimbal.rotation = gimbal.rotation.slerp(desired, fraction);
}

fn record_fixed(
    mut run: ResMut<BaselineRun>,
    target: Query<(Entity, &Position, &LinearVelocity), With<PatrolRobot>>,
    chassis: Query<(&Transform, &InfantryChassis)>,
    children: Query<&Children>,
    mut exit: MessageWriter<AppExit>,
) {
    if run.tick == 0 || run.last.is_some_and(|sample| sample.tick == run.tick) { return }
    let Ok((entity, position, velocity)) = target.single() else { return };
    let Some((tf, data)) = children.iter_descendants(entity).find_map(|e| chassis.get(e).ok()) else { return };
    let sample = Sample::new(&run, position.0, tf.rotation, velocity.0, data.yaw_velocity);
    run.last = Some(sample);
    let recorder = run.recorder.as_ref().unwrap();
    recorder.push(Row::Truth(sample));
    if recorder.failed.load(Ordering::Relaxed) {
        error!("EKF baseline writer failed or its queue filled");
        exit.write(AppExit::error());
    } else if run.tick == run.steps {
        exit.write(AppExit::Success);
    }
}

pub(crate) fn install(app: &mut App, run: BaselineRun) {
    app.insert_resource(run)
        .add_systems(Last, initialize)
        .add_systems(FixedUpdate, (drive, domain_observer).chain())
        .add_systems(FixedPostUpdate, record_fixed.after(PhysicsSystems::Last));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vehicle_asset_plate_centers_and_normals_match_target_at_rest_and_in_spin() {
        let asset = include_bytes!("../../assets/vehicle.glb");
        let size = u32::from_le_bytes(asset[12..16].try_into().unwrap()) as usize;
        let gltf: serde_json::Value = serde_json::from_slice(&asset[20..20 + size]).unwrap();
        let nodes = gltf["nodes"].as_array().unwrap();
        let node = |name: &str| nodes.iter().find(|node| node["name"] == name).unwrap();
        let plates = ["2_ARMOR_ROOT", "3_ARMOR_ROOT", "1_ARMOR_ROOT", "_ARMOR_ROOT"].map(|name| {
            let root = node(name);
            let offset: [f32; 3] = serde_json::from_value(root["translation"].clone()).unwrap();
            let rotation: [f32; 4] = serde_json::from_value(root["rotation"].clone()).unwrap();
            let center = node(&name.replace("ROOT", "CENTER"));
            let center_offset: [f32; 3] = serde_json::from_value(center["translation"].clone())
                .unwrap_or([0.0; 3]);
            let rotation = Quat::from_array(rotation);
            Transform::from_translation(Vec3::from_array(offset) + rotation * Vec3::from_array(center_offset))
                .with_rotation(rotation)
        });
        let geometry = Geometry::from_plates(plates).unwrap();
        assert!(geometry.yaw_offset_rad.abs() < 0.001);
        let cli = SimulatorCli {
            baseline: Some(Profile::Spin),
            truth_dir: Some(PathBuf::new()),
            ..default()
        };
        let mut run = BaselineRun::from_cli(&cli).unwrap();
        run.geometry = Some(geometry);
        for (yaw, yaw_rate) in [(0.0_f32, 0.0), (0.7, 6.0), (2.8, 6.0), (-2.1, -6.0)] {
            let rotation = Quat::from_rotation_y(yaw);
            let root = Vec3::new(-0.3, 0.23, -5.2);
            let sample = Sample::new(&run, root, rotation, Vec3::ZERO, yaw_rate);
            let center = sample.position;
            assert!((sample.vyaw - yaw_rate).abs() < 0.001);
            let dt = 0.001;
            let next = Quat::from_rotation_y(yaw + yaw_rate * dt);
            let delta = next * geometry.center_local - rotation * geometry.center_local;
            assert!(sample.velocity.distance(to_ros_translation(delta) / dt) < 0.001);
            let world = plates.map(|plate| to_ros_translation(root + rotation * plate.translation));
            assert!(center.distance(world.iter().copied().sum::<Vec3>() / 4.0) < 0.001);
            for (id, actual) in world.into_iter().enumerate() {
                let angle = sample.yaw + id as f32 * std::f32::consts::FRAC_PI_2;
                let (radius, height) = if id % 2 == 0 {
                    (geometry.radius_even_m, geometry.height_even_m)
                } else {
                    (geometry.radius_odd_m, geometry.height_odd_m)
                };
                let predicted = center + Vec3::new(-radius * angle.cos(), -radius * angle.sin(), height);
                assert!(predicted.distance(actual) < 0.001, "plate {id}, yaw {yaw}");
            }
        }
    }
}
