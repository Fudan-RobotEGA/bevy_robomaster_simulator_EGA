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
        let (config, ui_state, benchmark) = self.cli.build_testing_resources();
        app.insert_resource(config)
            .init_resource::<own_patrol::OwnPatrol>()
            .insert_resource(benchmark)
            .insert_resource(ui_state)
            .add_plugins(FlatArenaPlugin)
            .add_systems(Startup, ui::setup_testing_ui)
            .add_observer(ui::on_ui_button_click)
            .add_observer(ui::on_ui_pointer_over)
            .add_observer(ui::on_ui_pointer_out)
            .add_systems(
                FixedUpdate,
                (
                    flat_arena::sync_arena_state,
                    ApplyDeferred,
                    kinematics::probe_arena_floor_heights,
                    kinematics::apply_target_kinematics,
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
