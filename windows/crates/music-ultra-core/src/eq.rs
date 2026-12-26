use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterType {
    LowShelf,
    Peaking,
    HighShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub filter_type: FilterType,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParametricEqSettings {
    pub enabled: bool,
    pub preamp_db: f32,
    pub bands: [EqBand; 5],
}

impl Default for ParametricEqSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preamp_db: 0.0,
            bands: [
                EqBand {
                    filter_type: FilterType::LowShelf,
                    freq_hz: 60.0,
                    gain_db: 0.0,
                    q: 0.707,
                    enabled: true,
                },
                EqBand {
                    filter_type: FilterType::Peaking,
                    freq_hz: 230.0,
                    gain_db: 0.0,
                    q: 1.0,
                    enabled: true,
                },
                EqBand {
                    filter_type: FilterType::Peaking,
                    freq_hz: 910.0,
                    gain_db: 0.0,
                    q: 1.0,
                    enabled: true,
                },
                EqBand {
                    filter_type: FilterType::Peaking,
                    freq_hz: 3600.0,
                    gain_db: 0.0,
                    q: 1.0,
                    enabled: true,
                },
                EqBand {
                    filter_type: FilterType::HighShelf,
                    freq_hz: 12000.0,
                    gain_db: 0.0,
                    q: 0.707,
                    enabled: true,
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct BiquadCoeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoeffs {
    const fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    fn compute(band: EqBand, sample_rate_hz: f32) -> Self {
        if !band.enabled || sample_rate_hz <= 0.0 || band.gain_db.abs() < 0.001 {
            return Self::identity();
        }
        let nyquist = sample_rate_hz * 0.49;
        let freq = band.freq_hz.clamp(20.0, nyquist.max(20.0));
        let q = band.q.clamp(0.1, 18.0);
        let gain_db = band.gain_db.clamp(-18.0, 18.0);

        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate_hz;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q);

        let (b0, b1, b2, a0, a1, a2) = match band.filter_type {
            FilterType::Peaking => (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            ),
            FilterType::LowShelf => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                    (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
            FilterType::HighShelf => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                    (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
        };

        if !a0.is_finite() || a0.abs() < 1e-12 {
            return Self::identity();
        }
        let inv_a0 = 1.0 / a0;
        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, input: f32, c: BiquadCoeffs) -> f32 {
        let out = c.b0 * input + self.z1;
        self.z1 = c.b1 * input - c.a1 * out + self.z2;
        self.z2 = c.b2 * input - c.a2 * out;
        out
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Allocation-free stereo parametric EQ processor safe for real-time audio callbacks.
pub struct ParametricEqProcessor {
    sample_rate_hz: f32,
    enabled: bool,
    preamp_linear: f32,
    coeffs: [BiquadCoeffs; 5],
    state_l: [BiquadState; 5],
    state_r: [BiquadState; 5],
}

impl ParametricEqProcessor {
    pub fn new(sample_rate_hz: f32, settings: &ParametricEqSettings) -> Self {
        let mut proc = Self {
            sample_rate_hz: sample_rate_hz.max(8_000.0),
            enabled: false,
            preamp_linear: 1.0,
            coeffs: [BiquadCoeffs::identity(); 5],
            state_l: [BiquadState::default(); 5],
            state_r: [BiquadState::default(); 5],
        };
        proc.update_settings(settings);
        proc
    }

    pub fn update_settings(&mut self, settings: &ParametricEqSettings) {
        self.enabled = settings.enabled;
        self.preamp_linear = 10.0_f32.powf(settings.preamp_db.clamp(-18.0, 12.0) / 20.0);
        for (i, band) in settings.bands.iter().copied().enumerate() {
            self.coeffs[i] = BiquadCoeffs::compute(band, self.sample_rate_hz);
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate_hz: f32, settings: &ParametricEqSettings) {
        self.sample_rate_hz = sample_rate_hz.max(8_000.0);
        self.update_settings(settings);
        self.reset();
    }

    pub fn reset(&mut self) {
        for s in &mut self.state_l {
            s.reset();
        }
        for s in &mut self.state_r {
            s.reset();
        }
    }

    /// Processes a single stereo sample frame in place with soft clipping protection.
    #[inline]
    pub fn process_stereo_frame(&mut self, left: &mut f32, right: &mut f32) {
        if !self.enabled {
            return;
        }
        let mut l = sanitize_sample(*left) * self.preamp_linear;
        let mut r = sanitize_sample(*right) * self.preamp_linear;
        for i in 0..5 {
            l = self.state_l[i].process(l, self.coeffs[i]);
            r = self.state_r[i].process(r, self.coeffs[i]);
        }
        *left = soft_clip(l);
        *right = soft_clip(r);
    }
}

#[inline]
fn sanitize_sample(x: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    if !x.is_finite() {
        0.0
    } else {
        x.clamp(-1.0, 1.0)
    }
}
