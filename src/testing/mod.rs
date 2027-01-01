mod baseline_motion;
mod domain_motion;
#[cfg(feature = "talos")]
pub(crate) mod baseline_recording;
#[cfg(feature = "talos")]
pub(crate) mod yolo_dataset_capture;
pub mod benchmark;
pub mod cli;
pub mod flat_arena;
pub mod kinematics;
pub mod own_patrol;
pub mod ui;
#[cfg(feature = "talos")]
mod visualization;
#[cfg(feature = "talos")]
mod visualization_packet;

use bevy::prelude::*;

pub use cli::SimulatorCli;
pub use flat_arena::FlatArenaPlugin;

#[derive(Resource)]
pub(crate) struct BaselineMode;

pub(crate) fn baseline_inactive(
    mode: Option<Res<BaselineMode>>,
    #[cfg(feature = "talos")] dataset_mode: Option<Res<yolo_dataset_capture::YoloDatasetCaptureMode>>,
) -> bool {
    #[cfg(feature = "talos")]
    if dataset_mode.is_some() {
        return false;
    }
    mode.is_none()
}

#[derive(Default)]
pub struct TestingPlugin {
    pub cli: SimulatorCli,
}

impl TestingPlugin {
    pub fn from_cli(cli: SimulatorCli) -> Self {
        Self { cli }
    }
}

impl Plugin for TestingPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "talos")]
        app.add_plugins(visualization::VisualizationPlugin);
        #[cfg(feature = "talos")]
        if let Some(run) = baseline_recording::BaselineRun::from_cli(&self.cli) {
            app.insert_resource(BaselineMode);
            baseline_recording::install(app, run);
        }
        #[cfg(feature = "talos")]
        if let Some(run) = yolo_dataset_capture::YoloDatasetCaptureRun::from_cli(&self.cli) {
            app.insert_resource(yolo_dataset_capture::YoloDatasetCaptureMode);
            yolo_dataset_capture::install(app, run);
        }
        let (config, ui_state, benchmark) = self.cli.build_testing_resources();
        let mut own_patrol = own_patrol::OwnPatrol::default();
        if let Some(speed) = self.cli.own_patrol_speed {
            own_patrol.speed_mps = speed;
        }
        if let Some(span) = self.cli.own_patrol_span {
            own_patrol.span_m = span;
        }
        if let Some(accel) = self.cli.own_patrol_accel {
            own_patrol.accel_override_mps2 = Some(accel);
        }
        if self.cli.own_patrol_random {
            own_patrol.random_turnaround = true;
            own_patrol.seed = self.cli.own_patrol_seed;
        }
        if self.cli.own_patrol
            || self.cli.own_patrol_speed.is_some()
            || self.cli.own_patrol_span.is_some()
            || self.cli.own_patrol_accel.is_some()
            || self.cli.own_patrol_random
        {
            own_patrol.toggle();
        }
        app.insert_resource(config)
            .insert_resource(own_patrol)
            .insert_resource(benchmark)
            .insert_resource(ui_state)
            .add_plugins(FlatArenaPlugin)
            .add_systems(Startup, ui::setup_testing_ui.run_if(baseline_inactive))
            .add_observer(ui::on_ui_button_click)
            .add_observer(ui::on_ui_pointer_over)
            .add_observer(ui::on_ui_pointer_out)
            .add_observer(benchmark::on_projectile_flight_end)
            .add_systems(
                FixedUpdate,
                (
                    flat_arena::sync_arena_state,
                    ApplyDeferred,
                    kinematics::probe_arena_floor_heights.run_if(baseline_inactive),
                    kinematics::apply_target_kinematics.run_if(baseline_inactive),
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    benchmark::update_benchmark_system,
                    ui::toggle_ui_keyboard_system,
                    ui::update_ui_visuals,
                )
                    .chain(),
            );
    }
}
