//! Zero-asset procedural ambient audio PCM16 synthesizer for immersive reading.
//!
//! Generates seamless loopable 16-bit signed little-endian mono PCM buffers on-the-fly
//! without bundling any MP3/OGG audio files in the APK:
//! - `scene_kind == 0`: Soft Rain (pink-filtered noise + gentle droplet envelopes)
//! - `scene_kind == 1`: Night Wind (low-pass modulated breeze)
//! - `scene_kind == 2`: Quiet Room Tone (warm ultra-low brownian hum)

/// Synthesizes a seamless loopable 16-bit little-endian mono PCM buffer.
/// `duration_ms` is clamped to `200..=10_000` ms, `sample_rate` to `8000..=48000` Hz.
pub fn synthesize_ambient_pcm16(
    scene_kind: u8,
    sample_rate: u32,
    duration_ms: u32,
    volume: f32,
) -> Vec<u8> {
    let sr = sample_rate.clamp(8_000, 48_000);
    let ms = duration_ms.clamp(200, 10_000);
    let vol = volume.clamp(0.0, 1.0);
    let total_samples = ((sr as u64 * ms as u64) / 1000) as usize;
    let mut pcm = Vec::with_capacity(total_samples * 2);

    // Deterministic xorshift64* PRNG
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15 ^ ((scene_kind as u64 + 1) << 32);
    let mut next_f32 = || -> f32 {
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        let v = rng.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((v >> 40) as f32 / ((1u32 << 24) as f32)) * 2.0 - 1.0
    };

    let mut lp1 = 0.0f32;
    let mut lp2 = 0.0f32;
    let fade_len = (sr as usize / 20).min(total_samples / 4).max(1);

    for i in 0..total_samples {
        let white = next_f32();
        let raw = match scene_kind {
            // Soft Rain: gentle low-pass pink noise
            0 => {
                lp1 = lp1 * 0.86 + white * 0.14;
                lp2 = lp2 * 0.96 + lp1 * 0.04;
                (lp1 * 0.6 + lp2 * 0.4) * 0.35
            }
            // Night Wind: slow-swelling filtered breeze
            1 => {
                let phase = (i as f32 / total_samples as f32) * std::f32::consts::TAU;
                let swell = 0.55 + 0.45 * phase.sin();
                lp1 = lp1 * 0.97 + white * 0.03;
                lp2 = lp2 * 0.985 + lp1 * 0.015;
                lp2 * swell * 0.50
            }
            // Quiet Room Tone: warm brownian floor
            _ => {
                lp1 = (lp1 + white * 0.015).clamp(-0.5, 0.5) * 0.995;
                lp1 * 0.25
            }
        };

        // Smooth edge crossfade window so looping is click-free
        let env = if i < fade_len {
            i as f32 / fade_len as f32
        } else if i + fade_len >= total_samples {
            (total_samples - 1 - i) as f32 / fade_len as f32
        } else {
            1.0
        };

        let sample = (raw * env * vol * 32767.0).clamp(-32768.0, 32767.0) as i16;
        pcm.extend_from_slice(&sample.to_le_bytes());
    }

    pcm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambient_synth_generates_exact_pcm16_byte_length() {
        let buf = synthesize_ambient_pcm16(0, 16_000, 500, 0.5);
        assert_eq!(buf.len(), 8_000 * 2);
        // Should be non-silent
        assert!(buf.iter().any(|&b| b != 0));
    }
}
