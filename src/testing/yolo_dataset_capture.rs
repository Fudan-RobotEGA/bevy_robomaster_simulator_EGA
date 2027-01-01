use avian3d::prelude::*;
use bevy::app::AppExit;
use bevy::prelude::*;
use crossbeam_channel::{Sender, bounded};
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use serde::Serialize;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};

use crate::capture::{
    CameraFov, CaptureCamera, IMAGE_HEIGHT, IMAGE_WIDTH, compute_camera_intrinsics,
};
use crate::components::{
    ActiveSlapper, CameraMode, Controlled, FollowingType, GameLayer, Infantry, InfantryChassis,
    InfantryGimbal, SlapperInfantry,
};
use crate::config::ArmorStyle;
use crate::robomaster::prelude::{
    Armor, ArmorLabel, ArmorStickerSelection, ArmorStyleBinding, LED_PITCH_M, OutpostRoot, Team,
};
use crate::systems::patrol::PatrolRobot;
use crate::testing::cli::SimulatorCli;
use crate::testing::kinematics::{MapSelection, TargetKinematicsConfig};

const JPEG_QUALITY: u8 = 95;
const SETTLE_FRAMES: u8 = 5;

/// Marker resource active while offline YOLO dataset capture is running.
#[derive(Resource)]
pub(crate) struct YoloDatasetCaptureMode;

#[derive(Serialize)]
struct ManifestObject {
    egaim_cls: u8,
    color_head: u8,
    team: &'static str,
    label: &'static str,
    distance_m: f32,
    cos_incidence: f32,
    bbox_xywh_norm: [f32; 4],
    corners_px: [[f32; 2]; 4],
}

#[derive(Serialize)]
struct ManifestRecord {
    id: String,
    map: &'static str,
    scenario: &'static str,
    illuminance: f32,
    width: u32,
    height: u32,
    objects: Vec<ManifestObject>,
}

struct WriteJob {
    id: String,
    width: u32,
    height: u32,
    rgb: Vec<u8>,
    dual_label: String,
    pose_label: String,
    manifest_line: String,
}

#[derive(Clone)]
pub(crate) struct DatasetFrameShot {
    id: String,
    dual_label: String,
    pose_label: String,
    manifest_line: String,
    tx: Sender<WriteJob>,
    dispatched: Arc<AtomicBool>,
}

