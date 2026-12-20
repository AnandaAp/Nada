//! Pure-Rust 5-band peaking biquad Equalizer (60 Hz, 230 Hz, 910 Hz, 3.6 kHz, 14 kHz)
//! with 7 presets (Pop, Rap, Jazz, Rock, Blues, Clarity, Vocal) for Nada 2.0.

use serde::{Deserialize, Serialize};

pub const EQ_BAND_FREQS_HZ: [f32; 5] = [60.0, 230.0, 910.0, 3600.0, 14000.0];
pub const EQ_BAND_LABELS: [&str; 5] = ["60 Hz", "230 Hz", "910 Hz", "3.6 kHz", "14 kHz"];
pub const EQ_MAX_GAIN_DB: f32 = 12.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum EqPreset {
    #[default]
    Flat,
    Pop,
    Rap,
    Jazz,
    Rock,
    Blues,
    Clarity,
    Vocal,
    Custom,
}

impl EqPreset {
    pub const SELECTABLE: [Self; 7] = [
        Self::Pop,
        Self::Rap,
        Self::Jazz,
        Self::Rock,
        Self::Blues,
        Self::Clarity,
        Self::Vocal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Flat => "Flat",
            Self::Pop => "Pop",
            Self::Rap => "Rap",
            Self::Jazz => "Jazz",
            Self::Rock => "Rock",
            Self::Blues => "Blues",
            Self::Clarity => "Clarity",
            Self::Vocal => "Vocal",
            Self::Custom => "Kustom",
        }
    }

    pub fn gains_db(self) -> [f32; 5] {
        match self {
            Self::Flat => [0.0, 0.0, 0.0, 0.0, 0.0],
            Self::Pop => [-1.5, 2.5, 4.5, 2.0, -1.0],
            Self::Rap => [5.5, 3.0, -1.0, 1.5, 3.5],
            Self::Jazz => [3.5, 2.0, -2.0, 2.0, 3.5],
            Self::Rock => [4.5, 2.5, -2.5, 2.5, 4.5],
            Self::Blues => [2.5, 4.0, 1.0, 2.5, -1.0],
            Self::Clarity => [-1.0, 0.0, 2.5, 5.0, 4.5],
            Self::Vocal => [-2.0, 1.0, 4.5, 3.5, -1.0],
            Self::Custom => [0.0, 0.0, 0.0, 0.0, 0.0],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSettings {
    pub enabled: bool,
    pub preset: EqPreset,
    pub gains_db: [f32; 5],
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: EqPreset::Flat,
            gains_db: [0.0; 5],
        }
    }
}

impl EqSettings {
    pub fn apply_preset(&mut self, preset: EqPreset) {
        self.preset = preset;
        self.gains_db = preset.gains_db();
        self.enabled = preset != EqPreset::Flat;
    }

    pub fn sanitize(&mut self) {
        for g in &mut self.gains_db {
            if !g.is_finite() {
                *g = 0.0;
            } else {
                *g = g.clamp(-EQ_MAX_GAIN_DB, EQ_MAX_GAIN_DB);
            }
        }
    }
}

/// Robert Bristow-Johnson peaking EQ biquad coefficients (Direct Form II Transposed).
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    pub fn peaking(sample_rate: f32, freq_hz: f32, q: f32, gain_db: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let f0 = freq_hz.clamp(20.0, sr * 0.45);
        let a = 10.0_f32.powf(gain_db / 40.0);
        let omega = std::f32::consts::TAU * f0 / sr;
        let (sin_w, cos_w) = omega.sin_cos();
        let alpha = sin_w / (2.0 * q.max(0.2));

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha / a;

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// 5-band biquad filter bank for one audio channel.
#[derive(Clone, Debug)]
pub struct FiveBandEq {
    bands: [Biquad; 5],
}

impl FiveBandEq {
    pub fn new(sample_rate: f32, gains_db: [f32; 5]) -> Self {
        let bands = std::array::from_fn(|i| {
            Biquad::peaking(sample_rate, EQ_BAND_FREQS_HZ[i], 1.1, gains_db[i])
        });
        Self { bands }
    }

    #[inline]
    pub fn process(&mut self, mut x: f32) -> f32 {
        for b in &mut self.bands {
            x = b.process_sample(x);
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_have_valid_bounded_gains() {
        for preset in EqPreset::SELECTABLE {
            for g in preset.gains_db() {
                assert!(g.is_finite() && (-EQ_MAX_GAIN_DB..=EQ_MAX_GAIN_DB).contains(&g));
            }
        }
    }

    #[test]
    fn flat_eq_is_transparent_passthrough() {
        let mut eq = FiveBandEq::new(48000.0, [0.0; 5]);
        for s in [0.0_f32, 0.25, -0.5, 0.75, -0.1] {
            let y = eq.process(s);
            assert!((y - s).abs() < 1e-5, "expected passthrough for {s}, got {y}");
        }
    }

    #[test]
    fn sanitize_clamps_invalid_gains() {
        let mut s = EqSettings {
            enabled: true,
            preset: EqPreset::Custom,
            gains_db: [f32::NAN, 99.0, -99.0, f32::INFINITY, 3.0],
        };
        s.sanitize();
        assert_eq!(s.gains_db, [0.0, 12.0, -12.0, 0.0, 3.0]);
    }
}
