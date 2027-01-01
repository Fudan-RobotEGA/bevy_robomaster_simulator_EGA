use bevy::picking::events::{PointerClick, PointerOut, PointerOver};
use bevy::picking::prelude::{Pickable, PointerButton};
use bevy::prelude::*;
use bevy::text::FontSize;

use crate::statistic::ProjectileStatistics;
use crate::systems::patrol::{PatrolLabel, PatrolState};
use crate::testing::benchmark::BenchmarkState;
use crate::testing::kinematics::{
    MapSelection, RotationMode, TargetKinematicsConfig, TranslationMode,
};
use crate::testing::own_patrol::OwnPatrol;

#[derive(Resource)]
pub struct TestingUiState {
    pub drawer_open: bool,
}

impl Default for TestingUiState {
    fn default() -> Self {
        Self { drawer_open: true }
    }
}

#[derive(Component)]
pub struct DrawerRoot;

#[derive(Component)]
pub struct CollapsedPill;

#[derive(Component, Clone, Copy, Debug)]
pub struct ButtonBaseColor(pub Color);

#[derive(Component, Default)]
pub struct ButtonHovered(pub bool);

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub enum UiAction {
    ToggleDrawer,
    SelectMap(MapSelection),
    SetDistance(f32),
    // Presets
    Preset5mSpin,
    Preset5mSwing,
    Preset5mLinear,
    Preset5mComposite,
    PresetReset,
    // Modes
    SetTranslation(TranslationMode),
    PatrolSpeedDelta(f32),
    ToggleOwnPatrol,
    OwnPatrolSpeedDelta(f32),
    OwnPatrolSpanDelta(f32),
    SetRotation(RotationMode),
    SpeedDelta(f32),
    ToggleDirection,
    // Variable speed & swing tuning
    HarmonicAmpDelta(f32),
    HarmonicPeriodDelta(f32),
    ToggleHarmonicReverse,
    HarmonicReverseIntervalDelta(f32),
    WobbleAngleDelta(f32),
    WobblePeriodDelta(f32),
    // Benchmark
    StartBenchmark(f32),
    ResetBenchmark,
}

#[derive(Component)]
pub struct DistanceText;

#[derive(Component)]
pub struct SpeedText;

#[derive(Component)]
pub struct PatrolSpeedText;

#[derive(Component)]
pub enum OwnPatrolText {
    Speed,
    Span,
}

#[derive(Component)]
pub struct HarmonicAmpText;

#[derive(Component)]
pub struct HarmonicPeriodText;

#[derive(Component)]
pub struct HarmonicRevText;

#[derive(Component)]
pub struct WobbleAngleText;

#[derive(Component)]
pub struct WobblePeriodText;

#[derive(Component)]
pub struct BenchmarkStatusText;

#[derive(Component)]
pub struct BenchmarkSessionText;

#[derive(Component)]
pub struct BenchmarkLifetimeText;

pub fn toggle_ui_keyboard_system(
    input: Res<ButtonInput<KeyCode>>,
    mut ui_state: ResMut<TestingUiState>,
) {
    if input.just_pressed(KeyCode::Backquote) || input.just_pressed(KeyCode::F1) {
        ui_state.drawer_open = !ui_state.drawer_open;
        info!("Testing console toggled via keyboard: open={}", ui_state.drawer_open);
    }
}

const COLOR_NORMAL: Color = Color::srgb(0.12, 0.17, 0.24);
const COLOR_HOVERED: Color = Color::srgb(0.18, 0.28, 0.40);
const COLOR_ACTIVE: Color = Color::srgb(0.15, 0.42, 0.70);
const COLOR_DANGER: Color = Color::srgb(0.45, 0.15, 0.15);
const COLOR_SECTION: Color = Color::srgb(0.38, 0.72, 1.0);