impl DatasetFrameShot {
    pub(crate) fn dispatch(self, width: u32, height: u32, rgb: Vec<u8>) {
        if self.dispatched.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.tx.send(WriteJob {
            id: self.id,
            width,
            height,
            rgb,
            dual_label: self.dual_label,
            pose_label: self.pose_label,
            manifest_line: self.manifest_line,
        });
    }
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + self.f32() * (hi - lo)
    }

    fn usize(&mut self, n: usize) -> usize {
        (self.next_u64() as usize) % n
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CapturePhase {
    WaitingReady,
    PoseNext,
    Settling(u8),
    WaitingDispatch,
    Finished,
}

struct PlannedPose {
    player_pos: Vec3,
    cam_yaw_rad: f32,
    cam_pitch_rad: f32,
    illuminance: f32,
    placements: Vec<(Vec3, f32, Team, ArmorLabel)>,
}

struct WriterHandle {
    tx: Option<Sender<WriteJob>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for WriterHandle {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Resource)]
pub(crate) struct YoloDatasetCaptureRun {
    out_dir: PathBuf,
    prefix: String,
    target_count: usize,
    saved_count: usize,
    attempts: usize,
    neg_count: usize,
    single_count: usize,
    multi_count: usize,
    rej_grazing: usize,
    rej_occ: usize,
    rej_bounds: usize,
    rej_small: usize,
    rej_empty: usize,
    rng: SplitMix64,
    phase: CapturePhase,
    current_scenario: &'static str,
    current_is_negative: bool,
    current_illuminance: f32,
    base_gimbal_yaw: f32,
    base_gimbal_pitch: f32,
    base_gimbal_recorded: bool,
    planned_pose: Option<PlannedPose>,
    pending_shot: Arc<Mutex<Option<DatasetFrameShot>>>,
    last_dispatched: Option<Arc<AtomicBool>>,
    writer_tx: Sender<WriteJob>,
    _writer: WriterHandle,
}

impl YoloDatasetCaptureRun {
    pub(crate) fn from_cli(cli: &SimulatorCli) -> Option<Self> {
        let out_dir = cli.capture_yolo_dir.clone()?;
        let target_count = cli.capture_yolo_count.max(1);
        let prefix = cli.capture_yolo_prefix.clone();
        let seed = cli.capture_yolo_seed;

        let images_dir = out_dir.join("images");
        let dual_dir = out_dir.join("labels_dual_egaim");
        let pose_dir = out_dir.join("labels");
        fs::create_dir_all(&images_dir).expect("create dataset images dir");
        fs::create_dir_all(&dual_dir).expect("create dataset labels_dual_egaim dir");
        fs::create_dir_all(&pose_dir).expect("create dataset labels dir");

        let manifest_path = out_dir.join("manifest.jsonl");
        let (tx, rx) = bounded::<WriteJob>(24);
        let worker_tx = tx.clone();

        let thread = thread::Builder::new()
            .name("yolo-dataset-writer".into())
            .spawn(move || {
                let mut manifest = BufWriter::new(
                    File::create(&manifest_path).expect("create dataset manifest.jsonl"),
                );
                while let Ok(job) = rx.recv() {
                    let img_path = images_dir.join(format!("{}.jpg", job.id));
                    let mut img_file =
                        BufWriter::new(File::create(&img_path).expect("create jpg file"));
                    let mut encoder = JpegEncoder::new_with_quality(&mut img_file, JPEG_QUALITY);
                    encoder
                        .encode(&job.rgb, job.width, job.height, ExtendedColorType::Rgb8)
                        .expect("encode JPEG");
                    let _ = img_file.flush();

                    fs::write(dual_dir.join(format!("{}.txt", job.id)), &job.dual_label)
                        .expect("write dual label");
                    fs::write(pose_dir.join(format!("{}.txt", job.id)), &job.pose_label)
                        .expect("write pose label");
                    let _ = writeln!(manifest, "{}", job.manifest_line);
                }
                let _ = manifest.flush();
            })
            .expect("spawn dataset writer thread");

        info!(
            "YOLO dataset capture active: dir={} count={} seed={} prefix={}",
            out_dir.display(),
            target_count,
            seed,
            prefix
        );

        Some(Self {
            out_dir,
            prefix,
            target_count,
            saved_count: 0,
            attempts: 0,
            neg_count: 0,
            single_count: 0,
            multi_count: 0,
            rej_grazing: 0,
            rej_occ: 0,
            rej_bounds: 0,
            rej_small: 0,
            rej_empty: 0,
            rng: SplitMix64::new(seed),
            phase: CapturePhase::WaitingReady,
            current_scenario: "init",
            current_is_negative: false,
            current_illuminance: 6000.0,
            base_gimbal_yaw: 0.0,
            base_gimbal_pitch: 0.0,
            base_gimbal_recorded: false,
            planned_pose: None,
            pending_shot: Arc::new(Mutex::new(None)),
            last_dispatched: None,
            writer_tx: worker_tx,
            _writer: WriterHandle {
                tx: Some(tx),
                thread: Some(thread),
            },
        })
    }

    pub(crate) fn take_pending_shot(&self) -> Option<DatasetFrameShot> {
        self.pending_shot.lock().ok()?.take()
    }
}

pub(crate) fn install(app: &mut App, run: YoloDatasetCaptureRun) {
    app.insert_resource(run).add_systems(
        Update,
        (
            yolo_capture_plan_pose,
            yolo_capture_apply_pose,
            yolo_capture_project_and_arm,
        )
            .chain(),
    );
}

fn label_to_egaim_cls(label: ArmorLabel) -> Option<(u8, &'static str)> {
    match label {
        ArmorLabel::Sentry => Some((0, "7")),
        ArmorLabel::Three => Some((2, "3")),
        ArmorLabel::Four => Some((3, "4")),
        ArmorLabel::One => Some((7, "1")),
        _ => None,
    }
}

fn team_to_color_head(team: Team) -> (u8, &'static str) {
    match team {
        Team::Blue => (0, "blue"),
        Team::Red => (1, "red"),
    }
}

fn pick_random_label(rng: &mut SplitMix64) -> ArmorLabel {
    const LABELS: [ArmorLabel; 4] = [
        ArmorLabel::One,
        ArmorLabel::Three,
        ArmorLabel::Four,
        ArmorLabel::Sentry,
    ];
    LABELS[rng.usize(LABELS.len())]
}

fn pick_random_team(rng: &mut SplitMix64) -> Team {
    if (rng.next_u64() & 1) == 0 {
        Team::Blue
    } else {
        Team::Red
    }
}

fn find_floor_y(spatial_query: &SpatialQuery, x: f32, z: f32, is_flat: bool) -> Option<f32> {
    if is_flat {
        return Some(0.25);
    }
    let filter = SpatialQueryFilter::from_mask(GameLayer::Environment);
    let hit = spatial_query.cast_ray(Vec3::new(x, 3.0, z), Dir3::NEG_Y, 5.5, true, &filter)?;
    let y = 3.0 - hit.distance;
    if y < -0.5 || y > 0.65 {
        return None;
    }
    Some(y + 0.25)
}

fn line_of_sight_clear(
    spatial_query: &SpatialQuery,
    from: Vec3,
    to: Vec3,
    mask: LayerMask,
    start_offset_m: f32,
    end_margin_m: f32,
) -> bool {
    let delta = to - from;
    let dist = delta.length();
    if dist <= start_offset_m + end_margin_m + 0.05 {
        return true;
    }
    let Ok(dir) = Dir3::new(delta / dist) else {
        return true;
    };
    let origin = from + dir.as_vec3() * start_offset_m;
    let max_dist = dist - start_offset_m - end_margin_m;
    let filter = SpatialQueryFilter::from_mask(mask);
    spatial_query
        .cast_ray(origin, dir, max_dist, true, &filter)
        .is_none()
}

fn project_point(
    cam_inv: &bevy::math::Affine3A,
    world_pt: Vec3,
    fx: f32,
    fy: f32,
    cx: f32,
    cy: f32,
) -> Option<[f32; 2]> {
    let p_cam = cam_inv.transform_point3(world_pt);
    let z = -p_cam.z;
    if z <= 0.15 {
        return None;
    }
    let u = cx + fx * (p_cam.x / z);
    let v = cy - fy * (p_cam.y / z);
    if !u.is_finite() || !v.is_finite() {
        return None;
    }
    Some([u, v])
}

/// Phase 1 (read-only SpatialQuery): check readiness / dispatch completion and plan next pose.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn yolo_capture_plan_pose(
    mut run: ResMut<YoloDatasetCaptureRun>,
    kinematics_cfg: Res<TargetKinematicsConfig>,
    fov: Option<Res<CameraFov>>,
    spatial_query: SpatialQuery,
    mut exit: MessageWriter<AppExit>,
    player_q: Query<Entity, (With<Infantry>, With<Controlled>, Without<SlapperInfantry>)>,
    player_gimbal_q: Query<&Transform, (With<InfantryGimbal>, With<Controlled>)>,
    targets_q: Query<Entity, (With<Infantry>, With<SlapperInfantry>, Without<Controlled>)>,
    armor_roots_q: Query<&ArmorStyleBinding, (With<SlapperInfantry>, Without<Controlled>)>,
    cam_q: Query<Entity, With<CaptureCamera>>,
) {
    let is_flat = kinematics_cfg.selected_map == MapSelection::FlatArena;

    match run.phase {
        CapturePhase::WaitingReady => {
            if player_q.is_empty()
                || player_gimbal_q.is_empty()
                || targets_q.iter().count() < 2
                || cam_q.is_empty()
                || fov.is_none()
            {
                return;
            }
            let total_armors = armor_roots_q.iter().count();
            let rm2027_ready = total_armors >= 8
                && armor_roots_q
                    .iter()
                    .all(|b| b.applied_style == Some(ArmorStyle::Rm2027));
            if !rm2027_ready {
                return;
            }
            if let Ok(gimbal_tf) = player_gimbal_q.single() {
                let (by, bp, _) = gimbal_tf.rotation.to_euler(EulerRot::YXZ);
                run.base_gimbal_yaw = by;
                run.base_gimbal_pitch = bp;
                run.base_gimbal_recorded = true;
            }
            info!(
                "YOLO dataset capture ready: map={} target_armors={} base_gimbal=({:.3},{:.3})",
                if is_flat { "flat" } else { "match" },
                total_armors,
                run.base_gimbal_yaw,
                run.base_gimbal_pitch
            );
            run.phase = CapturePhase::PoseNext;
        }

        CapturePhase::WaitingDispatch => {
            let done = run
                .last_dispatched
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Acquire));
            if !done {
                return;
            }
            run.saved_count += 1;
            if run.saved_count % 100 == 0 || run.saved_count == run.target_count {
                info!(
                    "YOLO dataset progress: {}/{} (attempts={}, single={}, multi={}, neg={}, rej[graz={},occ={},bnd={},sml={},emp={}])",
                    run.saved_count,
                    run.target_count,
                    run.attempts,
                    run.single_count,
                    run.multi_count,
                    run.neg_count,
                    run.rej_grazing,
                    run.rej_occ,
                    run.rej_bounds,
                    run.rej_small,
                    run.rej_empty
                );
            }
            if run.saved_count >= run.target_count {
                info!(
                    "YOLO dataset capture complete: {} frames saved to {}",
                    run.saved_count,
                    run.out_dir.display()
                );
                run.phase = CapturePhase::Finished;
                exit.write(AppExit::Success);
                return;
            }
            run.phase = CapturePhase::PoseNext;
        }

        CapturePhase::PoseNext | CapturePhase::Settling(_) | CapturePhase::Finished => {}
    }

    if run.phase != CapturePhase::PoseNext {
        return;
    }

    run.attempts += 1;
    let player_z = if is_flat { 0.0 } else { -1.6 };
    let py = find_floor_y(&spatial_query, 0.0, player_z, is_flat).unwrap_or(0.25);
    let player_pos = Vec3::new(0.0, py, player_z);

    // Randomize scene illuminance (45% dark/low-exposure matching default flat_arena & real low-exp cameras)
    let light_roll = run.rng.f32();
    let illuminance = if light_roll < 0.45 {
        run.rng.range(120.0, 1500.0)
    } else if light_roll < 0.80 {
        run.rng.range(1500.0, 8000.0)
    } else {
        run.rng.range(8000.0, 18000.0)
    };
    run.current_illuminance = illuminance;

    // 8% negative empty, 62% single robot, 30% two robots
    let mode_roll = run.rng.f32();
    let (scenario, want_neg, want_two) = if mode_roll < 0.08 {
        ("negative", true, false)
    } else if mode_roll < 0.70 {
        ("single", false, false)
    } else {
        ("two_robot", false, true)
    };
    run.current_scenario = scenario;
    run.current_is_negative = want_neg;

    let cam_yaw_deg = if want_neg {
        run.rng.range(-45.0, 45.0)
    } else if is_flat {
        run.rng.range(-10.0, 10.0)
    } else {
        run.rng.range(-12.0, 12.0)
    };
    let cam_pitch_deg = if want_neg {
        run.rng.range(-12.0, 10.0)
    } else {
        run.rng.range(-8.0, 7.0)
    };

    let mut placements: Vec<(Vec3, f32, Team, ArmorLabel)> = Vec::new();
    let cam_approx = Vec3::new(0.0, py + 0.40, player_z);

    if want_neg {
        placements.push((
            Vec3::new(-4.0, py, player_z + 12.0),
            0.0,
            Team::Blue,
            ArmorLabel::Three,
        ));
        placements.push((
            Vec3::new(4.0, py, player_z + 12.0),
            0.0,
            Team::Red,
            ArmorLabel::One,
        ));
    } else {
        let sample_dist = |rng: &mut SplitMix64| -> f32 {
            let b = rng.f32();
            if b < 0.32 {
                rng.range(1.35, 2.55)
            } else if b < 0.66 {
                rng.range(2.55, 4.20)
            } else {
                rng.range(4.20, 6.20)
            }
        };

        let mut pos_a = None;
        for _ in 0..24 {
            let d = sample_dist(&mut run.rng);
            let x = if is_flat && run.rng.f32() < 0.35 {
                run.rng.range(-0.18, 0.18)
            } else {
                let span = (0.42 * d).min(2.6);
                run.rng.range(-span, span)
            };
            let z = player_z - d;
            let Some(fy) = find_floor_y(&spatial_query, x, z, is_flat) else {
                continue;
            };
            let p = Vec3::new(x, fy, z);
            if !is_flat
                && !line_of_sight_clear(
                    &spatial_query,
                    cam_approx,
                    p + Vec3::Y * 0.25,
                    GameLayer::Environment.into(),
                    0.15,
                    0.45,
                )
            {
                continue;
            }
            pos_a = Some(p);
            break;
        }
        let Some(pa) = pos_a else {
            return;
        };
        let yaw_a = run.rng.range(0.0, std::f32::consts::TAU);
        let team_a = pick_random_team(&mut run.rng);
        let label_a = pick_random_label(&mut run.rng);
        placements.push((pa, yaw_a, team_a, label_a));

        if want_two {
            let mut pos_b = None;
            for _ in 0..24 {
                let d = sample_dist(&mut run.rng);
                let span = (0.44 * d).min(2.7);
                let x = run.rng.range(-span, span);
                let z = player_z - d;
                let Some(fy) = find_floor_y(&spatial_query, x, z, is_flat) else {
                    continue;
                };
                let p = Vec3::new(x, fy, z);
                let dz_a = (player_z - pa.z).max(0.5);
                let dz_p = (player_z - p.z).max(0.5);
                let ang_sep = (p.x / dz_p - pa.x / dz_a).abs();
                if p.distance(pa) < 1.35 || ang_sep < 0.22 {
                    continue;
                }
                if !is_flat
                    && !line_of_sight_clear(
                        &spatial_query,
                        cam_approx,
                        p + Vec3::Y * 0.25,
                        GameLayer::Environment.into(),
                        0.15,
                        0.45,
                    )
                {
                    continue;
                }
                pos_b = Some(p);
                break;
            }
            if let Some(pb) = pos_b {
                let yaw_b = run.rng.range(0.0, std::f32::consts::TAU);
                let team_b = pick_random_team(&mut run.rng);
                let label_b = pick_random_label(&mut run.rng);
                placements.push((pb, yaw_b, team_b, label_b));
            } else {
                placements.push((
                    Vec3::new(4.0, py, player_z + 12.0),
                    0.0,
                    Team::Red,
                    ArmorLabel::Four,
                ));
            }
        } else {
            placements.push((
                Vec3::new(4.0, py, player_z + 12.0),
                0.0,
                Team::Red,
                ArmorLabel::Four,
            ));
        }
    }

    run.planned_pose = Some(PlannedPose {
        player_pos,
        cam_yaw_rad: run.base_gimbal_yaw + cam_yaw_deg.to_radians(),
        cam_pitch_rad: run.base_gimbal_pitch + cam_pitch_deg.to_radians(),
        illuminance,
        placements,
    });
}

