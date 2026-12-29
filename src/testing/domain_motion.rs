//! Observe-only domain randomization for the existing Talos capture path.
use bevy::prelude::*;
use clap::ValueEnum;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use serde::Serialize;
use std::f32::consts::TAU;
use super::baseline_motion::Profile;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DistanceBand { Near, Mid, Far, Extreme, ExtremeNear }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Wave {
    #[default]
    Harmonic,
    Trapezoid,
    BandlimitedRandom,
    AsymmetricTriangle,
    PauseReverse,
    Constant,
    FastReverse,
    HarmonicReverse,
    Wobble,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct Domain {
    pub band: DistanceBand,
    pub distance_m: f32,
    pub yaw_rad: f32,
    pub observer_speed_m_s: f32,
    pub accel_tau_s: f32,
    pub brake_tau_s: f32,
    pub phase_rad: f32,
    pub wave: Option<Wave>,
    pub frequency_hz: f32,
    pub base_rad_s: f32,
    pub amplitude_rad_s: f32,
    modulation_seed: u64,
    pub strafe_period_s: f32,
    pub strafe_speed_m_s: f32,
    pub arc_speed_m_s: f32,
    pub arc_turn_rad_s: f32,
    pub arc_reversal_s: f32,
    pub lateral_heading_rad: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage9_speed_band: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patrol_span_m: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patrol_speed_m_s: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patrol_heading_rad: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patrol_accel_m_s2: Option<f32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub patrol_random: bool,
}

impl Domain {
    pub(crate) fn new(seed: u64, band: DistanceBand, mobile: bool, wave: Option<Wave>) -> Self {
        let mut rng = StdRng::seed_from_u64(seed ^ 0x94d0_49bb_1331_11eb);
        let range = match band {
            DistanceBand::Near => 2.0..3.2,
            DistanceBand::Mid => 3.2..5.0,
            DistanceBand::Far => 5.0..6.8,
            DistanceBand::Extreme => 5.8..6.8,
            DistanceBand::ExtremeNear => 1.6..2.0,
        };
        let mut domain = Self {
            band,
            distance_m: rng.random_range(range),
            yaw_rad: rng.random_range(0.0..TAU),
            observer_speed_m_s: if mobile { rng.random_range(0.6..2.2) } else { 0. },
            accel_tau_s: rng.random_range(0.08..0.28),
            brake_tau_s: rng.random_range(0.08..0.28),
            phase_rad: rng.random_range(0.0..TAU),
            wave,
            frequency_hz: rng.random_range(0.35..1.80),
            base_rad_s: rng.random_range(2.5..5.5) * if rng.random::<bool>() { 1. } else { -1. },
            amplitude_rad_s: rng.random_range(1.4..4.0),
            modulation_seed: rng.random(),
            strafe_period_s: rng.random_range(0.6..1.8),
            strafe_speed_m_s: rng.random_range(1.2..3.4),
            arc_speed_m_s: rng.random_range(1.2..3.2),
            arc_turn_rad_s: rng.random_range(0.5..1.8),
            arc_reversal_s: rng.random_range(7.5..10.5),
            lateral_heading_rad: rng.random_range(-0.36..0.36),
            stage9_speed_band: None,
            patrol_span_m: None,
            patrol_speed_m_s: None,
            patrol_heading_rad: None,
            patrol_accel_m_s2: None,
            patrol_random: false,
        };
        // Reserve Stage 9 seed blocks without changing any earlier scenarios.
        if (730000..735000).contains(&seed) {
            let tier = (seed % 1000 / 100).min(2) as u8;
            let (low, cap) = [(2., 8.), (8., 14.), (14., 20.)][tier as usize];
            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            domain.base_rad_s = sign * if matches!(wave, Some(Wave::Constant | Wave::FastReverse)) {
                cap
            } else { (low + cap) * 0.5 };
            domain.amplitude_rad_s = (cap - low) * 0.5;
            domain.frequency_hz = rng.random_range(0.35..2.0);
            domain.accel_tau_s = rng.random_range(0.015..0.035);
            domain.brake_tau_s = rng.random_range(0.015..0.035);
            domain.stage9_speed_band = Some(tier);
        } else if (735000..736000).contains(&seed) {
            // Stage 14c large-amplitude variable-speed spin (amplitude 4.0..8.5 rad/s,
            // peak up to 21 rad/s) to cover wide-swing harmonic / reversing regimes like 13 +/- 7 rad/s.
            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            let amp = rng.random_range(4.0_f32..8.5_f32);
            let base = rng.random_range((amp + 1.5).max(6.0)..(21.0 - amp).max(amp + 2.0));
            domain.base_rad_s = sign * base;
            domain.amplitude_rad_s = amp;
            domain.frequency_hz = rng.random_range(0.35..1.25);
            domain.accel_tau_s = rng.random_range(0.015..0.035);
            domain.brake_tau_s = rng.random_range(0.015..0.035);
            domain.stage9_speed_band = Some(2);
        } else if (736000..737000).contains(&seed) {
            // Stage 18 high-amplitude wide-period variable-speed spin:
            // uniform period T in [1.3, 2.8] s (f in [0.357, 0.769] Hz), amp 4.0..8.5, peak <= 21 rad/s.
            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            let amp = rng.random_range(4.0_f32..8.5_f32);
            let base = rng.random_range((amp + 1.5).max(6.0)..(21.0 - amp).max(amp + 2.0));
            let period_s = rng.random_range(1.3_f32..2.8_f32);
            domain.base_rad_s = sign * base;
            domain.amplitude_rad_s = amp;
            domain.frequency_hz = 1.0 / period_s;
            domain.accel_tau_s = rng.random_range(0.015..0.035);
            domain.brake_tau_s = rng.random_range(0.015..0.035);
            domain.stage9_speed_band = Some(2);
        } else if (738000..738500).contains(&seed) {
            // Stage 25 high-frequency high-amplitude variable-speed spin:
            // T in [0.92, 1.38] s (f in [0.725, 1.087] Hz), amp 4.0..8.5, peak <= 21 rad/s.
            // Keeps T=0.85s (1.18 Hz) and T=3.2/4.0s strictly OOD.
            if (seed % 4) == 0 {
                domain.distance_m = rng.random_range(0.95_f32..1.85_f32);
            }
            let sign = if (seed & 1) == 0 { 1. } else { -1. };
            let amp = rng.random_range(4.0_f32..8.5_f32);
            let base = rng.random_range((amp + 1.5).max(6.0)..(21.0 - amp).max(amp + 2.0));
            let period_s = rng.random_range(0.92_f32..1.38_f32);
            domain.base_rad_s = sign * base;
            domain.amplitude_rad_s = amp;
            domain.frequency_hz = 1.0 / period_s;
            domain.accel_tau_s = rng.random_range(0.015..0.035);
            domain.brake_tau_s = rng.random_range(0.015..0.035);
            domain.stage9_speed_band = Some(2);
        } else if (739000..739500).contains(&seed) {
            // Stage 25 post-R3(d) ultra-close (0.92..1.85 m) and mid-near (1.85..3.60 m)
            // full-modal capture covering hi-amp/mid-amp harmonic, reversal, patrol+harmonic,
            // and constant-spin guards.
            let is_ultra_close = seed < 739300;
            domain.distance_m = if is_ultra_close {
                rng.random_range(0.92_f32..1.85_f32)
            } else {
                rng.random_range(1.85_f32..3.60_f32)
            };
            let sign = if (seed & 1) == 0 { 1. } else { -1. };
            if matches!(wave, Some(Wave::Constant)) {
                domain.base_rad_s = sign * rng.random_range(3.0_f32..20.5_f32);
                domain.amplitude_rad_s = 0.0;
                domain.stage9_speed_band = Some(2);
            } else if (seed % 10) < 5 {
                let amp = rng.random_range(4.0_f32..8.5_f32);
                let base = rng.random_range((amp + 1.5).max(6.0)..(21.0 - amp).max(amp + 2.0));
                let period_s = rng.random_range(0.95_f32..2.80_f32);
                domain.base_rad_s = sign * base;
                domain.amplitude_rad_s = amp;
                domain.frequency_hz = 1.0 / period_s;
                domain.stage9_speed_band = Some(2);
            } else {
                let amp = rng.random_range(1.8_f32..4.8_f32);
                let base = rng.random_range((amp + 1.0).max(3.0)..8.5_f32);
                let period_s = rng.random_range(1.05_f32..2.80_f32);
                domain.base_rad_s = sign * base;
                domain.amplitude_rad_s = amp;
                domain.frequency_hz = 1.0 / period_s;
                domain.stage9_speed_band = Some(1);
                if (seed % 10) >= 7 {
                    let max_span = (domain.distance_m * 1.45).clamp(1.8, 4.2);
                    let span = rng.random_range(1.6_f32..max_span);
                    let speed = rng.random_range(1.0_f32..1.75_f32);
                    let heading = if is_ultra_close {
                        0.0
                    } else {
                        let max_sin = ((domain.distance_m - 1.40) / (0.5 * span)).clamp(0.0, 0.25);
                        let mh = max_sin.asin().min(0.25);
                        rng.random_range(-mh..=mh)
                    };
                    domain.patrol_span_m = Some(span);
                    domain.patrol_speed_m_s = Some(speed);
                    domain.patrol_heading_rad = Some(heading);
                    domain.patrol_accel_m_s2 = Some(rng.random_range(24.0_f32..55.0_f32));
                }
            }
            domain.accel_tau_s = rng.random_range(0.015..0.04);
            domain.brake_tau_s = rng.random_range(0.015..0.04);
        } else if (740000..740100).contains(&seed) {
            // Stage 29 (EGADLT26) ultra-fast full-spectrum variable-speed spin:
            // T in [0.48, 0.95] s (f in [1.053, 2.083] Hz), amp 3.0..7.5, peak <= 21 rad/s,
            // covering 1m / 2-3m / 5m while holding out T = 0.45 s for strict extrapolation.
            if (seed % 5) == 0 {
                domain.distance_m = rng.random_range(0.95_f32..1.85_f32);
            } else if (seed % 5) == 1 {
                domain.distance_m = rng.random_range(1.85_f32..3.50_f32);
            }
            let sign = if (seed & 1) == 0 { 1. } else { -1. };
            let amp = rng.random_range(3.0_f32..7.5_f32);
            let base = rng.random_range((amp + 1.5).max(6.0)..(21.0 - amp).max(amp + 2.0));
            let period_s = rng.random_range(0.48_f32..0.95_f32);
            domain.base_rad_s = sign * base;
            domain.amplitude_rad_s = amp;
            domain.frequency_hz = 1.0 / period_s;
            domain.accel_tau_s = rng.random_range(0.010..0.025);
            domain.brake_tau_s = rng.random_range(0.010..0.025);
            domain.stage9_speed_band = Some(2);
        } else if (740100..740200).contains(&seed) {
            // Stage 29 (EGADLT26) ultra-slow full-spectrum variable-speed spin:
            // T in [2.70, 5.30] s (f in [0.189, 0.370] Hz), amp 2.5..7.5, peak <= 21 rad/s,
            // static & patrol+harmonic, holding out T = 5.50 s for strict extrapolation.
            if (seed % 5) == 0 {
                domain.distance_m = rng.random_range(0.95_f32..1.85_f32);
            } else if (seed % 5) == 1 {
                domain.distance_m = rng.random_range(1.85_f32..3.50_f32);
            }
            let sign = if (seed & 1) == 0 { 1. } else { -1. };
            let amp = rng.random_range(2.5_f32..7.5_f32);
            let base = rng.random_range((amp + 1.2).max(4.5)..(21.0 - amp).max(amp + 2.0));
            let period_s = rng.random_range(2.70_f32..5.30_f32);
            domain.base_rad_s = sign * base;
            domain.amplitude_rad_s = amp;
            domain.frequency_hz = 1.0 / period_s;
            if (seed % 4) == 3 && domain.distance_m >= 2.2 {
                let max_span = (domain.distance_m * 1.40).clamp(2.2, 5.4);
                let span = rng.random_range(2.0_f32..max_span);
                let speed = rng.random_range(1.2_f32..2.2_f32);
                let max_sin = ((domain.distance_m - 1.50) / (0.5 * span)).clamp(0.0, 0.25);
                let mh = max_sin.asin().min(0.25);
                domain.patrol_span_m = Some(span);
                domain.patrol_speed_m_s = Some(speed);
                domain.patrol_heading_rad = Some(rng.random_range(-mh..=mh));
                domain.patrol_accel_m_s2 = Some(rng.random_range(24.0_f32..55.0_f32));
            }
            domain.accel_tau_s = rng.random_range(0.015..0.035);
            domain.brake_tau_s = rng.random_range(0.015..0.035);
            domain.stage9_speed_band = Some(2);
        } else if (836900..836950).contains(&seed) {
            // Stage 24 low-to-mid direct-rate variable-speed spin:
            // base 2.5..7.0 rad/s, amp 1.5..4.5 rad/s, T in [1.25, 2.8] s (keeps T=1.15/3.2 strictly OOD).
            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            let amp = rng.random_range(1.5_f32..4.5_f32);
            let base = rng.random_range((amp + 0.8).max(2.5)..7.0_f32);
            let period_s = rng.random_range(1.25_f32..2.8_f32);
            domain.base_rad_s = sign * base;
            domain.amplitude_rad_s = amp;
            domain.frequency_hz = 1.0 / period_s;
            domain.accel_tau_s = rng.random_range(0.015..0.04);
            domain.brake_tau_s = rng.random_range(0.015..0.04);
            domain.stage9_speed_band = Some(1);
        } else if (836000..837000).contains(&seed) {
            // Stage 18 mid-speed / patrol+harmonic wide-period variable-speed spin:
            // uniform period T in [1.3, 2.8] s, amp 2.0..4.5, base 3.0..7.5 rad/s.
            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            let amp = rng.random_range(2.0_f32..4.5_f32);
            let base = rng.random_range(3.0_f32..7.5_f32);
            let period_s = rng.random_range(1.3_f32..2.8_f32);
            domain.base_rad_s = sign * base;
            domain.amplitude_rad_s = amp;
            domain.frequency_hz = 1.0 / period_s;
            domain.accel_tau_s = rng.random_range(0.06..0.20);
            domain.brake_tau_s = rng.random_range(0.06..0.20);
            domain.stage9_speed_band = Some(1);
        } else if (936000..937000).contains(&seed) {
            // Stage 24 domain-randomized periodic patrol corridor (arbitrary span/speed/heading/accel)
            // freely composable with none/constant/harmonic/harmonic-reverse/wobble rotation.
            let max_span = (domain.distance_m * 1.70).clamp(3.2, 6.8);
            let span = rng.random_range(2.6_f32..max_span);
            let speed_lo = (span / 4.4).clamp(1.0, 1.8);
            let speed_hi = (span / 1.4).clamp(speed_lo + 0.3, 2.5);
            let speed = rng.random_range(speed_lo..speed_hi);
            let max_sin = ((domain.distance_m - 1.65) / (0.5 * span)).clamp(0.0, 0.435);
            let max_heading = max_sin.asin().min(0.45);
            let heading = rng.random_range(-max_heading..=max_heading);
            let accel = if (seed & 2) == 0 {
                rng.random_range(34.0_f32..65.0_f32)
            } else {
                rng.random_range(14.0_f32..34.0_f32)
            };
            domain.patrol_span_m = Some(span);
            domain.patrol_speed_m_s = Some(speed);
            domain.patrol_heading_rad = Some(heading);
            domain.patrol_accel_m_s2 = Some(accel);

            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            if matches!(wave, Some(Wave::Constant)) {
                domain.base_rad_s = sign * rng.random_range(3.5_f32..18.0_f32);
                domain.amplitude_rad_s = 0.0;
            } else {
                let amp = rng.random_range(1.8_f32..4.8_f32);
                let base = rng.random_range((amp + 1.0).max(3.0)..8.5_f32);
                let period_s = rng.random_range(1.25_f32..2.8_f32);
                domain.base_rad_s = sign * base;
                domain.amplitude_rad_s = amp;
                domain.frequency_hz = 1.0 / period_s;
            }
            domain.accel_tau_s = rng.random_range(0.015..0.04);
            domain.brake_tau_s = rng.random_range(0.015..0.04);
            domain.stage9_speed_band = Some(1);
        } else if (937000..937100).contains(&seed) {
            // Stage 24 aperiodic / single-bounce ultra-long straight cruise guard (n_turns <= 1 in 10 s).
            let span = 16.0_f32;
            let speed = rng.random_range(1.0_f32..2.0_f32);
            let max_sin = ((domain.distance_m - 1.65) / (0.5 * span)).clamp(0.0, 0.18);
            let heading = rng.random_range(-max_sin.asin()..=max_sin.asin());
            domain.patrol_span_m = Some(span);
            domain.patrol_speed_m_s = Some(speed);
            domain.patrol_heading_rad = Some(heading);
            domain.patrol_accel_m_s2 = Some(36.0);
            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            domain.base_rad_s = sign * rng.random_range(4.0_f32..14.0_f32);
            domain.amplitude_rad_s = 0.0;
            domain.stage9_speed_band = Some(1);
        } else if (938000..938100).contains(&seed) {
            // Stage 28 short-span periodic juke corridor (t_half in [0.45, 1.25] s, span in [0.85, 2.35] m)
            // composable with none/constant/harmonic/wobble rotation.
            let span = rng.random_range(0.85_f32..2.35_f32);
            let speed_lo = (span / 1.25).clamp(1.45, 2.3);
            let speed_hi = (span / 0.45).clamp(speed_lo + 0.25, 2.85);
            let speed = rng.random_range(speed_lo..speed_hi);
            let max_sin = ((domain.distance_m - 1.50) / (0.5 * span)).clamp(0.0, 0.30);
            let max_heading = max_sin.asin().min(0.30);
            let heading = rng.random_range(-max_heading..=max_heading);
            let accel = if (seed & 2) == 0 {
                rng.random_range(45.0_f32..80.0_f32)
            } else {
                rng.random_range(24.0_f32..48.0_f32)
            };
            domain.patrol_span_m = Some(span);
            domain.patrol_speed_m_s = Some(speed);
            domain.patrol_heading_rad = Some(heading);
            domain.patrol_accel_m_s2 = Some(accel);
            domain.patrol_random = false;

            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            if matches!(wave, Some(Wave::Constant)) {
                domain.base_rad_s = sign * rng.random_range(4.0_f32..16.0_f32);
                domain.amplitude_rad_s = 0.0;
            } else {
                let amp = rng.random_range(2.0_f32..5.5_f32);
                let base = rng.random_range((amp + 1.0).max(3.5)..9.5_f32);
                let period_s = rng.random_range(1.25_f32..2.6_f32);
                domain.base_rad_s = sign * base;
                domain.amplitude_rad_s = amp;
                domain.frequency_hz = 1.0 / period_s;
            }
            domain.accel_tau_s = rng.random_range(0.015..0.04);
            domain.brake_tau_s = rng.random_range(0.015..0.04);
            domain.stage9_speed_band = Some(1);
        } else if (938100..938200).contains(&seed) {
            // Stage 28 aperiodic random narrow-corridor ADAD juke (span in [1.0, 2.6] m, speed in [1.5, 2.75] m/s)
            let span = rng.random_range(1.00_f32..2.60_f32);
            let speed = rng.random_range(1.50_f32..2.75_f32);
            let max_sin = ((domain.distance_m - 1.50) / (0.5 * span)).clamp(0.0, 0.25);
            let max_heading = max_sin.asin().min(0.25);
            let heading = rng.random_range(-max_heading..=max_heading);
            let accel = rng.random_range(35.0_f32..80.0_f32);
            domain.patrol_span_m = Some(span);
            domain.patrol_speed_m_s = Some(speed);
            domain.patrol_heading_rad = Some(heading);
            domain.patrol_accel_m_s2 = Some(accel);
            domain.patrol_random = true;

            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            if matches!(wave, Some(Wave::Constant)) {
                domain.base_rad_s = sign * rng.random_range(4.0_f32..16.0_f32);
                domain.amplitude_rad_s = 0.0;
            } else {
                let amp = rng.random_range(2.0_f32..5.0_f32);
                let base = rng.random_range((amp + 1.0).max(3.5)..9.0_f32);
                let period_s = rng.random_range(1.3_f32..2.6_f32);
                domain.base_rad_s = sign * base;
                domain.amplitude_rad_s = amp;
                domain.frequency_hz = 1.0 / period_s;
            }
            domain.accel_tau_s = rng.random_range(0.015..0.04);
            domain.brake_tau_s = rng.random_range(0.015..0.04);
            domain.stage9_speed_band = Some(1);
        } else if (938200..938250).contains(&seed) {
            // Stage 28 high-speed wide periodic patrol (span in [3.6, 6.2] m, speed in [2.35, 3.25] m/s)
            let max_span = (domain.distance_m * 1.50).clamp(3.8, 6.2);
            let span = rng.random_range(3.6_f32..max_span);
            let speed = rng.random_range(2.35_f32..3.25_f32);
            let max_sin = ((domain.distance_m - 1.65) / (0.5 * span)).clamp(0.0, 0.30);
            let max_heading = max_sin.asin().min(0.30);
            let heading = rng.random_range(-max_heading..=max_heading);
            let accel = rng.random_range(35.0_f32..80.0_f32);
            domain.patrol_span_m = Some(span);
            domain.patrol_speed_m_s = Some(speed);
            domain.patrol_heading_rad = Some(heading);
            domain.patrol_accel_m_s2 = Some(accel);
            domain.patrol_random = false;

            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            if matches!(wave, Some(Wave::Constant)) {
                domain.base_rad_s = sign * rng.random_range(4.0_f32..16.0_f32);
                domain.amplitude_rad_s = 0.0;
            } else {
                let amp = rng.random_range(2.0_f32..5.0_f32);
                let base = rng.random_range((amp + 1.0).max(3.5)..9.0_f32);
                let period_s = rng.random_range(1.3_f32..2.6_f32);
                domain.base_rad_s = sign * base;
                domain.amplitude_rad_s = amp;
                domain.frequency_hz = 1.0 / period_s;
            }
            domain.accel_tau_s = rng.random_range(0.015..0.04);
            domain.brake_tau_s = rng.random_range(0.015..0.04);
            domain.stage9_speed_band = Some(1);
        } else if (938250..938300).contains(&seed) {
            // Stage 28 near/mid-range crisp short-span periodic juke (d in [2.2, 3.8] m, span in [1.1, 2.2] m)
            domain.distance_m = rng.random_range(2.2_f32..3.8_f32);
            let span = rng.random_range(1.10_f32..2.20_f32);
            let speed = rng.random_range(1.75_f32..2.65_f32);
            let max_sin = ((domain.distance_m - 1.40) / (0.5 * span)).clamp(0.0, 0.20);
            let max_heading = max_sin.asin().min(0.20);
            let heading = rng.random_range(-max_heading..=max_heading);
            let accel = rng.random_range(35.0_f32..80.0_f32);
            domain.patrol_span_m = Some(span);
            domain.patrol_speed_m_s = Some(speed);
            domain.patrol_heading_rad = Some(heading);
            domain.patrol_accel_m_s2 = Some(accel);
            domain.patrol_random = false;

            let sign = if domain.base_rad_s < 0. { -1. } else { 1. };
            if matches!(wave, Some(Wave::Constant)) {
                domain.base_rad_s = sign * rng.random_range(4.0_f32..15.0_f32);
                domain.amplitude_rad_s = 0.0;
            } else {
                let amp = rng.random_range(2.0_f32..5.5_f32);
                let base = rng.random_range((amp + 1.0).max(3.5)..10.0_f32);
                let period_s = rng.random_range(1.3_f32..2.4_f32);
                domain.base_rad_s = sign * base;
                domain.amplitude_rad_s = amp;
                domain.frequency_hz = 1.0 / period_s;
            }
            domain.accel_tau_s = rng.random_range(0.015..0.04);
            domain.brake_tau_s = rng.random_range(0.015..0.04);
            domain.stage9_speed_band = Some(1);
        }
        if matches!(wave, Some(Wave::Wobble)) {
            // Bounded non-spinning chassis oscillation (+/-20..45 deg, T in [1.4, 2.6] s),
            // zero mean angular velocity, peak |w| in ~[0.85, 3.5] rad/s.
            let wobble_angle_rad = rng.random_range(0.35_f32..0.78_f32);
            let period_s = rng.random_range(1.4_f32..2.6_f32);
            domain.base_rad_s = 0.0;
            domain.frequency_hz = 1.0 / period_s;
            domain.amplitude_rad_s = wobble_angle_rad * TAU * domain.frequency_hz;
        }
        domain
    }

    pub(crate) fn observer_velocity(self, t: f32) -> Vec3 {
        Vec3::X * (self.observer_speed_m_s * (1.75 * t).cos())
    }

    pub(crate) fn rate(self, t: f32) -> Option<f32> {
        let phase = self.frequency_hz * t + self.phase_rad / TAU;
        let cycle = phase.fract();
        let envelope = match self.wave? {
            Wave::Constant => return Some(self.base_rad_s),
            Wave::FastReverse => {
                // Smooth crossing with no dwell at zero, independent of frame rate.
                return Some(self.base_rad_s * (9. * (TAU * cycle).sin()).tanh());
            }
            Wave::Harmonic => (TAU * cycle).sin(),
            Wave::Trapezoid => (6. * (0.5 - (2. * cycle - 1.).abs())).clamp(-1., 1.),
            Wave::AsymmetricTriangle => {
                let peak = if self.modulation_seed & 1 == 0 { 0.20 } else { 0.80 };
                if cycle < peak { 2. * cycle / peak - 1. }
                else { 1. - 2. * (cycle - peak) / (1. - peak) }
            }
            Wave::BandlimitedRandom => {
                let step = phase.floor() as u64;
                let mut rng = StdRng::seed_from_u64(self.modulation_seed ^ step);
                let mut next = StdRng::seed_from_u64(self.modulation_seed ^ (step + 1));
                let a: f32 = rng.random_range(-1.0..1.0);
                let b: f32 = next.random_range(-1.0..1.0);
                let smooth = cycle * cycle * (3. - 2. * cycle);
                a + (b - a) * smooth
            }
            Wave::PauseReverse => {
                let half = (phase * 2.).floor();
                let sub = (phase * 2.).fract();
                let direction = if half % 2. == 0. { 1. } else { -1. };
                return Some(direction * self.base_rad_s * ((sub - 0.2) * 4.).clamp(0., 1.)
                            * ((1. - sub) * 5.).clamp(0., 1.));
            }
            Wave::HarmonicReverse => {
                // Domain-randomized harmonic-modulated periodic sign reversal:
                // reversal interval in [1.8, 3.6] s, independent of harmonic period & phase.
                let u_int = ((self.modulation_seed >> 8) & 0xFFFF) as f32 / 65535.0;
                let u_ph = ((self.modulation_seed >> 24) & 0xFFFF) as f32 / 65535.0;
                let rev_interval_s = 1.8 + 1.8 * u_int;
                let cycle_rev = 2.0 * rev_interval_s;
                let t_mod = (t + u_ph * cycle_rev).rem_euclid(cycle_rev);
                let flip = if t_mod < rev_interval_s { 1.0 } else { -1.0 };
                let sign = if self.base_rad_s < 0. { -1. } else { 1. };
                let speed = (self.base_rad_s.abs() + self.amplitude_rad_s * (TAU * cycle).sin()).max(0.0);
                return Some(sign * flip * speed);
            }
            Wave::Wobble => {
                return Some(self.amplitude_rad_s * (TAU * cycle).cos());
            }
        };
        Some(self.base_rad_s + self.amplitude_rad_s * envelope)
    }

    pub(crate) fn uses_strafe(self, profile: Profile) -> bool {
        matches!(profile, Profile::PeriodicStrafe | Profile::AsymmetricStrafeSpin) ||
            (matches!(profile, Profile::EvasiveCombined | Profile::ExtremeRangeCombined) &&
             self.modulation_seed & 1 == 0)
    }

    pub(crate) fn maneuver(self, profile: Profile, t: f32) -> Option<Vec2> {
        if self.stage9_speed_band.is_some() && profile == Profile::StartStopReversal {
            let phase = (t / 1.4).fract();
            let sign = if (t / 1.4).floor() % 2. == 0. { 1. } else { -1. };
            let speed = if (0.18..0.57).contains(&phase) { sign * 2.4 } else { 0. };
            return Some(speed * Vec2::new(1., self.lateral_heading_rad * 0.25));
        }
        if self.uses_strafe(profile) {
            let phase = t / self.strafe_period_s + self.phase_rad / TAU;
            let cycle = phase.fract();
            let demand = if profile == Profile::AsymmetricStrafeSpin {
                let peak = if self.modulation_seed & 2 == 0 { 0.22 } else { 0.78 };
                if cycle < peak { 2. * cycle / peak - 1. }
                else { 1. - 2. * (cycle - peak) / (1. - peak) }
            } else {
                let wave = (TAU * cycle).sin();
                if self.modulation_seed & 2 == 0 { wave } else { (1.8 * wave).clamp(-1., 1.) }
            };
            let (sin, cos) = self.lateral_heading_rad.sin_cos();
            let startup = -(-t / self.accel_tau_s).exp_m1();
            return Some(startup * self.strafe_speed_m_s * demand * Vec2::new(cos, sin));
        }
        if matches!(profile, Profile::OrbitArc | Profile::EvasiveCombined | Profile::ExtremeRangeCombined) {
            let turn = (2. * self.arc_reversal_s - t).min(t) * self.arc_turn_rad_s + self.phase_rad;
            let (sin, cos) = turn.sin_cos();
            return Some(self.arc_speed_m_s * Vec2::new(cos, sin));
        }
        None
    }

    pub(crate) fn strafe_acceleration(self) -> f32 {
        // The visible target follows a scripted velocity curve. Its braking
        // envelope must admit the steepest allowed trapezoidal/triangular
        // speed slope, including the shorter side of an asymmetric cycle.
        let response = (0.08 / self.brake_tau_s).clamp(0.28, 1.);
        (18. + response) * self.strafe_speed_m_s / self.strafe_period_s
    }

    pub(crate) fn event_times(self, profile: Profile, seconds: f32) -> Vec<f32> {
        if self.stage9_speed_band.is_some() {
            if profile == Profile::StartStopReversal {
                return (0..((seconds / 1.4) as usize + 1)).flat_map(|i|
                    [1.4 * (i as f32 + 0.18), 1.4 * (i as f32 + 0.57)])
                    .filter(|t| *t < seconds).collect();
            }
            if self.wave == Some(Wave::FastReverse) {
                return (1..(seconds * self.frequency_hz * 2. + 3.) as usize)
                    .map(|i| (i as f32 * 0.5 - self.phase_rad / TAU) / self.frequency_hz)
                    .filter(|t| *t > 0. && *t < seconds).collect();
            }
            if self.wave == Some(Wave::HarmonicReverse) {
                let u_int = ((self.modulation_seed >> 8) & 0xFFFF) as f32 / 65535.0;
                let u_ph = ((self.modulation_seed >> 24) & 0xFFFF) as f32 / 65535.0;
                let rev_interval_s = 1.8 + 1.8 * u_int;
                let phase_offset_s = u_ph * 2.0 * rev_interval_s;
                return (0..((seconds / rev_interval_s) as usize + 4))
                    .map(|i| i as f32 * rev_interval_s - phase_offset_s)
                    .filter(|t| *t > 0. && *t < seconds).collect();
            }
        }
        if self.uses_strafe(profile) {
            let mut times = vec![0.];
            let period = self.strafe_period_s;
            let offset = self.phase_rad / TAU;
            let peak = if profile == Profile::AsymmetricStrafeSpin {
                if self.modulation_seed & 2 == 0 { 0.22 } else { 0.78 }
            } else { 0.5 };
            let phase = if profile == Profile::AsymmetricStrafeSpin { 0.5 * peak } else { 0. };
            for cycle in 0..((seconds / period) as usize + 3) {
                for crossing in [phase, phase + 0.5] {
                    let event = (cycle as f32 + crossing - offset) * period;
                    if event > 0. && event < seconds { times.push(event); }
                }
            }
            return times;
        }
        if matches!(profile, Profile::OrbitArc | Profile::EvasiveCombined | Profile::ExtremeRangeCombined) {
            return vec![0., self.arc_reversal_s];
        }
        Vec::new()
    }

    pub(crate) fn smooth(self, speed: f32, requested: f32, dt: f32) -> f32 {
        let time = if requested.abs() < speed.abs() { self.brake_tau_s } else { self.accel_tau_s };
        speed + (requested - speed) * -(-dt / time).exp_m1()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage9_rates_cover_bands_and_cross_zero_without_dwell() {
        let bounds = [(2., 8.), (8., 14.), (14., 20.)];
        for (tier, (low, high)) in bounds.into_iter().enumerate() {
            for wave in [Wave::Constant, Wave::Harmonic, Wave::Trapezoid,
                         Wave::AsymmetricTriangle, Wave::BandlimitedRandom] {
                let motion = Domain::new(730000 + 100 * tier as u64, DistanceBand::Mid, false, Some(wave));
                for tick in 0..2160 {
                    let speed = motion.rate(tick as f32 / 120.).unwrap().abs();
                    assert!((low - 1e-5..=high + 1e-5).contains(&speed));
                }
            }
        }
        let motion = Domain::new(733200, DistanceBand::Mid, false, Some(Wave::FastReverse));
        let mut near_zero = 0;
        let mut peak = 0;
        for tick in 0..2160 {
            let value = motion.rate(tick as f32 / 120.).unwrap().abs();
            near_zero += usize::from(value < 1.);
            peak += usize::from(value > 19.9);
        }
        assert!(near_zero < 100 && peak > 500);
        let motion = Domain::new(730007, DistanceBand::Mid, false, None);
        assert_eq!(motion.maneuver(Profile::StartStopReversal, 0.), Some(Vec2::ZERO));
        assert!(motion.maneuver(Profile::StartStopReversal, 0.35).unwrap().length() >= 2.4);
        assert_eq!(motion.maneuver(Profile::StartStopReversal, 1.), Some(Vec2::ZERO));
    }

    #[test]
    fn distance_bands_and_observer_motion_are_independent() {
        for (band, low, high) in [(DistanceBand::Near, 2., 3.2), (DistanceBand::Mid, 3.2, 5.),
            (DistanceBand::Far, 5., 6.8), (DistanceBand::Extreme, 5.8, 6.8)] {
            for seed in 0..64 {
                let a = Domain::new(seed, band, false, None);
                let b = Domain::new(seed, band, true, Some(Wave::BandlimitedRandom));
                assert_eq!(a.distance_m, b.distance_m);
                assert!((low..high).contains(&b.distance_m) && (0.0..TAU).contains(&b.yaw_rad));
                assert_eq!(a.observer_velocity(0.), Vec3::ZERO);
                assert!((0.6..2.2).contains(&b.observer_velocity(0.).length()));
                assert!(b.observer_velocity(2.).x < 0.);
                assert_eq!(b.rate(1.), b.rate(1.));
            }
        }
    }

    #[test]
    fn all_waveforms_are_bounded_and_triangle_is_asymmetric() {
        for wave in [Wave::Harmonic, Wave::Trapezoid, Wave::BandlimitedRandom, Wave::AsymmetricTriangle] {
            let domain = Domain::new(57, DistanceBand::Far, true, Some(wave));
            let samples = (0..2000).map(|i| domain.rate(i as f32 * 0.01).unwrap());
            assert!(samples.clone().all(|w| (w - domain.base_rad_s).abs() <= domain.amplitude_rad_s + 1e-5));
            if wave == Wave::AsymmetricTriangle {
                let slopes = samples.clone().zip(samples.skip(1)).map(|(a,b)| b-a).collect::<Vec<_>>();
                let falling = slopes.iter().copied().fold(0_f32, f32::min);
                let rising = slopes.iter().copied().fold(0_f32, f32::max);
                assert!((rising / -falling - 1.).abs() > 0.5);
            }
        }
    }

    #[test]
    fn stage7_motion_draws_bounded_commands_and_a_continuous_arc_reversal() {
        for seed in 0..64 {
            let domain = Domain::new(seed, DistanceBand::ExtremeNear, true, Some(Wave::PauseReverse));
            assert!((1.6..2.0).contains(&domain.distance_m));
            assert!((0.6..1.8).contains(&domain.strafe_period_s));
            assert!((1.2..3.4).contains(&domain.strafe_speed_m_s));
            let t = domain.arc_reversal_s;
            let arc = |t| domain.maneuver(Profile::OrbitArc, t).unwrap();
            assert!((1.199..3.201).contains(&arc(t).length()));
            assert!(arc(t - 0.01).distance(arc(t + 0.01)) < 1e-4);
            assert!(arc(t).distance(arc(t + 0.15)) > 0.05);
            let events = domain.event_times(Profile::PeriodicStrafe, 18.);
            assert!(events.len() > 16 && events.windows(2).all(|w| w[0] < w[1]));
            let samples: Vec<_> = (0..200).map(|i| domain.rate(i as f32 / 100.).unwrap()).collect();
            assert!(samples.iter().any(|w| w.abs() < 0.01));
            assert!(samples.iter().any(|w| *w < -1.) && samples.iter().any(|w| *w > 1.));
        }
    }

    #[test]
    fn harmonic_reverse_and_wobble_are_bounded_and_deterministic() {
        for seed in 836700..836716 {
            let hr = Domain::new(seed, DistanceBand::Mid, false, Some(Wave::HarmonicReverse));
            let hr2 = Domain::new(seed, DistanceBand::Mid, false, Some(Wave::HarmonicReverse));
            assert_eq!(hr.rate(1.23), hr2.rate(1.23));
            let samples: Vec<f32> = (0..1200).map(|i| hr.rate(i as f32 * 0.01).unwrap()).collect();
            let max_allowed = hr.base_rad_s.abs() + hr.amplitude_rad_s + 1e-4;
            assert!(samples.iter().all(|w| w.abs() <= max_allowed));
            assert!(samples.iter().any(|w| *w > 2.0) && samples.iter().any(|w| *w < -2.0));
            // Must exhibit harmonic modulation (not a flat constant square wave)
            let pos: Vec<f32> = samples.iter().copied().filter(|w| *w > 0.5).collect();
            let p_min = pos.iter().copied().fold(f32::INFINITY, f32::min);
            let p_max = pos.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            assert!(p_max - p_min > 1.5, "seed={seed} lacks harmonic modulation: {p_min}..{p_max}");
        }
        for seed in 836800..836816 {
            let wb = Domain::new(seed, DistanceBand::Mid, false, Some(Wave::Wobble));
            assert_eq!(wb.base_rad_s, 0.0);
            let dt = 0.005_f32;
            let period = 1.0 / wb.frequency_hz;
            let steps = (period / dt).round() as usize;
            let mut integral = 0.0_f32;
            let mut max_w = 0.0_f32;
            for i in 0..steps {
                let w = wb.rate(i as f32 * dt).unwrap();
                integral += w * dt;
                max_w = max_w.max(w.abs());
            }
            assert!(max_w >= 0.8 && max_w <= 3.6, "seed={seed} max_w={max_w}");
            assert!(integral.abs() < 0.05, "seed={seed} net drift over 1 period={integral}");
        }
    }

    #[test]
    fn stage24_patrol_corridor_and_straight_guard_are_safe_and_diverse() {
        let mut min_span = f32::INFINITY;
        let mut max_span = 0.0_f32;
        for seed in 936000..936024 {
            let band = [DistanceBand::Near, DistanceBand::Mid, DistanceBand::Far][(seed % 3) as usize];
            let dom = Domain::new(seed, band, false, Some(Wave::Harmonic));
            let span = dom.patrol_span_m.expect("patrol_span_m");
            let speed = dom.patrol_speed_m_s.expect("patrol_speed_m_s");
            let heading = dom.patrol_heading_rad.expect("patrol_heading_rad");
            let accel = dom.patrol_accel_m_s2.expect("patrol_accel_m_s2");
            assert!((2.6..=6.81).contains(&span), "seed={seed} span={span}");
            assert!((1.0..=2.51).contains(&speed), "seed={seed} speed={speed}");
            assert!(heading.abs() <= 0.451, "seed={seed} heading={heading}");
            assert!((14.0..=65.1).contains(&accel), "seed={seed} accel={accel}");
            let closest_z = dom.distance_m - 0.5 * span * heading.sin().abs();
            assert!(closest_z >= 1.55, "seed={seed} closest_z={closest_z}");
            let t_half = span / speed;
            assert!((1.3..=4.6).contains(&t_half), "seed={seed} t_half={t_half}");
            min_span = min_span.min(span);
            max_span = max_span.max(span);
        }
        assert!(max_span - min_span > 2.0, "insufficient span diversity: {min_span}..{max_span}");
        for seed in 937000..937008 {
            let dom = Domain::new(seed, DistanceBand::Far, false, Some(Wave::Constant));
            assert_eq!(dom.patrol_span_m, Some(16.0));
            let speed = dom.patrol_speed_m_s.unwrap();
            assert!(16.0 / speed >= 7.9, "straight guard half-period too short");
        }
    }

    #[test]
    fn stage29_full_spectrum_seeds_cover_ultra_fast_and_ultra_slow_safely() {
        for seed in 740000..740032 {
            let dom = Domain::new(seed, DistanceBand::Far, false, Some(Wave::Harmonic));
            let period = 1.0 / dom.frequency_hz;
            assert!((0.479..=0.951).contains(&period), "seed={seed} fast period={period}");
            assert!((3.0..=7.51).contains(&dom.amplitude_rad_s), "seed={seed} amp={}", dom.amplitude_rad_s);
            assert!(dom.base_rad_s.abs() + dom.amplitude_rad_s <= 21.01, "seed={seed} peak exceeded");
            assert!(dom.distance_m >= 0.94, "seed={seed} dist={}", dom.distance_m);
        }
        for seed in 740100..740132 {
            let dom = Domain::new(seed, DistanceBand::Far, false, Some(Wave::Harmonic));
            let period = 1.0 / dom.frequency_hz;
            assert!((2.69..=5.31).contains(&period), "seed={seed} slow period={period}");
            assert!((2.5..=7.51).contains(&dom.amplitude_rad_s), "seed={seed} amp={}", dom.amplitude_rad_s);
            assert!(dom.base_rad_s.abs() + dom.amplitude_rad_s <= 21.01, "seed={seed} peak exceeded");
            if let (Some(span), Some(heading)) = (dom.patrol_span_m, dom.patrol_heading_rad) {
                let closest = dom.distance_m - 0.5 * span * heading.sin().abs();
                assert!(closest >= 1.45, "seed={seed} closest={closest}");
            }
        }
    }
}