fn font_spec(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

fn create_btn(action: UiAction, label: &str, bg: Color, width: Option<Val>) -> impl Bundle {
    (
        action,
        ButtonBaseColor(bg),
        ButtonHovered(false),
        Node {
            padding: UiRect::axes(Val::Px(7.0), Val::Px(4.0)),
            margin: UiRect::all(Val::Px(1.5)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(3.0)),
            width: width.unwrap_or(Val::Auto),
            ..default()
        },
        BackgroundColor(bg),
        BorderColor::all(Color::srgba(0.3, 0.5, 0.7, 0.4)),
        Pickable::default(),
        children![(
            Text::new(label),
            font_spec(11.5),
            TextColor(Color::WHITE),
            Pickable::IGNORE,
        )],
    )
}

fn create_section_header(title: &str) -> impl Bundle {
    (
        Node {
            margin: UiRect::top(Val::Px(4.0)),
            ..default()
        },
        children![(
            Text::new(title),
            font_spec(12.5),
            TextColor(COLOR_SECTION),
            Pickable::IGNORE,
        )],
    )
}

pub fn setup_testing_ui(mut commands: Commands) {
    // 1. Collapsed Pill button in top right
    commands.spawn((
        CollapsedPill,
        UiAction::ToggleDrawer,
        ButtonBaseColor(Color::srgb(0.12, 0.25, 0.40)),
        ButtonHovered(false),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(12.0),
            right: Val::Px(12.0),
            padding: UiRect::axes(Val::Px(12.0), Val::Px(7.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(Color::srgb(0.12, 0.25, 0.40)),
        BorderColor::all(Color::srgb(0.3, 0.6, 0.9)),
        GlobalZIndex(50),
        Pickable::default(),
        children![(
            Text::new("Test Console [~]"),
            font_spec(13.0),
            TextColor(Color::WHITE),
            Pickable::IGNORE,
        )],
    ));

    // 2. Right-side Drawer panel
    commands.spawn((
        DrawerRoot,
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(0.0),
            right: Val::Px(0.0),
            bottom: Val::Px(0.0),
            width: Val::Px(350.0),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(Val::Px(10.0)),
            row_gap: Val::Px(3.0),
            border: UiRect::left(Val::Px(2.0)),
            overflow: Overflow::clip_y(),
            ..default()
        },
        BackgroundColor(Color::srgba(0.07, 0.10, 0.15, 0.94)),
        BorderColor::all(Color::srgba(0.2, 0.45, 0.7, 0.6)),
        GlobalZIndex(50),
        children![
            // Header
            (
                Node {
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    margin: UiRect::bottom(Val::Px(2.0)),
                    ..default()
                },
                children![
                    (
                        Text::new("Auto-Aim Test Console"),
                        font_spec(15.0),
                        TextColor(Color::WHITE),
                    ),
                    create_btn(UiAction::ToggleDrawer, "Hide [~]", COLOR_NORMAL, None),
                ]
            ),

            // Section 1: Map Selection
            create_section_header("Map Selection"),
            (
                Node { flex_direction: FlexDirection::Row, flex_wrap: FlexWrap::Wrap, ..default() },
                children![
                    create_btn(UiAction::SelectMap(MapSelection::FlatArena), "Flat Arena", COLOR_NORMAL, Some(Val::Percent(48.0))),
                    create_btn(UiAction::SelectMap(MapSelection::MatchArena), "Match Arena", COLOR_NORMAL, Some(Val::Percent(48.0))),
                ]
            ),

            // Section 2: Target Distance
            create_section_header("Target Distance"),
            (
                Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, ..default() },
                children![
                    create_btn(UiAction::SetDistance(3.0), "3m", COLOR_NORMAL, None),
                    create_btn(UiAction::SetDistance(5.0), "5m (Ref)", COLOR_NORMAL, None),
                    create_btn(UiAction::SetDistance(7.0), "7m", COLOR_NORMAL, None),
                    create_btn(UiAction::SetDistance(10.0), "10m", COLOR_NORMAL, None),
                    (
                        DistanceText,
                        Text::new(" [Cur: 5.0m]"),
                        font_spec(11.5),
                        TextColor(Color::srgb(0.9, 0.8, 0.3)),
                    )
                ]
            ),

            // Section 3: Quick Task Presets
            create_section_header("Quick Test Tasks"),
            (
                Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(1.5), ..default() },
                children![
                    create_btn(UiAction::Preset5mSpin, "> 5m Continuous Spin", COLOR_NORMAL, Some(Val::Percent(100.0))),
                    create_btn(UiAction::Preset5mSwing, "> 5m Sinusoidal Swing", COLOR_NORMAL, Some(Val::Percent(100.0))),
                    create_btn(UiAction::Preset5mLinear, "> 5m Linear Patrol", COLOR_NORMAL, Some(Val::Percent(100.0))),
                    create_btn(UiAction::Preset5mComposite, "> 5m Combined Maneuver", COLOR_NORMAL, Some(Val::Percent(100.0))),
                    create_btn(UiAction::PresetReset, "Reset to 5m Stationary", COLOR_DANGER, Some(Val::Percent(100.0))),
                ]
            ),

            // Section 4: Kinematics Configuration
            create_section_header("Kinematics & Speed Control"),
            (
                Node { flex_direction: FlexDirection::Row, flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, ..default() },
                children![
                    create_btn(UiAction::SetRotation(RotationMode::Off), "Rot: OFF", COLOR_NORMAL, None),
                    create_btn(UiAction::SetRotation(RotationMode::Constant), "Constant", COLOR_NORMAL, None),
                    create_btn(UiAction::SetRotation(RotationMode::Wobble), "Swing", COLOR_NORMAL, None),
                    create_btn(UiAction::SetRotation(RotationMode::Harmonic), "Harmonic", COLOR_NORMAL, None),
                ]
            ),
            (
                Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, ..default() },
                children![
                    create_btn(UiAction::SetTranslation(TranslationMode::Static), "Move: Static", COLOR_NORMAL, None),
                    create_btn(UiAction::SetTranslation(TranslationMode::Patrol), "Patrol", COLOR_NORMAL, None),
                    create_btn(UiAction::PatrolSpeedDelta(-0.5), " - ", COLOR_NORMAL, None),
                    create_btn(UiAction::PatrolSpeedDelta(0.5), " + ", COLOR_NORMAL, None),
                    (
                        PatrolSpeedText,
                        Text::new(" 1.5m/s"),
                        font_spec(11.0),
                        TextColor(Color::srgb(0.9, 0.8, 0.3)),
                    )
                ]
            ),
            (
                Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, ..default() },
                children![
                    create_btn(UiAction::SpeedDelta(-1.0), " - Dec ", COLOR_NORMAL, None),
                    create_btn(UiAction::SpeedDelta(1.0), " + Inc ", COLOR_NORMAL, None),
                    create_btn(UiAction::ToggleDirection, " CW/CCW ", COLOR_NORMAL, None),
                    (
                        SpeedText,
                        Text::new(" [Static 6.0 rad/s CCW]"),
                        font_spec(11.0),
                        TextColor(Color::srgb(0.9, 0.8, 0.3)),
                    )
                ]
            ),

            (
                Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, ..default() },
                children![
                    create_btn(UiAction::ToggleOwnPatrol, "Own strafe", COLOR_NORMAL, None),
                    create_btn(UiAction::OwnPatrolSpeedDelta(-0.2), " - ", COLOR_NORMAL, None),
                    create_btn(UiAction::OwnPatrolSpeedDelta(0.2), " + ", COLOR_NORMAL, None),
                    (OwnPatrolText::Speed, Text::new(" OFF 1.5m/s"), font_spec(11.0),
                        TextColor(Color::srgb(0.9, 0.8, 0.3))),
                ],
            ),
            (
                Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, ..default() },
                children![
                    (Text::new("Own strafe span"), font_spec(11.0)),
                    create_btn(UiAction::OwnPatrolSpanDelta(-0.5), " - ", COLOR_NORMAL, None),
                    create_btn(UiAction::OwnPatrolSpanDelta(0.5), " + ", COLOR_NORMAL, None),
                    (OwnPatrolText::Span, Text::new(" 3.0m"), font_spec(11.0),
                        TextColor(Color::srgb(0.9, 0.8, 0.3))),
                ],
            ),

            // Variable Speed & Swing Tuning Card
            (
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(Val::Px(6.0)),
                    margin: UiRect::top(Val::Px(2.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    row_gap: Val::Px(2.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.04, 0.07, 0.10, 0.8)),
                BorderColor::all(Color::srgba(0.2, 0.4, 0.6, 0.3)),
                children![
                    // Row A: Harmonic amplitude & period
                    (
                        Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(2.0), ..default() },
                        children![
                            create_btn(UiAction::HarmonicAmpDelta(-0.5), "Amp-", COLOR_NORMAL, None),
                            create_btn(UiAction::HarmonicAmpDelta(0.5), "Amp+", COLOR_NORMAL, None),
                            (
                                HarmonicAmpText,
                                Text::new(" A:3.0"),
                                font_spec(11.0),
                                TextColor(Color::srgb(0.85, 0.85, 0.9)),
                            ),
                            create_btn(UiAction::HarmonicPeriodDelta(-0.2), "T-", COLOR_NORMAL, None),
                            create_btn(UiAction::HarmonicPeriodDelta(0.2), "T+", COLOR_NORMAL, None),
                            (
                                HarmonicPeriodText,
                                Text::new(" T:2.0s"),
                                font_spec(11.0),
                                TextColor(Color::srgb(0.85, 0.85, 0.9)),
                            ),
                        ]
                    ),
                    // Row B: Harmonic periodic reverse
                    (
                        Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(2.0), ..default() },
                        children![
                            create_btn(UiAction::ToggleHarmonicReverse, "AutoRev", COLOR_NORMAL, None),
                            create_btn(UiAction::HarmonicReverseIntervalDelta(-0.5), "RevT-", COLOR_NORMAL, None),
                            create_btn(UiAction::HarmonicReverseIntervalDelta(0.5), "RevT+", COLOR_NORMAL, None),
                            (
                                HarmonicRevText,
                                Text::new(" OFF (3.0s)"),
                                font_spec(11.0),
                                TextColor(Color::srgb(0.75, 0.85, 0.95)),
                            ),
                        ]
                    ),
                    // Row C: Swing amplitude & period
                    (
                        Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(2.0), ..default() },
                        children![
                            create_btn(UiAction::WobbleAngleDelta(-5.0), "Ang-", COLOR_NORMAL, None),
                            create_btn(UiAction::WobbleAngleDelta(5.0), "Ang+", COLOR_NORMAL, None),
                            (
                                WobbleAngleText,
                                Text::new(" 30deg"),
                                font_spec(11.0),
                                TextColor(Color::srgb(0.85, 0.85, 0.9)),
                            ),
                            create_btn(UiAction::WobblePeriodDelta(-0.2), "SwT-", COLOR_NORMAL, None),
                            create_btn(UiAction::WobblePeriodDelta(0.2), "SwT+", COLOR_NORMAL, None),
                            (
                                WobblePeriodText,
                                Text::new(" 1.2s"),
                                font_spec(11.0),
                                TextColor(Color::srgb(0.85, 0.85, 0.9)),
                            ),
                        ]
                    ),
                ]
            ),

            // Section 5: Precision Benchmark
            create_section_header("Hit Accuracy Benchmark"),
            (
                Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, ..default() },
                children![
                    create_btn(UiAction::StartBenchmark(10.0), "> 10s Test", COLOR_NORMAL, None),
                    create_btn(UiAction::StartBenchmark(30.0), "> 30s Stress", COLOR_NORMAL, None),
                    create_btn(UiAction::ResetBenchmark, "Reset", COLOR_NORMAL, None),
                ]
            ),
            // Benchmark Stats Card
            (
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(Val::Px(6.0)),
                    margin: UiRect::top(Val::Px(2.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    row_gap: Val::Px(2.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.04, 0.07, 0.10, 0.8)),
                BorderColor::all(Color::srgba(0.2, 0.4, 0.6, 0.3)),
                children![
                    (
                        BenchmarkStatusText,
                        Text::new("Benchmark: Ready"),
                        font_spec(11.5),
                        TextColor(Color::srgb(0.7, 0.7, 0.7)),
                    ),
                    (
                        BenchmarkSessionText,
                        Text::new("Session: 0 hits / 0 shots (0.0%)"),
                        font_spec(12.5),
                        TextColor(Color::srgb(0.2, 0.9, 0.4)),
                    ),
                    (
                        BenchmarkLifetimeText,
                        Text::new("Lifetime: 0 hits / 0 shots (0.0%)"),
                        font_spec(11.0),
                        TextColor(Color::srgb(0.6, 0.6, 0.6)),
                    ),
                ]
            ),
        ]
    ));
}

