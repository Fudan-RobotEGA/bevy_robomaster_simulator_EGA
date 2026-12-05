//! Observe-only domain randomization for the existing Talos capture path.
use bevy::prelude::*;
use clap::ValueEnum;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use serde::Serialize;
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DistanceBand { Near, Mid, Far, Extreme }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Wave {
    #[default]
    Harmonic,
    Trapezoid,
    BandlimitedRandom,
    AsymmetricTriangle,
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
}

impl Domain {
    pub(crate) fn new(seed: u64, band: DistanceBand, mobile: bool, wave: Option<Wave>) -> Self {
        let mut rng = StdRng::seed_from_u64(seed ^ 0x94d0_49bb_1331_11eb);
        let range = match band {
            DistanceBand::Near => 2.0..3.2,
            DistanceBand::Mid => 3.2..5.0,
            DistanceBand::Far => 5.0..6.8,
            DistanceBand::Extreme => 5.8..6.8,
        };
        Self {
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
        }
    }

    pub(crate) fn observer_velocity(self, t: f32) -> Vec3 {
        Vec3::X * (self.observer_speed_m_s * (1.75 * t).cos())
    }

    pub(crate) fn rate(self, t: f32) -> Option<f32> {
        let phase = self.frequency_hz * t + self.phase_rad / TAU;
        let cycle = phase.fract();
        let envelope = match self.wave? {
            Wave::Harmonic => (TAU * cycle).sin(),
            Wave::Trapezoid => (6. * (0.5 - (2. * cycle - 1.).abs())).clamp(-1., 1.),
            Wave::AsymmetricTriangle => {
                let peak = if self.modulation_seed & 1 == 0 { 0.22 } else { 0.78 };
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
        };
        Some(self.base_rad_s + self.amplitude_rad_s * envelope)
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
}
