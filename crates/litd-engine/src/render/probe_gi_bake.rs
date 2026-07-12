//! Offline probe bake: cast uniformly-distributed rays from every probe, then encode the
//! result into octahedral irradiance and distance-moment textures.
//!
//! This is the CPU reference of the DDGI update pass (Majercik et al. 2019): each texel
//! integrates incoming radiance against a cosine lobe about the texel direction (for
//! irradiance) and accumulates distance / squared-distance moments against a sharpened
//! cosine lobe (for the Chebyshev visibility test). Production bakes the same math on the
//! GPU via compute; the ray set here is a deterministic Fibonacci sphere so the bake is
//! reproducible and fingerprintable.

use crate::math::Vec3;

use super::probe_gi_scene::BakeScene;
use super::probe_gi_volume::{Probe, ProbeGiVolume};
use super::{
    DISTANCE_RESOLUTION, IRRADIANCE_RESOLUTION, ProbeGiError, ProbeGridConfig, texel_direction,
};

/// Cosine-lobe sharpness for the distance moments. Higher values concentrate each depth
/// texel on geometry directly along the texel direction, matching DDGI's sharp depth
/// filter (the paper uses a large exponent so the Chebyshev test stays crisp at walls).
pub const DEPTH_MOMENT_SHARPNESS: f32 = 50.0;

/// Bake a probe volume for one lighting state.
pub fn bake_probe_volume(
    config: &ProbeGridConfig,
    scene: &BakeScene,
) -> Result<ProbeGiVolume, ProbeGiError> {
    config.validate()?;
    scene.validate()?;

    let ray_dirs = fibonacci_sphere(config.rays_per_probe);
    let irr_dirs = octahedral_texel_dirs(IRRADIANCE_RESOLUTION);
    let depth_dirs = octahedral_texel_dirs(DISTANCE_RESOLUTION);

    let mut probes = Vec::with_capacity(config.probe_count());
    for index in 0..config.probe_count() {
        let coord = config.probe_coords(index);
        let position = config.probe_position(coord);
        probes.push(bake_one_probe(
            position,
            scene,
            &ray_dirs,
            &irr_dirs,
            &depth_dirs,
        ));
    }

    let volume = ProbeGiVolume::new(config.clone(), probes);
    // Independent structural readback of the freshly baked payload (fail loud).
    volume.validate()?;
    Ok(volume)
}

fn bake_one_probe(
    position: Vec3,
    scene: &BakeScene,
    ray_dirs: &[Vec3],
    irr_dirs: &[Vec3],
    depth_dirs: &[Vec3],
) -> Probe {
    let mut irr_accum = vec![Vec3::ZERO; irr_dirs.len()];
    let mut irr_weight = vec![0.0_f32; irr_dirs.len()];
    let mut dist_mean = vec![0.0_f32; depth_dirs.len()];
    let mut dist_mean2 = vec![0.0_f32; depth_dirs.len()];
    let mut dist_weight = vec![0.0_f32; depth_dirs.len()];

    for &rd in ray_dirs {
        let (radiance, distance) = scene.trace(position, rd);

        // Irradiance: cosine-weighted integral about each texel direction.
        for (k, &dir) in irr_dirs.iter().enumerate() {
            let cos = rd.dot(dir);
            if cos > 0.0 {
                irr_accum[k] += radiance * cos;
                irr_weight[k] += cos;
            }
        }
        // Distance moments: sharpened cosine weight about each depth texel direction.
        for (k, &dir) in depth_dirs.iter().enumerate() {
            let cos = rd.dot(dir);
            if cos > 0.0 {
                let w = cos.powf(DEPTH_MOMENT_SHARPNESS);
                dist_mean[k] += distance * w;
                dist_mean2[k] += distance * distance * w;
                dist_weight[k] += w;
            }
        }
    }

    let irradiance = irr_accum
        .iter()
        .zip(&irr_weight)
        .map(|(accum, &w)| if w > 0.0 { *accum / w } else { Vec3::ZERO })
        .collect();
    let distance = dist_mean
        .iter()
        .zip(&dist_mean2)
        .zip(&dist_weight)
        .map(|((&mean, &mean2), &w)| {
            if w > 0.0 {
                [mean / w, mean2 / w]
            } else {
                [scene.max_trace_distance, scene.max_trace_distance.powi(2)]
            }
        })
        .collect();

    Probe {
        irradiance,
        distance,
    }
}

fn octahedral_texel_dirs(resolution: u32) -> Vec<Vec3> {
    let mut dirs = Vec::with_capacity((resolution * resolution) as usize);
    for ty in 0..resolution {
        for tx in 0..resolution {
            dirs.push(texel_direction(resolution, tx, ty));
        }
    }
    dirs
}

/// Deterministic near-uniform sphere sampling via the Fibonacci spiral.
fn fibonacci_sphere(count: u32) -> Vec<Vec3> {
    let n = count.max(1);
    let mut dirs = Vec::with_capacity(n as usize);
    let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    for i in 0..n {
        let t = (i as f32 + 0.5) / n as f32;
        let z = 1.0 - 2.0 * t;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let phi = golden * i as f32;
        dirs.push(Vec3::new(phi.cos() * r, phi.sin() * r, z).normalize());
    }
    dirs
}