fn stop_legacy_patrol(
    patrol_state: &mut PatrolState,
    patrol_label: &mut Query<&mut Text, With<PatrolLabel>>,
) {
    if patrol_state.active() {
        patrol_state.stop();
        for mut text in patrol_label.iter_mut() {
            **text = "Start patrol".into();
        }
    }
}

pub fn apply_ui_action(
    action: UiAction,
    ui_state: &mut TestingUiState,
    config: &mut TargetKinematicsConfig,
    benchmark: &mut BenchmarkState,
    stats: &mut ProjectileStatistics,
    patrol_state: &mut PatrolState,
    patrol_label: &mut Query<&mut Text, With<PatrolLabel>>,
) {
    match action {
        UiAction::ToggleDrawer => {
            ui_state.drawer_open = !ui_state.drawer_open;
        }
        UiAction::SelectMap(map) => {
            if config.selected_map != map {
                config.selected_map = map;
                config.pending_reposition = true;
                config.pending_map_clamp = true;
            }
        }
        UiAction::SetDistance(d) => {
            config.distance = d;
            config.pending_reposition = true;
        }
        UiAction::Preset5mSpin => {
            stop_legacy_patrol(patrol_state, patrol_label);
            if config.selected_map != MapSelection::FlatArena {
                config.selected_map = MapSelection::FlatArena;
                config.pending_map_clamp = true;
            }
            config.distance = 5.0;
            config.rotation_mode = RotationMode::Constant;
            config.constant_speed = 6.0;
            config.harmonic_base_speed = 6.0;
            config.translation_mode = TranslationMode::Static;
            config.clockwise = false;
            config.pending_reposition = true;
        }
        UiAction::Preset5mSwing => {
            stop_legacy_patrol(patrol_state, patrol_label);
            if config.selected_map != MapSelection::FlatArena {
                config.selected_map = MapSelection::FlatArena;
                config.pending_map_clamp = true;
            }
            config.distance = 5.0;
            config.rotation_mode = RotationMode::Wobble;
            config.wobble_max_angle_deg = 35.0;
            config.wobble_period = 2.0;
            config.translation_mode = TranslationMode::Static;
            config.pending_reposition = true;
        }
        UiAction::Preset5mLinear => {
            stop_legacy_patrol(patrol_state, patrol_label);
            if config.selected_map != MapSelection::FlatArena {
                config.selected_map = MapSelection::FlatArena;
                config.pending_map_clamp = true;
            }
            config.distance = 5.0;
            config.rotation_mode = RotationMode::Off;
            config.translation_mode = TranslationMode::Patrol;
            config.patrol_span = 5.0;
            config.patrol_speed = 1.5;
            config.translation_phase = config.patrol_span * 0.5;
            config.pending_reposition = true;
        }
        UiAction::Preset5mComposite => {
            stop_legacy_patrol(patrol_state, patrol_label);
            if config.selected_map != MapSelection::FlatArena {
                config.selected_map = MapSelection::FlatArena;
                config.pending_map_clamp = true;
            }
            config.distance = 5.0;
            config.rotation_mode = RotationMode::Wobble;
            config.wobble_max_angle_deg = 30.0;
            config.wobble_period = 2.0;
            config.translation_mode = TranslationMode::Patrol;
            config.patrol_span = 5.0;
            config.patrol_speed = 1.5;
            config.translation_phase = config.patrol_span * 0.5;
            config.pending_reposition = true;
        }
        UiAction::PresetReset => {
            stop_legacy_patrol(patrol_state, patrol_label);
            if config.selected_map != MapSelection::FlatArena {
                config.selected_map = MapSelection::FlatArena;
                config.pending_map_clamp = true;
            }
            config.distance = 5.0;
            config.rotation_mode = RotationMode::Off;
            config.translation_mode = TranslationMode::Static;
            config.translation_phase = config.patrol_span * 0.5;
            config.pending_reset = true;
        }
        UiAction::SetTranslation(mode) => {
            stop_legacy_patrol(patrol_state, patrol_label);
            if mode == TranslationMode::Patrol && config.translation_mode != TranslationMode::Patrol
            {
                config.translation_phase = config.patrol_span * 0.5;
            }
            config.translation_mode = mode;
        }
        UiAction::PatrolSpeedDelta(delta) => {
            stop_legacy_patrol(patrol_state, patrol_label);
            config.patrol_speed = (config.patrol_speed + delta).clamp(0.2, 6.0);
            if config.translation_mode != TranslationMode::Patrol {
                config.translation_phase = config.patrol_span * 0.5;
                config.translation_mode = TranslationMode::Patrol;
            }
        }
        UiAction::SetRotation(mode) => {
            config.rotation_mode = mode;
        }
        UiAction::SpeedDelta(delta) => {
            config.constant_speed = (config.constant_speed + delta).clamp(0.5, 20.0);
            config.harmonic_base_speed = config.constant_speed;
        }
        UiAction::ToggleDirection => {
            config.clockwise = !config.clockwise;
        }
        UiAction::HarmonicAmpDelta(delta) => {
            config.harmonic_amplitude = (config.harmonic_amplitude + delta).clamp(0.0, 15.0);
            config.rotation_mode = RotationMode::Harmonic;
        }
        UiAction::HarmonicPeriodDelta(delta) => {
            config.harmonic_period = (config.harmonic_period + delta).clamp(0.4, 10.0);
            config.rotation_mode = RotationMode::Harmonic;
        }
        UiAction::ToggleHarmonicReverse => {
            config.harmonic_periodic_reverse = !config.harmonic_periodic_reverse;
            config.rotation_mode = RotationMode::Harmonic;
        }
        UiAction::HarmonicReverseIntervalDelta(delta) => {
            config.harmonic_reverse_interval =
                (config.harmonic_reverse_interval + delta).clamp(0.5, 15.0);
            config.harmonic_periodic_reverse = true;
            config.rotation_mode = RotationMode::Harmonic;
        }
        UiAction::WobbleAngleDelta(delta) => {
            config.wobble_max_angle_deg = (config.wobble_max_angle_deg + delta).clamp(5.0, 90.0);
            config.rotation_mode = RotationMode::Wobble;
        }
        UiAction::WobblePeriodDelta(delta) => {
            config.wobble_period = (config.wobble_period + delta).clamp(0.4, 10.0);
            config.rotation_mode = RotationMode::Wobble;
        }
        UiAction::StartBenchmark(duration) => {
            benchmark.target_duration = duration;
            benchmark.start(stats);
        }
        UiAction::ResetBenchmark => {
            benchmark.reset(stats);
        }
        UiAction::ToggleOwnPatrol | UiAction::OwnPatrolSpeedDelta(_) | UiAction::OwnPatrolSpanDelta(_) => {}
    }
}

