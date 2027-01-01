use clap::{Parser, ValueEnum};
use std::path::PathBuf;
use crate::config::ArmorStyle;
use crate::testing::baseline_motion::Profile;
use crate::testing::domain_motion::{DistanceBand, Domain, Wave};

use crate::testing::benchmark::BenchmarkState;
use crate::testing::kinematics::{
    MapSelection, RotationMode, TargetKinematicsConfig, TranslationMode,
};
use crate::testing::ui::TestingUiState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum TestPreset {
    /// 平坦靶场 + 5m 静止 + 匀速小陀螺 (6.0 rad/s)
    #[value(name = "5m-spin")]
    Spin5m,
    /// 平坦靶场 + 5m 往返直线运动 (跨度 5m, 1.5 m/s)
    #[value(name = "5m-patrol")]
    Patrol5m,
    /// 平坦靶场 + 5m 往返直线运动 + 匀速小陀螺 (6.0 rad/s)
    #[value(name = "5m-patrol-spin")]
    PatrolSpin5m,
    /// 平坦靶场 + 5m 静止 + 左右反复晃动 (±35°, 2.0s)
    #[value(name = "5m-swing")]
    Swing5m,
    /// 平坦靶场 + 5m 往返直线运动 + 左右反复晃动 (±30°, 2.0s)
    #[value(name = "5m-composite")]
    Composite5m,
    /// 平坦靶场 + 5m 完全静止靶
    #[value(name = "5m-static")]
    Static5m,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum CliArmorStyle {
    /// 2026 旧装甲板 (双侧灯条 + 白色贴纸)
    #[value(name = "legacy", alias = "old", alias = "2026")]
    Legacy,
    /// 2027 新装甲板 (点阵 LED 屏幕，V1.1.0 规范)
    #[value(name = "2027", alias = "new", alias = "rm2027", alias = "dot_matrix")]
    Rm2027,
}

impl From<CliArmorStyle> for ArmorStyle {
    fn from(value: CliArmorStyle) -> Self {
        match value {
            CliArmorStyle::Legacy => ArmorStyle::Legacy,
            CliArmorStyle::Rm2027 => ArmorStyle::Rm2027,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum CliMap {
    /// 标准比赛地图
    Match,
    /// 平坦标定测试靶场
    Flat,
}

impl From<CliMap> for MapSelection {
    fn from(value: CliMap) -> Self {
        match value {
            CliMap::Match => MapSelection::MatchArena,
            CliMap::Flat => MapSelection::FlatArena,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum CliTranslation {
    /// 原地静止
    Static,
    /// X 轴直线往返运动
    Patrol,
}

impl From<CliTranslation> for TranslationMode {
    fn from(value: CliTranslation) -> Self {
        match value {
            CliTranslation::Static => TranslationMode::Static,
            CliTranslation::Patrol => TranslationMode::Patrol,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum CliRotation {
    /// 停止旋转
    Off,
    /// 匀速小陀螺旋转
    Constant,
    /// 左右反复晃动 (中心对准发射车)
    Wobble,
    /// 三角函数变速旋转
    Harmonic,
    /// 高速小陀螺急停切换 (旋转 spin_stop_run_s 秒后急停静止 spin_stop_hold_s 秒)
    #[value(name = "spin-stop")]
    SpinStop,
}

impl From<CliRotation> for RotationMode {
    fn from(value: CliRotation) -> Self {
        match value {
            CliRotation::Off => RotationMode::Off,
            CliRotation::Constant => RotationMode::Constant,
            CliRotation::Wobble => RotationMode::Wobble,
            CliRotation::Harmonic => RotationMode::Harmonic,
            CliRotation::SpinStop => RotationMode::SpinStop,
        }
    }
}

const AFTER_HELP_EXAMPLES: &str = "\
常用示例 / Examples:
  1. 启动 5 米匀速小陀螺:
     daedalus --preset 5m-spin

  2. 启动 5 米直线往返:
     daedalus --preset 5m-patrol

  3. 启动 5 米往返 + 匀速小陀螺 (并将转速设为 8 rad/s 顺时针):
     daedalus --preset 5m-patrol-spin -w 8 --cw

  4. 完全自定义参数 (7 米距离、往返 4 米、三角函数变速旋转):
     daedalus -m flat -d 7 -t patrol --patrol-span 4 --patrol-speed 2 -r harmonic -w 6 --harmonic-amp 3

  5. 启动 5 米左右反复晃动并自动开始 10 秒命中率评测:
     daedalus --preset 5m-swing --benchmark 10
";

fn validate_positive(s: &str) -> Result<f32, String> {
    let val: f32 = s
        .parse()
        .map_err(|_| format!("无效数值 '{s}'，请输入数字"))?;
    if !val.is_finite() || val <= 0.0 {
        return Err(format!("数值必须大于 0，当前为 {val}"));
    }
    Ok(val)
}

fn validate_non_negative(s: &str) -> Result<f32, String> {
    let val: f32 = s
        .parse()
        .map_err(|_| format!("无效数值 '{s}'，请输入数字"))?;
    if !val.is_finite() || val < 0.0 {
        return Err(format!("数值不能为负数，当前为 {val}"));
    }
    Ok(val)
}

fn validate_finite_f32(s: &str) -> Result<f32, String> {
    let val: f32 = s
        .parse()
        .map_err(|_| format!("无效数值 '{s}'，请输入数字"))?;
    if !val.is_finite() {
        return Err(format!("数值必须为有限数，当前为 {val}"));
    }
    Ok(val)
}

fn validate_second_enemy_number(s: &str) -> Result<u8, String> {
    let val: u8 = s
        .parse()
        .map_err(|_| format!("无效编号 '{s}'，支持 1, 2, 4"))?;
    if !matches!(val, 1 | 2 | 4) {
        return Err(format!("第二敌方机器人编号仅支持 1, 2, 4 (主靶为 3)，当前为 {val}"));
    }
    Ok(val)
}

/// RoboMaster 自瞄仿真器启动参数
#[derive(Parser, Debug, Clone, Default)]
#[command(
    name = "daedalus",
    version,
    about = "Daedalus - RoboMaster 自瞄仿真训练场 (支持命令行直接启动固定测试场景)",
    after_help = AFTER_HELP_EXAMPLES
)]
pub struct SimulatorCli {
    /// 装甲板样式覆写 (未指定时读取 config.toml 中 [armor].style)
    #[arg(long = "armor-style", value_enum)]
    pub armor_style: Option<CliArmorStyle>,

    /// 快捷测试预设 (可与后续单参数叠加覆盖)
    #[arg(short = 'p', long = "preset", value_enum)]
    pub preset: Option<TestPreset>,

    /// 地图选择 (未指定时: 普通启动默认 match; 传入任意测试参数时默认 flat)
    #[arg(short = 'm', long = "map", value_enum)]
    pub map: Option<CliMap>,

    /// 目标与发射车初始距离 (米, > 0)
    #[arg(short = 'd', long = "distance", value_parser = validate_positive)]
    pub distance: Option<f32>,

    /// 主靶 Static 模式横向 X 偏移 (米, 默认 0.0)
    #[arg(long = "static-x", allow_hyphen_values = true, value_parser = validate_finite_f32)]
    pub static_x: Option<f32>,

    /// 主靶 Static 模式在指定秒数后阶跃跳变至 target-jump-x (用于测试实时云台姿态下的多目标抢占切换)
    #[arg(long = "target-jump-after-s", value_parser = validate_positive)]
    pub target_jump_after_s: Option<f32>,

    /// 主靶阶跃跳变后的横向 X 位置 (米)
    #[arg(long = "target-jump-x", allow_hyphen_values = true, value_parser = validate_finite_f32)]
    pub target_jump_x: Option<f32>,

    /// 额外生成第二台不同编号的敌方机器人 (可选 1, 2, 4; 主靶为 3号步兵)
    #[arg(long = "second-enemy", value_parser = validate_second_enemy_number)]
    pub second_enemy: Option<u8>,

    /// 第二台敌方机器人横向 X 偏移 (米, 默认 1.2)
    #[arg(long = "second-enemy-x", allow_hyphen_values = true, value_parser = validate_finite_f32)]
    pub second_enemy_x: Option<f32>,

    /// 第二台敌方机器人距离 (米, > 0, 默认 5.2)
    #[arg(long = "second-enemy-distance", value_parser = validate_positive)]
    pub second_enemy_distance: Option<f32>,

    /// 第二台敌方机器人自旋角速度 (rad/s, 默认 0.0)
    #[arg(long = "second-enemy-rot-speed", allow_hyphen_values = true, value_parser = validate_finite_f32)]
    pub second_enemy_rot_speed: Option<f32>,

    /// 目标平移模式
    #[arg(short = 't', long = "translation", value_enum)]
    pub translation: Option<CliTranslation>,

    /// 往返平移跨度 / 距离 (米, > 0; 单传此项自动启用 patrol)
    #[arg(long = "patrol-span", value_parser = validate_positive)]
    pub patrol_span: Option<f32>,

    /// 往返平移速度 (m/s, >= 0; 单传此项自动启用 patrol)
    #[arg(long = "patrol-speed", value_parser = validate_non_negative)]
    pub patrol_speed: Option<f32>,

    /// 启用非周期确定性随机 ADAD 折返平移 (在 [-span/2, +span/2] 走廊内随机换向)
    #[arg(long = "patrol-random")]
    pub patrol_random: bool,

    /// 随机 ADAD 折返平移的确定性种子 (默认 1)
    #[arg(long = "patrol-seed", default_value_t = 1)]
    pub patrol_seed: u64,

    /// 随机 ADAD 折返最小单程步长 (m, > 0)
    #[arg(long = "patrol-min-leg", value_parser = validate_positive)]
    pub patrol_min_leg: Option<f32>,

    /// 随机 ADAD 折返最大单程步长 (m, > 0)
    #[arg(long = "patrol-max-leg", value_parser = validate_positive)]
    pub patrol_max_leg: Option<f32>,

    /// 底盘旋转类型
    #[arg(short = 'r', long = "rotation", value_enum)]
    pub rotation: Option<CliRotation>,

    /// 旋转角速度 (rad/s, >= 0; 用于 constant 转速或 harmonic 基准转速)
    #[arg(short = 'w', long = "rot-speed", value_parser = validate_non_negative)]
    pub rot_speed: Option<f32>,

    /// 设为顺时针旋转 (默认逆时针 CCW)
    #[arg(long = "cw", alias = "clockwise")]
    pub clockwise: bool,

    /// 三角变速波动幅度 (rad/s, >= 0; 单传此项自动启用 harmonic)
    #[arg(long = "harmonic-amp", value_parser = validate_non_negative)]
    pub harmonic_amp: Option<f32>,

    /// 三角变速周期 (秒, > 0; 单传此项自动启用 harmonic)
    #[arg(long = "harmonic-period", value_parser = validate_positive)]
    pub harmonic_period: Option<f32>,

    /// 三角变速周期性正反转切换间隔 (秒, > 0)
    #[arg(long = "harmonic-reverse", value_parser = validate_positive)]
    pub harmonic_reverse: Option<f32>,

    /// 左右反复晃最大摆角 (度, >= 0; 单传此项自动启用 wobble)
    #[arg(long = "wobble-angle", value_parser = validate_non_negative)]
    pub wobble_angle: Option<f32>,

    /// 左右反复晃周期 (秒, > 0; 单传此项自动启用 wobble)
    #[arg(long = "wobble-period", value_parser = validate_positive)]
    pub wobble_period: Option<f32>,

    /// 急停模式单周期连续旋转时长 (秒, > 0; 默认 3.5s)
    #[arg(long = "spin-stop-run-s", value_parser = validate_positive)]
    pub spin_stop_run_s: Option<f32>,

    /// 急停模式单周期静止保持时长 (秒, > 0; 默认 1.8s)
    #[arg(long = "spin-stop-hold-s", value_parser = validate_positive)]
    pub spin_stop_hold_s: Option<f32>,

    /// 启动时默认收起右侧测试抽屉面板 (按 ~ 或 F1 可随时打开)
    #[arg(long = "hide-ui")]
    pub hide_ui: bool,

    /// 场景就绪后自动开启定时精度评测 (秒, > 0)
    #[arg(long = "benchmark", value_parser = validate_positive)]
    pub benchmark: Option<f32>,

    /// 配合 --benchmark 使用：自动开启自瞄订阅、预热后按外部 fire_advice 发射，评测结束后打印汇总并退出
    #[arg(long = "auto-benchmark-fire", requires = "benchmark")]
    pub auto_benchmark_fire: bool,

    /// 配合 --auto-benchmark-fire 使用：开始计入命中率前的预热秒数 (默认 3.0s)
    #[arg(long = "benchmark-warmup", requires = "auto_benchmark_fire", value_parser = validate_non_negative)]
    pub benchmark_warmup: Option<f32>,

    /// 将逐发物理真值（发射、离膛、最近装甲、碰撞结果）写入 CSV 供脱靶归因
    #[arg(long = "shot-trace", value_name = "PATH")]
    pub shot_trace: Option<PathBuf>,

    /// 逐帧记录标准装甲在真实云台坐标系中的位置，用于原始PnP/EKF距离对照
    #[arg(long = "target-truth-trace", value_name = "PATH")]
    pub target_truth_trace: Option<PathBuf>,

    /// 启用我方底盘自动左右往返平移 (OwnPatrol)
    #[arg(long = "own-patrol")]
    pub own_patrol: bool,

    /// 我方底盘往返平移速度 (m/s, 默认 1.5)
    #[arg(long = "own-patrol-speed", value_parser = validate_positive)]
    pub own_patrol_speed: Option<f32>,

    /// 我方底盘往返平移跨度 (m, 默认 3.0)
    #[arg(long = "own-patrol-span", value_parser = validate_positive)]
    pub own_patrol_span: Option<f32>,

    /// 我方底盘自动往返的加速度上限覆写 (m/s^2, > 0; 不传则使用车体默认 linear_acceleration)
    #[arg(long = "own-patrol-accel", value_parser = validate_positive)]
    pub own_patrol_accel: Option<f32>,

    /// 启用我方底盘随机 ADAD 变向 (在 own-patrol-span 走廊内确定性随机折返)
    #[arg(long = "own-patrol-random")]
    pub own_patrol_random: bool,

    /// 我方底盘随机 ADAD 的确定性种子 (默认 1)
    #[arg(long = "own-patrol-seed", default_value_t = 1)]
    pub own_patrol_seed: u64,

    /// Fixed-observer four-plate EKF baseline in the flat arena (Talos capture).
    #[arg(long, value_enum, requires = "truth_dir")]
    pub baseline: Option<Profile>,

    /// New directory for the EKF baseline truth and frame index.
    #[arg(long, requires = "baseline")]
    pub truth_dir: Option<PathBuf>,

    /// Deterministic seed for the independent translation and rotation schedules.
    #[arg(long, default_value_t = 1)]
    pub baseline_seed: u64,

    /// Simulation seconds for the baseline, starting when the robots are ready.
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..=600))]
    pub baseline_seconds: u32,

    /// Enable seeded domain randomization for offline Talos recording.
    #[arg(long, value_enum, requires = "baseline")]
    pub(crate) baseline_domain: Option<DistanceBand>,

    /// Move the observation camera's simulated platform on a bounded lane.
    #[arg(long, requires = "baseline_domain")]
    pub(crate) baseline_mobile: bool,

    /// Select the domain rotation waveform, including the held-out triangle.
    #[arg(long, value_enum, requires = "baseline_domain")]
    pub(crate) baseline_wave: Option<Wave>,

    /// Offline RM2027 YOLO pose dataset capture output directory (Talos capture).
    #[arg(long = "capture-yolo-dir", value_name = "DIR")]
    pub capture_yolo_dir: Option<PathBuf>,

    /// Number of RM2027 YOLO dataset frames to capture before exiting.
    #[arg(long = "capture-yolo-count", default_value_t = 1200)]
    pub capture_yolo_count: usize,

    /// Deterministic RNG seed for offline YOLO dataset capture.
    #[arg(long = "capture-yolo-seed", default_value_t = 2027)]
    pub capture_yolo_seed: u64,

    /// Sample filename prefix for offline YOLO dataset capture.
    #[arg(long = "capture-yolo-prefix", default_value = "bevy")]
    pub capture_yolo_prefix: String,
}

impl SimulatorCli {
    pub(crate) fn baseline_domain(&self) -> Option<Domain> {
        let wave = self.baseline_wave.or_else(|| {
            match self.baseline {
                Some(Profile::AsymmetricStrafeSpin) => Some(Wave::PauseReverse),
                Some(Profile::PeriodicSpin | Profile::CombinedLong |
                     Profile::EvasiveCombined | Profile::ExtremeRangeCombined) => Some(Wave::Harmonic),
                _ => None,
            }
        });
        self.baseline_domain.map(|band| Domain::new(self.baseline_seed, band, self.baseline_mobile, wave))
    }

    pub fn has_test_overrides(&self) -> bool {
        self.preset.is_some()
            || self.distance.is_some()
            || self.translation.is_some()
            || self.patrol_span.is_some()
            || self.patrol_speed.is_some()
            || self.patrol_random
            || self.patrol_min_leg.is_some()
            || self.patrol_max_leg.is_some()
            || self.rotation.is_some()
            || self.rot_speed.is_some()
            || self.clockwise
            || self.harmonic_amp.is_some()
            || self.harmonic_period.is_some()
            || self.harmonic_reverse.is_some()
            || self.wobble_angle.is_some()
            || self.wobble_period.is_some()
            || self.spin_stop_run_s.is_some()
            || self.spin_stop_hold_s.is_some()
            || self.static_x.is_some()
            || self.target_jump_after_s.is_some()
            || self.target_jump_x.is_some()
            || self.second_enemy.is_some()
            || self.second_enemy_x.is_some()
            || self.second_enemy_distance.is_some()
            || self.second_enemy_rot_speed.is_some()
            || self.benchmark.is_some()
    }

    pub fn build_testing_resources(
        &self,
    ) -> (TargetKinematicsConfig, TestingUiState, BenchmarkState) {
        let mut config = TargetKinematicsConfig::default();
        let has_overrides = self.has_test_overrides();

        // 1. Apply preset defaults first if specified
        if let Some(preset) = self.preset {
            config.selected_map = MapSelection::FlatArena;
            config.distance = 5.0;
            match preset {
                TestPreset::Spin5m => {
                    config.translation_mode = TranslationMode::Static;
                    config.rotation_mode = RotationMode::Constant;
                    config.constant_speed = 6.0;
                    config.clockwise = false;
                }
                TestPreset::Patrol5m => {
                    config.translation_mode = TranslationMode::Patrol;
                    config.patrol_span = 5.0;
                    config.patrol_speed = 1.5;
                    config.rotation_mode = RotationMode::Off;
                }
                TestPreset::PatrolSpin5m => {
                    config.translation_mode = TranslationMode::Patrol;
                    config.patrol_span = 5.0;
                    config.patrol_speed = 1.5;
                    config.rotation_mode = RotationMode::Constant;
                    config.constant_speed = 6.0;
                    config.clockwise = false;
                }
                TestPreset::Swing5m => {
                    config.translation_mode = TranslationMode::Static;
                    config.rotation_mode = RotationMode::Wobble;
                    config.wobble_max_angle_deg = 35.0;
                    config.wobble_period = 2.0;
                }
                TestPreset::Composite5m => {
                    config.translation_mode = TranslationMode::Patrol;
                    config.patrol_span = 5.0;
                    config.patrol_speed = 1.5;
                    config.rotation_mode = RotationMode::Wobble;
                    config.wobble_max_angle_deg = 30.0;
                    config.wobble_period = 2.0;
                }
                TestPreset::Static5m => {
                    config.translation_mode = TranslationMode::Static;
                    config.rotation_mode = RotationMode::Off;
                }
            }
        } else if has_overrides {
            // Custom CLI test without explicit --map defaults to FlatArena
            config.selected_map = MapSelection::FlatArena;
        }

        // 2. Apply explicit map override
        if let Some(map) = self.map {
            config.selected_map = map.into();
        }

        // 3. Distance & Translation overrides
        if let Some(dist) = self.distance {
            config.distance = dist;
        }
        if let Some(sx) = self.static_x {
            config.static_x = sx;
        }
        config.jump_after_s = self.target_jump_after_s;
        config.jump_static_x = self.target_jump_x;
        config.second_enemy_number = self.second_enemy;
        if let Some(x2) = self.second_enemy_x {
            config.second_enemy_x = x2;
        }
        if let Some(d2) = self.second_enemy_distance {
            config.second_enemy_distance = d2;
        }
        if let Some(w2) = self.second_enemy_rot_speed {
            config.second_enemy_rot_speed = w2;
        }

        if let Some(span) = self.patrol_span {
            config.patrol_span = span;
            if self.translation.is_none() {
                config.translation_mode = TranslationMode::Patrol;
            }
        }

        if let Some(speed) = self.patrol_speed {
            config.patrol_speed = speed;
            if self.translation.is_none() {
                config.translation_mode = TranslationMode::Patrol;
            }
        }

        if self.patrol_random || self.patrol_min_leg.is_some() || self.patrol_max_leg.is_some() {
            config.patrol_random = true;
            config.patrol_seed = self.patrol_seed;
            config.patrol_min_leg = self.patrol_min_leg;
            config.patrol_max_leg = self.patrol_max_leg;
            if self.translation.is_none() {
                config.translation_mode = TranslationMode::Patrol;
            }
        }

        if let Some(translation) = self.translation {
            config.translation_mode = translation.into();
        }

        // 4. Rotation overrides
        if let Some(amp) = self.harmonic_amp {
            config.harmonic_amplitude = amp;
            if self.rotation.is_none() {
                config.rotation_mode = RotationMode::Harmonic;
            }
        }
        if let Some(period) = self.harmonic_period {
            config.harmonic_period = period;
            if self.rotation.is_none() {
                config.rotation_mode = RotationMode::Harmonic;
            }
        }
        if let Some(rev) = self.harmonic_reverse {
            config.harmonic_periodic_reverse = true;
            config.harmonic_reverse_interval = rev;
            if self.rotation.is_none() {
                config.rotation_mode = RotationMode::Harmonic;
            }
        }

        if let Some(angle) = self.wobble_angle {
            config.wobble_max_angle_deg = angle;
            if self.rotation.is_none() {
                config.rotation_mode = RotationMode::Wobble;
            }
        }
        if let Some(period) = self.wobble_period {
            config.wobble_period = period;
            if self.rotation.is_none() {
                config.rotation_mode = RotationMode::Wobble;
            }
        }

        if let Some(run_s) = self.spin_stop_run_s {
            config.spin_stop_run_s = run_s;
            if self.rotation.is_none() {
                config.rotation_mode = RotationMode::SpinStop;
            }
        }
        if let Some(hold_s) = self.spin_stop_hold_s {
            config.spin_stop_hold_s = hold_s;
            if self.rotation.is_none() {
                config.rotation_mode = RotationMode::SpinStop;
            }
        }

        if let Some(speed) = self.rot_speed {
            config.constant_speed = speed;
            config.harmonic_base_speed = speed;
            if self.rotation.is_none() && config.rotation_mode == RotationMode::Off {
                config.rotation_mode = RotationMode::Constant;
            }
        }

        if self.clockwise {
            config.clockwise = true;
            if self.rotation.is_none() && config.rotation_mode == RotationMode::Off {
                config.rotation_mode = RotationMode::Constant;
            }
        }

        if let Some(rotation) = self.rotation {
            config.rotation_mode = rotation.into();
        }

        // Keep translation phase centered at x=0 and mark startup reposition/clamp if requested
        config.translation_phase = config.patrol_span.max(0.5) * 0.5;
        if has_overrides || self.map.is_some() {
            config.pending_reposition = true;
            config.pending_map_clamp = true;
        }

        if self.baseline.is_some() {
            config.selected_map = MapSelection::FlatArena;
            config.distance = self.baseline_domain().map_or(5., |domain| domain.distance_m);
            config.pending_reposition = true;
            config.pending_map_clamp = true;
        }

        let ui_state = TestingUiState {
            drawer_open: !self.hide_ui && self.baseline.is_none(),
        };

        let mut benchmark = BenchmarkState::default();
        if let Some(duration) = self.benchmark {
            benchmark.target_duration = duration;
            benchmark.pending_auto_start = Some(duration);
            if self.auto_benchmark_fire {
                benchmark.auto_fire = true;
                benchmark.auto_exit = true;
                benchmark.warmup_remaining = self.benchmark_warmup.unwrap_or(3.0);
            }
        }

        (config, ui_state, benchmark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_help_renders_and_mentions_examples_and_options() {
        let mut cmd = SimulatorCli::command();
        let help = cmd.render_help().to_string();
        assert!(help.contains("--preset"));
        assert!(help.contains("5m-patrol-spin"));
        assert!(help.contains("--distance"));
        assert!(help.contains("--patrol-span"));
        assert!(help.contains("--rotation"));
        assert!(help.contains("--rot-speed"));
        assert!(help.contains("--cw"));
    }

    #[test]
    fn default_cli_preserves_match_arena_and_stationary_defaults() {
        let cli = SimulatorCli::try_parse_from(["daedalus"]).unwrap();
        assert!(!cli.has_test_overrides());
        let (cfg, ui, bench) = cli.build_testing_resources();
        assert_eq!(cfg.selected_map, MapSelection::MatchArena);
        assert_eq!(cfg.translation_mode, TranslationMode::Static);
        assert_eq!(cfg.rotation_mode, RotationMode::Off);
        assert_eq!(cfg.distance, 5.0);
        assert!(ui.drawer_open);
        assert_eq!(bench.pending_auto_start, None);
        assert!(!bench.auto_fire);
        assert!(!bench.auto_exit);
    }

    #[test]
    fn auto_benchmark_fire_enables_warmup_and_auto_exit() {
        let cli = SimulatorCli::try_parse_from([
            "daedalus",
            "--preset",
            "5m-spin",
            "--benchmark",
            "12",
            "--auto-benchmark-fire",
            "--benchmark-warmup",
            "2.5",
        ])
        .unwrap();
        let (_, _, bench) = cli.build_testing_resources();
        assert_eq!(bench.pending_auto_start, Some(12.0));
        assert!(bench.auto_fire);
        assert!(bench.auto_exit);
        assert_eq!(bench.warmup_remaining, 2.5);
    }

    #[test]
    fn preset_patrol_spin_with_speed_and_cw_override_works() {
        let cli = SimulatorCli::try_parse_from([
            "daedalus",
            "--preset",
            "5m-patrol-spin",
            "-w",
            "9.5",
            "--cw",
            "--hide-ui",
            "--benchmark",
            "15",
        ])
        .unwrap();

        let (cfg, ui, bench) = cli.build_testing_resources();
        assert_eq!(cfg.selected_map, MapSelection::FlatArena);
        assert_eq!(cfg.distance, 5.0);
        assert_eq!(cfg.translation_mode, TranslationMode::Patrol);
        assert_eq!(cfg.patrol_span, 5.0);
        assert_eq!(cfg.rotation_mode, RotationMode::Constant);
        assert_eq!(cfg.constant_speed, 9.5);
        assert!(cfg.clockwise);
        assert!(!ui.drawer_open);
        assert_eq!(bench.pending_auto_start, Some(15.0));
    }

    #[test]
    fn custom_cli_infers_flat_arena_patrol_and_harmonic_modes() {
        let cli = SimulatorCli::try_parse_from([
            "daedalus",
            "-d",
            "7.5",
            "--patrol-span",
            "4.0",
            "--patrol-speed",
            "2.0",
            "-w",
            "6.0",
            "--harmonic-amp",
            "3.5",
            "--harmonic-reverse",
            "2.5",
        ])
        .unwrap();

        let (cfg, _, _) = cli.build_testing_resources();
        assert_eq!(cfg.selected_map, MapSelection::FlatArena);
        assert_eq!(cfg.distance, 7.5);
        assert_eq!(cfg.translation_mode, TranslationMode::Patrol);
        assert_eq!(cfg.patrol_span, 4.0);
        assert_eq!(cfg.patrol_speed, 2.0);
        assert_eq!(cfg.rotation_mode, RotationMode::Harmonic);
        assert_eq!(cfg.harmonic_base_speed, 6.0);
        assert_eq!(cfg.harmonic_amplitude, 3.5);
        assert!(cfg.harmonic_periodic_reverse);
        assert_eq!(cfg.harmonic_reverse_interval, 2.5);
    }

    #[test]
    fn explicit_match_map_and_rotation_off_override_inferred_modes() {
        let cli = SimulatorCli::try_parse_from([
            "daedalus",
            "-m",
            "match",
            "-d",
            "8",
            "-w",
            "5",
            "-r",
            "off",
        ])
        .unwrap();

        let (cfg, _, _) = cli.build_testing_resources();
        assert_eq!(cfg.selected_map, MapSelection::MatchArena);
        assert_eq!(cfg.distance, 8.0);
        assert_eq!(cfg.rotation_mode, RotationMode::Off);
    }

    #[test]
    fn random_juke_and_own_patrol_accel_flags_parse_cleanly() {
        let cli = SimulatorCli::try_parse_from([
            "daedalus",
            "-d",
            "5",
            "--patrol-span",
            "2.0",
            "--patrol-speed",
            "2.2",
            "--patrol-random",
            "--patrol-seed",
            "123",
            "--patrol-min-leg",
            "0.6",
            "--patrol-max-leg",
            "1.7",
            "--own-patrol-span",
            "1.8",
            "--own-patrol-speed",
            "2.2",
            "--own-patrol-accel",
            "15.0",
            "--own-patrol-random",
            "--own-patrol-seed",
            "77",
        ])
        .unwrap();
        let (cfg, _, _) = cli.build_testing_resources();
        assert_eq!(cfg.translation_mode, TranslationMode::Patrol);
        assert!(cfg.patrol_random);
        assert_eq!(cfg.patrol_seed, 123);
        assert_eq!(cfg.patrol_min_leg, Some(0.6));
        assert_eq!(cfg.patrol_max_leg, Some(1.7));
        assert_eq!(cli.own_patrol_accel, Some(15.0));
        assert!(cli.own_patrol_random);
        assert_eq!(cli.own_patrol_seed, 77);
    }
}
