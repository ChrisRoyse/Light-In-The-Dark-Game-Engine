//! Baked probe volume storage: per-probe octahedral irradiance and distance-moment
//! textures, plus deterministic readback/fingerprint helpers for the lowering valve
//! (issue #725) and Calyx ingestion (issue #1348).

use litd_hash::sha256_hex;

use crate::math::Vec3;

use super::{
    DISTANCE_RESOLUTION, IRRADIANCE_RESOLUTION, ProbeGiError, ProbeGridConfig, direction_texel,
    luminance, texel_direction,
};

/// A single baked probe: an octahedral irradiance texture and an octahedral
/// distance-moment texture (mean, mean-of-squares), stored row-major (`ty * res + tx`).
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    /// Irradiance texels (`IRRADIANCE_RESOLUTION^2` of them), linear RGB.
    pub irradiance: Vec<Vec3>,
    /// Distance moments (`DISTANCE_RESOLUTION^2` of them): `[mean, mean_of_squares]`.
    pub distance: Vec<[f32; 2]>,
}

impl Probe {
    /// Spherically-averaged irradiance across all octahedral texels. This is the
    /// direction-independent "how much light arrives here" value used by the stealth
    /// light-level query.
    pub fn mean_irradiance(&self) -> Vec3 {
        if self.irradiance.is_empty() {
            return Vec3::ZERO;
        }
        let sum: Vec3 = self.irradiance.iter().copied().sum();
        sum / self.irradiance.len() as f32
    }

    /// Nearest-texel irradiance in a query direction.
    pub fn sample_irradiance(&self, resolution: u32, dir: Vec3) -> Vec3 {
        let (tx, ty) = direction_texel(resolution, dir);
        self.irradiance[(ty * resolution + tx) as usize]
    }

    /// Nearest-texel distance moments `[mean, mean_of_squares]` in a query direction.
    pub fn sample_distance(&self, resolution: u32, dir: Vec3) -> [f32; 2] {
        let (tx, ty) = direction_texel(resolution, dir);
        self.distance[(ty * resolution + tx) as usize]
    }
}

/// A fully baked probe grid for one lighting state.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeGiVolume {
    pub config: ProbeGridConfig,
    pub irradiance_resolution: u32,
    pub distance_resolution: u32,
    pub probes: Vec<Probe>,
}

impl ProbeGiVolume {
    pub(crate) fn new(config: ProbeGridConfig, probes: Vec<Probe>) -> Self {
        Self {
            config,
            irradiance_resolution: IRRADIANCE_RESOLUTION,
            distance_resolution: DISTANCE_RESOLUTION,
            probes,
        }
    }

    pub fn probe(&self, index: usize) -> &Probe {
        &self.probes[index]
    }

    /// Probe at grid coordinates.
    pub fn probe_at(&self, coord: [u32; 3]) -> &Probe {
        &self.probes[self.config.probe_index(coord[0], coord[1], coord[2])]
    }

    /// Direction represented by irradiance texel `(tx, ty)`.
    pub fn irradiance_texel_dir(&self, tx: u32, ty: u32) -> Vec3 {
        texel_direction(self.irradiance_resolution, tx, ty)
    }

    /// Scalar light level (Rec. 709 luminance of the spherically-averaged irradiance) at
    /// a probe. Direction-independent; the stealth substrate reads this.
    pub fn probe_light_level(&self, index: usize) -> f32 {
        luminance(self.probes[index].mean_irradiance())
    }

    /// Total texel count actually stored, used by readback assertions.
    pub fn total_irradiance_texels(&self) -> usize {
        self.probes.iter().map(|p| p.irradiance.len()).sum()
    }

    /// Validate structural invariants: every probe carries exactly the declared texel
    /// counts and finite values. This is the independent readback the bake output is
    /// checked against.
    pub fn validate(&self) -> Result<(), ProbeGiError> {
        self.config.validate()?;
        let expected = self.config.probe_count();
        if self.probes.len() != expected {
            return Err(ProbeGiError::ReadbackMismatch {
                reason: format!("probe count {} != expected {expected}", self.probes.len()),
            });
        }
        let irr = (self.irradiance_resolution * self.irradiance_resolution) as usize;
        let dist = (self.distance_resolution * self.distance_resolution) as usize;
        for (index, probe) in self.probes.iter().enumerate() {
            if probe.irradiance.len() != irr {
                return Err(ProbeGiError::ReadbackMismatch {
                    reason: format!(
                        "probe {index} has {} irradiance texels, expected {irr}",
                        probe.irradiance.len()
                    ),
                });
            }
            if probe.distance.len() != dist {
                return Err(ProbeGiError::ReadbackMismatch {
                    reason: format!(
                        "probe {index} has {} distance texels, expected {dist}",
                        probe.distance.len()
                    ),
                });
            }
            for texel in &probe.irradiance {
                if !texel.is_finite() || texel.min_element() < 0.0 {
                    return Err(ProbeGiError::ReadbackMismatch {
                        reason: format!("probe {index} has a non-finite/negative irradiance texel"),
                    });
                }
            }
            for moment in &probe.distance {
                if !moment[0].is_finite() || !moment[1].is_finite() || moment[0] < 0.0 {
                    return Err(ProbeGiError::ReadbackMismatch {
                        reason: format!("probe {index} has a non-finite distance moment"),
                    });
                }
            }
        }
        Ok(())
    }

    /// Deterministic content fingerprint (SHA-256 of the quantised probe payload). This is
    /// the frozen identity the lowering valve stamps and Calyx ingests; two bakes of the
    /// same scene+config produce the same fingerprint, and any texel change flips it.
    pub fn fingerprint(&self) -> String {
        let mut bytes = Vec::with_capacity(64 + self.probes.len() * 256);
        for &c in &self.config.counts {
            bytes.extend_from_slice(&c.to_le_bytes());
        }
        for v in [self.config.origin, self.config.spacing] {
            for f in v.to_array() {
                bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&self.config.rays_per_probe.to_le_bytes());
        bytes.extend_from_slice(&self.irradiance_resolution.to_le_bytes());
        bytes.extend_from_slice(&self.distance_resolution.to_le_bytes());
        for probe in &self.probes {
            for texel in &probe.irradiance {
                for f in texel.to_array() {
                    bytes.extend_from_slice(&quantise(f).to_le_bytes());
                }
            }
            for moment in &probe.distance {
                bytes.extend_from_slice(&quantise(moment[0]).to_le_bytes());
                bytes.extend_from_slice(&quantise(moment[1]).to_le_bytes());
            }
        }
        sha256_hex(&bytes)
    }
}

/// Quantise a float to a stable integer grid so fingerprints ignore sub-ULP jitter but
/// react to any meaningful change (1e-4 buckets).
#[inline]
fn quantise(value: f32) -> i64 {
    (value as f64 * 10_000.0).round() as i64
}