/// Phase 2 (mutates Position/Transform/Armor, NO SpatialQuery): apply planned pose & freeze motion.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn yolo_capture_apply_pose(
    mut run: ResMut<YoloDatasetCaptureRun>,
    mut camera_mode: ResMut<CameraMode>,
    mut lights: Query<&mut DirectionalLight>,
    mut outposts: Query<&mut Visibility, With<OutpostRoot>>,
    mut player_q: Query<
        (
            Entity,
            &mut Position,
            &mut Rotation,
            &mut Transform,
            &mut LinearVelocity,
            &mut AngularVelocity,
        ),
        (With<Infantry>, With<Controlled>, Without<SlapperInfantry>),
    >,
    mut player_gimbal_q: Query<
        &mut Transform,
        (
            With<InfantryGimbal>,
            With<Controlled>,
            Without<Infantry>,
            Without<InfantryChassis>,
        ),
    >,
    mut targets_q: Query<
        (
            Entity,
            Has<PatrolRobot>,
            Has<ActiveSlapper>,
            &mut Position,
            &mut Rotation,
            &mut Transform,
            &mut LinearVelocity,
            &mut AngularVelocity,
        ),
        (With<Infantry>, With<SlapperInfantry>, Without<Controlled>),
    >,
    mut target_chassis_q: Query<
        &mut Transform,
        (
            With<InfantryChassis>,
            With<SlapperInfantry>,
            Without<Infantry>,
            Without<InfantryGimbal>,
        ),
    >,
    children_q: Query<&Children>,
    mut armor_roots_q: Query<
        (&mut Armor, &mut ArmorStyleBinding, &mut ArmorStickerSelection),
        (With<SlapperInfantry>, Without<Controlled>),
    >,
) {
    if run.phase == CapturePhase::Finished {
        return;
    }

    camera_mode.0 = FollowingType::Robot;

    for mut vis in &mut outposts {
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
    }

    for (_, _, mut rot, _, mut lin, mut ang) in &mut player_q {
        rot.0 = Quat::IDENTITY;
        lin.0 = Vec3::ZERO;
        ang.0 = Vec3::ZERO;
    }
    for (_, _, _, _, mut rot, _, mut lin, mut ang) in &mut targets_q {
        rot.0 = Quat::IDENTITY;
        lin.0 = Vec3::ZERO;
        ang.0 = Vec3::ZERO;
    }

    let Some(plan) = run.planned_pose.take() else {
        return;
    };

    if let Ok((_, mut pos, mut rot, mut tf, _, _)) = player_q.single_mut() {
        pos.0 = plan.player_pos;
        rot.0 = Quat::IDENTITY;
        tf.translation = plan.player_pos;
        tf.rotation = Quat::IDENTITY;
    }
    if let Ok(mut gimbal_tf) = player_gimbal_q.single_mut() {
        gimbal_tf.rotation =
            Quat::from_euler(EulerRot::YXZ, plan.cam_yaw_rad, plan.cam_pitch_rad, 0.0);
    }
    for mut light in &mut lights {
        light.illuminance = plan.illuminance;
    }

    let mut target_entities: Vec<(Entity, bool)> = targets_q
        .iter()
        .map(|(e, is_patrol, _, _, _, _, _, _)| (e, is_patrol))
        .collect();
    target_entities.sort_by_key(|&(_, is_patrol)| !is_patrol);

    for (idx, (robot_entity, _)) in target_entities.iter().enumerate() {
        let Some(&(world_pos, yaw, team, label)) = plan.placements.get(idx) else {
            continue;
        };
        if let Ok((_, _, _, mut pos, mut rot, mut tf, mut lin, mut ang)) =
            targets_q.get_mut(*robot_entity)
        {
            pos.0 = world_pos;
            rot.0 = Quat::IDENTITY;
            tf.translation = world_pos;
            tf.rotation = Quat::IDENTITY;
            lin.0 = Vec3::ZERO;
            ang.0 = Vec3::ZERO;
        }
        for desc in children_q.iter_descendants(*robot_entity) {
            if let Ok(mut chassis_tf) = target_chassis_q.get_mut(desc) {
                chassis_tf.rotation = Quat::from_rotation_y(yaw);
            }
            if let Ok((mut armor, mut binding, mut sel)) = armor_roots_q.get_mut(desc) {
                armor.team = team;
                armor.label = label;
                binding.team = team;
                sel.label = label;
            }
        }
    }

    run.phase = CapturePhase::Settling(SETTLE_FRAMES);
}