pub fn on_ui_button_click(
    click: On<PointerClick>,
    action_query: Query<&UiAction>,
    mut ui_state: ResMut<TestingUiState>,
    mut config: ResMut<TargetKinematicsConfig>,
    mut benchmark: ResMut<BenchmarkState>,
    mut stats: ResMut<ProjectileStatistics>,
    mut patrol_state: ResMut<PatrolState>,
    mut own_patrol: ResMut<OwnPatrol>,
    mut patrol_label: Query<&mut Text, With<PatrolLabel>>,
) {
    if click.button != PointerButton::Primary {
        return;
    }
    let Ok(action) = action_query.get(click.entity) else {
        return;
    };
    match *action {
        UiAction::ToggleOwnPatrol => { own_patrol.toggle(); return; }
        UiAction::OwnPatrolSpeedDelta(delta) => {
            own_patrol.speed_mps = (own_patrol.speed_mps + delta).clamp(0.1, 4.0);
            return;
        }
        UiAction::OwnPatrolSpanDelta(delta) => {
            own_patrol.span_m = (own_patrol.span_m + delta).clamp(0.5, 10.0);
            return;
        }
        _ => {}
    }
    apply_ui_action(
        *action,
        &mut ui_state,
        &mut config,
        &mut benchmark,
        &mut stats,
        &mut patrol_state,
        &mut patrol_label,
    );
    if config.pending_reposition || config.pending_map_clamp {
        own_patrol.stop();
    }
}

