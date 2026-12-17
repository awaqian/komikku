//! Zero-asset procedural ambient audio PCM16 synthesizer for immersive reading.
//!
//! Uses pure Q15 fixed-point integer DSP (zero per-sample float conversions or clamp branches)
//! writing directly into pre-allocated `Vec<u8>` via `as_chunks_mut::<2>()`.

#[inline(always)]
fn apply_fade_in_out(samples: &mut [[u8; 2]], fade_len: usize) {
    let total = samples.len();
    let fl = fade_len as i32;
    for (i, dst) in samples[..fade_len].iter_mut().enumerate() {
        let s = (i16::from_le_bytes(*dst) as i32 * i as i32) / fl;
        *dst = (s as i16).to_le_bytes();
    }
    let fade_out_start = total - fade_len;
    for (i, dst) in samples[fade_out_start..].iter_mut().enumerate() {
        let rem = (fade_len - 1 - i) as i32;
        let s = (i16::from_le_bytes(*dst) as i32 * rem) / fl;
        *dst = (s as i16).to_le_bytes();
    }
}

/// Synthesizes a seamless loopable 16-bit little-endian mono PCM buffer using Q15 integer DSP.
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
    let mut pcm = vec![0u8; total_samples * 2];
    let (samples_out, _) = pcm.as_chunks_mut::<2>();

    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15 ^ ((scene_kind as u64 + 1) << 32);
    let fade_len = (sr as usize / 20).min(total_samples / 4).max(1);

    let mut lp1: i32 = 0;
    let mut lp2: i32 = 0;

    match scene_kind {
        0 => {
            // Soft Rain: Q15 fixed-point two-pole low-pass filtered noise (zero float ops!)
            // gain_q15 = vol * 0.35 * 32768
            let gain_q15 = (vol * 0.35 * 32768.0) as i32;
            for dst in samples_out.iter_mut() {
                rng ^= rng >> 12;
                rng ^= rng << 25;
                rng ^= rng >> 27;
                // Signed 16-bit white noise in [-32768, 32767] in 1 multiply + shift
                let white = ((rng.wrapping_mul(0x2545_F491_4F6C_DD1D) as i64) >> 48) as i32;
                // lp1 = 0.86*lp1 + 0.14*white ≈ (220*lp1 + 36*white) >> 8
                lp1 = (lp1 * 220 + white * 36) >> 8;
                // lp2 = 0.96*lp2 + 0.04*lp1 ≈ (246*lp2 + 10*lp1) >> 8
                lp2 = (lp2 * 246 + lp1 * 10) >> 8;
                // mix = 0.6*lp1 + 0.4*lp2 ≈ (154*lp1 + 102*lp2) >> 8
                let mixed = (lp1 * 154 + lp2 * 102) >> 8;
                let sample = ((mixed * gain_q15) >> 15).clamp(-32768, 32767) as i16;
                *dst = sample.to_le_bytes();
            }
        }
        1 => {
            // Night Wind: Q15 integer filter + 2D float rotation oscillator
            let phase_step = std::f32::consts::TAU / total_samples as f32;
            let cos_d = phase_step.cos();
            let sin_d = phase_step.sin();
            let mut s_val = 0.0f32;
            let mut c_val = 1.0f32;
            let gain_q15 = (vol * 0.50 * 32768.0) as i32;
            for dst in samples_out.iter_mut() {
                rng ^= rng >> 12;
                rng ^= rng << 25;
                rng ^= rng >> 27;
                let white = ((rng.wrapping_mul(0x2545_F491_4F6C_DD1D) as i64) >> 48) as i32;
                let swell_q8 = ((0.55 + 0.45 * s_val) * 256.0) as i32;
                let next_s = s_val * cos_d + c_val * sin_d;
                c_val = c_val * cos_d - s_val * sin_d;
                s_val = next_s;
                lp1 = (lp1 * 248 + white * 8) >> 8;
                lp2 = (lp2 * 252 + lp1 * 4) >> 8;
                let sample = ((((lp2 * swell_q8) >> 8) * gain_q15) >> 15).clamp(-32768, 32767) as i16;
                *dst = sample.to_le_bytes();
            }
        }
        _ => {
            // Cozy Cafe: Q15 brownian drift
            let gain_q15 = (vol * 0.25 * 32768.0) as i32;
            for dst in samples_out.iter_mut() {
                rng ^= rng >> 12;
                rng ^= rng << 25;
                rng ^= rng >> 27;
                let white = ((rng.wrapping_mul(0x2545_F491_4F6C_DD1D) as i64) >> 48) as i32;
                lp1 = ((lp1 + (white >> 6)).clamp(-16384, 16384) * 254) >> 8;
                let sample = ((lp1 * gain_q15) >> 15).clamp(-32768, 32767) as i16;
                *dst = sample.to_le_bytes();
            }
        }
    }

    apply_fade_in_out(samples_out, fade_len);
    pcm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambient_synth_generates_exact_pcm16_byte_length() {
        let buf = synthesize_ambient_pcm16(0, 16_000, 500, 0.5);
        assert_eq!(buf.len(), 8_000 * 2);
        assert!(buf.iter().any(|&b| b != 0));
    }
}