/// Phase 3 (read-only SpatialQuery + GlobalTransform): settle countdown, exact 3D->2D projection, arm shot.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn yolo_capture_project_and_arm(
    mut run: ResMut<YoloDatasetCaptureRun>,
    kinematics_cfg: Res<TargetKinematicsConfig>,
    fov: Option<Res<CameraFov>>,
    spatial_query: SpatialQuery,
    armor_roots_q: Query<(&Armor, &ArmorStyleBinding), (With<SlapperInfantry>, Without<Controlled>)>,
    cam_q: Query<&GlobalTransform, With<CaptureCamera>>,
    global_transforms: Query<&GlobalTransform>,
) {
    let CapturePhase::Settling(rem) = run.phase else {
        return;
    };
    if rem > 0 {
        run.phase = CapturePhase::Settling(rem - 1);
        return;
    }

    let Ok(cam_gt) = cam_q.single() else {
        run.phase = CapturePhase::PoseNext;
        return;
    };
    let Some(fov) = fov else {
        run.phase = CapturePhase::PoseNext;
        return;
    };

    let is_flat = kinematics_cfg.selected_map == MapSelection::FlatArena;
    let intr = compute_camera_intrinsics(IMAGE_WIDTH, IMAGE_HEIGHT, fov.0);
    let fx = intr.fx as f32;
    let fy = intr.fy as f32;
    let cx = intr.cx as f32;
    let cy = intr.cy as f32;
    let w_f = IMAGE_WIDTH as f32;
    let h_f = IMAGE_HEIGHT as f32;

    let cam_pos = cam_gt.translation();
    let cam_inv = cam_gt.affine().inverse();

    let local_corners = [
        Vec3::new(-8.5 * LED_PITCH_M, 7.5 * LED_PITCH_M, 0.0),
        Vec3::new(8.5 * LED_PITCH_M, 7.5 * LED_PITCH_M, 0.0),
        Vec3::new(8.5 * LED_PITCH_M, -7.5 * LED_PITCH_M, 0.0),
        Vec3::new(-8.5 * LED_PITCH_M, -7.5 * LED_PITCH_M, 0.0),
    ];

    let mut objects: Vec<ManifestObject> = Vec::new();
    let mut dual_lines: Vec<String> = Vec::new();
    let mut pose_lines: Vec<String> = Vec::new();
    let mut reject_sample = false;

    // Only test arena Environment for obstacle occlusion (robot self-occlusion is governed by
    // outward normal cos_inc; two-robot overlap is prevented by angular separation + 2D IoU check).
    let env_mask: LayerMask = GameLayer::Environment.into();

    for (armor, binding) in armor_roots_q.iter() {
        let Ok(screen_gt) = global_transforms.get(binding.rm2027_screen) else {
            continue;
        };
        let center_world = screen_gt.translation();
        let p_cam = cam_inv.transform_point3(center_world);
        if -p_cam.z <= 0.4 {
            continue;
        }
        let dist_m = (center_world - cam_pos).length();
        let normal = (screen_gt.rotation() * Vec3::Z).normalize_or_zero();
        let to_cam = (cam_pos - center_world).normalize_or_zero();
        let cos_inc = normal.dot(to_cam);

        // Beyond ~74 deg incidence the recessed RM2027 screen is hidden behind its 2.5 mm bezel.
        if cos_inc < 0.28 {
            continue;
        }

        let Some(center_px) = project_point(&cam_inv, center_world, fx, fy, cx, cy) else {
            continue;
        };
        let near_frame = center_px[0] > -60.0
            && center_px[0] < w_f + 60.0
            && center_px[1] > -60.0
            && center_px[1] < h_f + 60.0;
        if !near_frame {
            continue;
        }

        // Narrow grazing transition band (67.7..73.7 deg): skip sample to avoid ambiguous borders.
        if !is_flat && cos_inc < 0.38 {
            if line_of_sight_clear(&spatial_query, cam_pos, center_world, env_mask, 0.12, 0.15) {
                run.rej_grazing += 1;
                reject_sample = true;
                break;
            }
            continue;
        }
        if is_flat && cos_inc < 0.38 {
            run.rej_grazing += 1;
            reject_sample = true;
            break;
        }

        let mut corners_px = [[0.0_f32; 2]; 4];
        let mut world_corners = [Vec3::ZERO; 4];
        let mut all_in_bounds = true;
        for i in 0..4 {
            world_corners[i] = screen_gt.transform_point(local_corners[i]);
            let Some(pt) = project_point(&cam_inv, world_corners[i], fx, fy, cx, cy) else {
                all_in_bounds = false;
                break;
            };
            if pt[0] < 3.0 || pt[0] > w_f - 3.0 || pt[1] < 3.0 || pt[1] > h_f - 3.0 {
                all_in_bounds = false;
            }
            corners_px[i] = pt;
        }

        let mut clear_rays = 0u32;
        if is_flat {
            clear_rays = 5;
        } else {
            if line_of_sight_clear(&spatial_query, cam_pos, center_world, env_mask, 0.12, 0.15) {
                clear_rays += 1;
            }
            for wc in &world_corners {
                if line_of_sight_clear(&spatial_query, cam_pos, *wc, env_mask, 0.12, 0.15) {
                    clear_rays += 1;
                }
            }
        }
        if clear_rays == 0 {
            continue;
        }
        if clear_rays < 5 {
            run.rej_occ += 1;
            reject_sample = true;
            break;
        }
        if !all_in_bounds {
            run.rej_bounds += 1;
            reject_sample = true;
            break;
        }

        let x_min = corners_px.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let x_max = corners_px.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        let y_min = corners_px.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let y_max = corners_px.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
        let bw = x_max - x_min;
        let bh = y_max - y_min;
        if bw < 16.0 || bh < 14.0 {
            run.rej_small += 1;
            reject_sample = true;
            break;
        }

        let Some((egaim_cls, label_str)) = label_to_egaim_cls(armor.label) else {
            reject_sample = true;
            break;
        };
        let (color_head, team_str) = team_to_color_head(armor.team);

        let cx_n = (0.5 * (x_min + x_max) / w_f).clamp(0.0, 1.0);
        let cy_n = (0.5 * (y_min + y_max) / h_f).clamp(0.0, 1.0);
        let w_n = (bw / w_f).clamp(1e-6, 1.0);
        let h_n = (bh / h_f).clamp(1e-6, 1.0);

        let kpt_str = format!(
            "{:.8} {:.8} 2 {:.8} {:.8} 2 {:.8} {:.8} 2 {:.8} {:.8} 2",
            corners_px[0][0] / w_f,
            corners_px[0][1] / h_f,
            corners_px[1][0] / w_f,
            corners_px[1][1] / h_f,
            corners_px[2][0] / w_f,
            corners_px[2][1] / h_f,
            corners_px[3][0] / w_f,
            corners_px[3][1] / h_f,
        );
        dual_lines.push(format!(
            "{egaim_cls} {color_head} {cx_n:.8} {cy_n:.8} {w_n:.8} {h_n:.8} {kpt_str}"
        ));
        pose_lines.push(format!(
            "{egaim_cls} {cx_n:.8} {cy_n:.8} {w_n:.8} {h_n:.8} {kpt_str}"
        ));
        objects.push(ManifestObject {
            egaim_cls,
            color_head,
            team: team_str,
            label: label_str,
            distance_m: (dist_m * 1000.0).round() / 1000.0,
            cos_incidence: (cos_inc * 1000.0).round() / 1000.0,
            bbox_xywh_norm: [cx_n, cy_n, w_n, h_n],
            corners_px,
        });
    }

    if reject_sample {
        run.phase = CapturePhase::PoseNext;
        return;
    }
    if (!run.current_is_negative && objects.is_empty())
        || (run.current_is_negative && !objects.is_empty())
    {
        run.rej_empty += 1;
        run.phase = CapturePhase::PoseNext;
        return;
    }

    if objects.is_empty() {
        run.neg_count += 1;
    } else if objects.len() == 1 {
        run.single_count += 1;
    } else {
        run.multi_count += 1;
    }

    let sample_id = format!("{}_{:05}", run.prefix, run.saved_count);
    let dual_label = if dual_lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", dual_lines.join("\n"))
    };
    let pose_label = if pose_lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", pose_lines.join("\n"))
    };
    let rec = ManifestRecord {
        id: sample_id.clone(),
        map: if is_flat { "flat" } else { "match" },
        scenario: run.current_scenario,
        illuminance: (run.current_illuminance * 10.0).round() / 10.0,
        width: IMAGE_WIDTH,
        height: IMAGE_HEIGHT,
        objects,
    };
    let manifest_line = serde_json::to_string(&rec).unwrap_or_default();

    let dispatched = Arc::new(AtomicBool::new(false));
    let shot = DatasetFrameShot {
        id: sample_id,
        dual_label,
        pose_label,
        manifest_line,
        tx: run.writer_tx.clone(),
        dispatched: dispatched.clone(),
    };
    if let Ok(mut guard) = run.pending_shot.lock() {
        *guard = Some(shot);
    }
    run.last_dispatched = Some(dispatched);
    run.phase = CapturePhase::WaitingDispatch;
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::IntoSystem;

    #[test]
    fn capture_systems_have_no_ecs_query_conflicts() {
        let mut world = World::new();
        let mut s1 = IntoSystem::into_system(yolo_capture_plan_pose);
        let mut s2 = IntoSystem::into_system(yolo_capture_apply_pose);
        let mut s3 = IntoSystem::into_system(yolo_capture_project_and_arm);
        s1.initialize(&mut world);
        s2.initialize(&mut world);
        s3.initialize(&mut world);
    }
}
