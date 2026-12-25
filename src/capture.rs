pub mod depth;
pub mod driver;
pub mod view_copy;

use bevy::anti_alias::fxaa::Fxaa;
use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::view::Tonemapping;

use crate::config::SimulationConfig;
use bevy_metalfx::{MetalFxTemporalUpscaling, UpscaleFactor};

pub use driver::CaptureBundle;

#[derive(Component)]
pub struct CaptureSource;

#[derive(Component)]
pub struct CaptureCamera;

#[derive(Resource, Deref, Clone)]
pub struct ImageHandle(pub Handle<Image>);

#[derive(Resource, Clone, Copy)]
pub struct CameraFov(pub f32);

pub const CAPTURE_CAMERA_ORDER: isize = -100;

pub fn setup_capture_camera(world: &mut World) {
    let capture_camera_exists = {
        let mut query = world.query_filtered::<Entity, With<CaptureCamera>>();
        query.iter(world).next().is_some()
    };
    if capture_camera_exists {
        return;
    }

    let render_target_handle = world.resource::<ImageHandle>().0.clone();
    let fov = world.resource::<CameraFov>().0;
    let metalfx = world
        .get_resource::<SimulationConfig>()
        .filter(|config| cfg!(target_os = "macos") && config.render.metalfx_temporal)
        .map(|config| MetalFxTemporalUpscaling {
            factor: UpscaleFactor::clamped(config.render.metalfx_scale),
            frame_generation: config.render.metalfx_frame_generation,
        });

    let (capture_msaa, capture_fxaa, capture_samples) = world
        .get_resource::<SimulationConfig>()
        .map(|c| (c.render.capture_msaa, c.render.capture_fxaa, c.render.capture_msaa_samples))
        .unwrap_or((false, false, 4));
    let mut capture_camera = world.spawn((
        Camera3d::default(),
        Tonemapping::Linear,
        RenderTarget::Image(render_target_handle.into()),
        Camera {
            order: CAPTURE_CAMERA_ORDER,
            // clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        Projection::Perspective(PerspectiveProjection {
            fov,
            near: 0.1,
            far: 10000.0,
            ..default()
        }),
        if capture_msaa { match capture_samples { 2 => Msaa::Sample2, 8 => Msaa::Sample8, _ => Msaa::Sample4 } } else { Msaa::Off },
        CaptureCamera,
    ));
    if capture_fxaa {
        capture_camera.insert(Fxaa::default());
    }
    if cfg!(target_os = "macos") && metalfx.is_some() {
        capture_camera.insert(bevy::core_pipeline::prepass::DepthPrepass);
    }
    if let Some(metalfx) = metalfx {
        capture_camera.insert(metalfx);
    }
}

#[derive(Component)]
pub struct PreviewCamera;

#[derive(Component)]
pub struct PreviewImageNode;

#[derive(Default)]
pub(crate) struct PreviewFrameLimiter {
    next_frame_at: f64,
    next_report_at: f64,
    report_started_at: Option<f64>,
    requested_frames: u64,
}

pub(crate) fn limit_preview_frame_rate(
    time: Res<Time>,
    config: Res<SimulationConfig>,
    mut cameras: Query<&mut Camera, With<PreviewCamera>>,
    mut limiter: Local<PreviewFrameLimiter>,
) {
    let Ok(mut camera) = cameras.single_mut() else {
        return;
    };

    let max_fps = config.preview.max_fps;
    let is_limited = max_fps.is_finite() && max_fps > 0.0;
    let now = time.elapsed_secs_f64();
    if is_limited {
        let interval = 1.0f64 / max_fps.max(1.0) as f64;
        if now >= limiter.next_frame_at {
            camera.is_active = true;
            let missed_intervals = ((now - limiter.next_frame_at) / interval).floor() + 1.0;
            limiter.next_frame_at += missed_intervals * interval;
        } else {
            camera.is_active = false;
        }
    } else {
        camera.is_active = true;
        limiter.next_frame_at = 0.0;
    }

    if camera.is_active {
        limiter.requested_frames += 1;
    }
    if std::env::var_os("DAEDALUS_PREVIEW_METRICS").is_some_and(|value| value == "1")
        && now >= limiter.next_report_at
    {
        if let Some(report_started_at) = limiter.report_started_at {
            let elapsed = (now - report_started_at).max(f64::EPSILON);
            info!(
                target: "preview_performance",
                requested_fps = limiter.requested_frames as f64 / elapsed,
                target_fps = if is_limited { max_fps } else { 0.0 },
                mode = if is_limited { "limited" } else { "uncapped" },
                "Preview refresh requests"
            );
        }
        limiter.requested_frames = 0;
        limiter.report_started_at = Some(now);
        limiter.next_report_at = now + 1.0;
    }
}

pub fn setup_preview_window(world: &mut World) {
    if std::env::var("DAEDALUS_HEADLESS").is_ok_and(|v| v == "1") {
        return;
    }
    let preview_enabled = world
        .resource::<crate::config::SimulationConfig>()
        .preview
        .enabled;
    if !preview_enabled {
        return;
    }

    let render_target_handle = world.resource::<ImageHandle>().0.clone();
    let preview_camera_exists = {
        let mut query = world.query_filtered::<Entity, With<PreviewCamera>>();
        query.iter(world).next().is_some()
    };
    if !preview_camera_exists {
        world.spawn((
            Camera2d::default(),
            Camera {
                order: 1,
                ..default()
            },
            PreviewCamera,
        ));
    }

    let preview_node_exists = {
        let mut query = world.query_filtered::<Entity, With<PreviewImageNode>>();
        query.iter(world).next().is_some()
    };
    if !preview_node_exists {
        world.spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            // Render as a background; help text UI remains on top.
            GlobalZIndex(-1),
            ImageNode::new(render_target_handle),
            PreviewImageNode,
        ));
    }
}

pub fn copy_transform(target: &Transform, our: &mut Transform) {
    our.translation = target.translation;
    our.scale = target.scale;
    our.rotation = target.rotation;
}

pub fn sync_capture_camera(
    target: Single<&Transform, (With<CaptureSource>, Without<CaptureCamera>)>,
    mut our: Single<&mut Transform, (With<CaptureCamera>, Without<CaptureSource>)>,
) {
    copy_transform(&target, &mut our);
}

#[derive(Clone, Copy, Debug)]
pub struct CameraIntrinsics {
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    pub width: u32,
    pub height: u32,
}

pub fn compute_camera_intrinsics(width: u32, height: u32, fov_y: f32) -> CameraIntrinsics {
    let fov_y = fov_y as f64;
    let aspect = width as f64 / height as f64;
    let fov_x = 2.0 * ((fov_y / 2.0).tan() * aspect).atan();

    let fx = width as f64 / (2.0 * (fov_x / 2.0).tan());
    let fy = height as f64 / (2.0 * (fov_y / 2.0).tan());

    let cx = width as f64 / 2.0;
    let cy = height as f64 / 2.0;

    CameraIntrinsics {
        fx,
        fy,
        cx,
        cy,
        width,
        height,
    }
}

pub const IMAGE_WIDTH: u32 = 1440;
pub const IMAGE_HEIGHT: u32 = 1080;