pub fn on_ui_pointer_over(
    over: On<PointerOver>,
    mut hovered_query: Query<&mut ButtonHovered, With<UiAction>>,
) {
    if let Ok(mut hovered) = hovered_query.get_mut(over.entity) {
        hovered.0 = true;
    }
}

pub fn on_ui_pointer_out(
    out: On<PointerOut>,
    mut hovered_query: Query<&mut ButtonHovered, With<UiAction>>,
) {
    if let Ok(mut hovered) = hovered_query.get_mut(out.entity) {
        hovered.0 = false;
    }
}

pub fn update_ui_visuals(
    ui_state: Res<TestingUiState>,
    config: Res<TargetKinematicsConfig>,
    benchmark: Res<BenchmarkState>,
    own_patrol: Res<OwnPatrol>,
    stats: Res<ProjectileStatistics>,
    mut drawer_query: Query<&mut Visibility, (With<DrawerRoot>, Without<CollapsedPill>)>,
    mut pill_query: Query<&mut Visibility, (With<CollapsedPill>, Without<DrawerRoot>)>,
    mut text_query: Query<(
        &mut Text,
        Option<&DistanceText>,
        Option<&SpeedText>,
        Option<&PatrolSpeedText>,
        Option<&HarmonicAmpText>,
        Option<&HarmonicPeriodText>,
        Option<&HarmonicRevText>,
        Option<&WobbleAngleText>,
        Option<&WobblePeriodText>,
        Option<&BenchmarkStatusText>,
        Option<&BenchmarkSessionText>,
        Option<&BenchmarkLifetimeText>,
        Option<&OwnPatrolText>,
    )>,
    mut action_buttons: Query<(
        &UiAction,
        &ButtonBaseColor,
        &ButtonHovered,
        &mut BackgroundColor,
    )>,
) {
    // 1. Drawer and Collapsed Pill visibility
    if let Ok(mut drawer_vis) = drawer_query.single_mut() {
        drawer_vis.set_if_neq(if ui_state.drawer_open {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    if let Ok(mut pill_vis) = pill_query.single_mut() {
        pill_vis.set_if_neq(if ui_state.drawer_open {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }

    if !ui_state.drawer_open {
        return;
    }

    // 2. Dynamic text updates
    for (
        mut text,
        is_dist,
        is_speed,
        is_patrol_spd,
        is_h_amp,
        is_h_period,
        is_h_rev,
        is_w_ang,
        is_w_period,
        is_status,
        is_session,
        is_lifetime,
        own_text,
    ) in &mut text_query
    {
        if let Some(kind) = own_text {
            **text = match kind {
                OwnPatrolText::Speed => format!(" {} {:.1}m/s",
                    if own_patrol.active() { "ON" } else { "OFF" }, own_patrol.speed_mps),
                OwnPatrolText::Span => format!(" {:.1}m", own_patrol.span_m),
            };
        } else if is_dist.is_some() {
            **text = format!(" [Cur: {:.1}m]", config.distance);
        } else if is_speed.is_some() {
            let dir_str = if config.clockwise { "CW" } else { "CCW" };
            let mode_str = match config.rotation_mode {
                RotationMode::Off => "Static",
                RotationMode::Constant => "Const",
                RotationMode::Wobble => "Swing",
                RotationMode::Harmonic => "Harm",
                RotationMode::SpinStop => "SpinStop",
            };
            let base_spd = match config.rotation_mode {
                RotationMode::Harmonic => config.harmonic_base_speed,
                _ => config.constant_speed,
            };
            **text = format!(" [{mode_str} {:.1} rad/s {dir_str}]", base_spd);
        } else if is_patrol_spd.is_some() {
            **text = format!(" {:.1}m/s", config.patrol_speed);
        } else if is_h_amp.is_some() {
            **text = format!(" A:{:.1}", config.harmonic_amplitude);
        } else if is_h_period.is_some() {
            **text = format!(" T:{:.1}s", config.harmonic_period);
        } else if is_h_rev.is_some() {
            let state = if config.harmonic_periodic_reverse {
                "ON"
            } else {
                "OFF"
            };
            **text = format!(" {state} ({:.1}s)", config.harmonic_reverse_interval);
        } else if is_w_ang.is_some() {
            **text = format!(" {:.0}deg", config.wobble_max_angle_deg);
        } else if is_w_period.is_some() {
            **text = format!(" {:.1}s", config.wobble_period);
        } else if is_status.is_some() {
            **text = if benchmark.running {
                format!("Benchmark in progress: {:.1}s left", benchmark.remaining_time())
            } else if benchmark.is_finished {
                "Benchmark Complete! Finalized".to_string()
            } else {
                "Benchmark: Ready".to_string()
            };
        } else if is_session.is_some() {
            **text = format!(
                "Session: {} hits / {} shots ({:.1}%)",
                benchmark.session_hits,
                benchmark.session_shots,
                benchmark.accuracy_pct()
            );
        } else if is_lifetime.is_some() {
            **text = format!(
                "Lifetime: {} hits / {} shots ({:.1}%)",
                stats.accurate_count,
                stats.launch_count,
                stats.accurate_pct() * 100.0
            );
        }
    }

    // 3. Synchronize button highlight/hover state cleanly
    for (action, base_color, hovered, mut bg) in &mut action_buttons {
        let is_selected = match action {
            UiAction::SelectMap(m) => *m == config.selected_map,
            UiAction::SetDistance(d) => (*d - config.distance).abs() < 0.1,
            UiAction::SetRotation(r) => *r == config.rotation_mode,
            UiAction::SetTranslation(t) => *t == config.translation_mode,
            UiAction::ToggleHarmonicReverse => config.harmonic_periodic_reverse,
            UiAction::ToggleOwnPatrol => own_patrol.active(),
            UiAction::StartBenchmark(dur) => {
                benchmark.running && (*dur - benchmark.target_duration).abs() < 0.1
            }
            _ => false,
        };
        let target_color = if is_selected {
            COLOR_ACTIVE
        } else if hovered.0 {
            COLOR_HOVERED
        } else {
            base_color.0
        };
        bg.set_if_neq(BackgroundColor(target_color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_speed_actions_update_bounds_and_activate_mode() {
        let mut world = World::new();
        let mut query_state = world.query_filtered::<&mut Text, With<PatrolLabel>>();
        let mut patrol_label = query_state.query_mut(&mut world);

        let mut ui_state = TestingUiState::default();
        let mut config = TargetKinematicsConfig::default();
        let mut benchmark = BenchmarkState::default();
        let mut stats = ProjectileStatistics::default();
        let mut patrol_state = PatrolState::default();

        // Adjusting harmonic amplitude activates Harmonic mode and clamps [0.0, 15.0]
        apply_ui_action(
            UiAction::HarmonicAmpDelta(2.0),
            &mut ui_state,
            &mut config,
            &mut benchmark,
            &mut stats,
            &mut patrol_state,
            &mut patrol_label,
        );
        assert_eq!(config.rotation_mode, RotationMode::Harmonic);
        assert_eq!(config.harmonic_amplitude, 5.0);

        apply_ui_action(
            UiAction::HarmonicAmpDelta(-20.0),
            &mut ui_state,
            &mut config,
            &mut benchmark,
            &mut stats,
            &mut patrol_state,
            &mut patrol_label,
        );
        assert_eq!(config.harmonic_amplitude, 0.0);

        // Adjusting harmonic period clamps [0.4, 10.0]
        apply_ui_action(
            UiAction::HarmonicPeriodDelta(-5.0),
            &mut ui_state,
            &mut config,
            &mut benchmark,
            &mut stats,
            &mut patrol_state,
            &mut patrol_label,
        );
        assert!((config.harmonic_period - 0.4).abs() < 1e-5);

        // Adjusting reverse interval enables periodic reverse and clamps [0.5, 15.0]
        apply_ui_action(
            UiAction::HarmonicReverseIntervalDelta(1.5),
            &mut ui_state,
            &mut config,
            &mut benchmark,
            &mut stats,
            &mut patrol_state,
            &mut patrol_label,
        );
        assert!(config.harmonic_periodic_reverse);
        assert_eq!(config.harmonic_reverse_interval, 4.5);

        // Toggle periodic reverse turns it off
        apply_ui_action(
            UiAction::ToggleHarmonicReverse,
            &mut ui_state,
            &mut config,
            &mut benchmark,
            &mut stats,
            &mut patrol_state,
            &mut patrol_label,
        );
        assert!(!config.harmonic_periodic_reverse);

        // Adjusting swing angle activates Wobble and clamps [5.0, 90.0]
        apply_ui_action(
            UiAction::WobbleAngleDelta(15.0),
            &mut ui_state,
            &mut config,
            &mut benchmark,
            &mut stats,
            &mut patrol_state,
            &mut patrol_label,
        );
        assert_eq!(config.rotation_mode, RotationMode::Wobble);
        assert_eq!(config.wobble_max_angle_deg, 45.0);

        // Adjusting swing period clamps [0.4, 10.0]
        apply_ui_action(
            UiAction::WobblePeriodDelta(0.8),
            &mut ui_state,
            &mut config,
            &mut benchmark,
            &mut stats,
            &mut patrol_state,
            &mut patrol_label,
        );
        assert!((config.wobble_period - 2.0).abs() < 1e-5);

        // Adjusting patrol speed activates Patrol and clamps [0.2, 6.0]
        apply_ui_action(
            UiAction::PatrolSpeedDelta(1.0),
            &mut ui_state,
            &mut config,
            &mut benchmark,
            &mut stats,
            &mut patrol_state,
            &mut patrol_label,
        );
        assert_eq!(config.translation_mode, TranslationMode::Patrol);
        assert_eq!(config.patrol_speed, 2.5);
    }
}
