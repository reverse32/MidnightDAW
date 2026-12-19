//! Compact `i16` stereo audio asset storage with precomputed peak mipmaps (2x RAM savings).

/// Frames per waveform peak mipmap bucket for fast UI rendering.
pub const MIPMAP_BLOCK_FRAMES: usize = 256;

/// Memory-efficient stereo audio asset stored as 16-bit PCM with precomputed UI peak mipmap.
#[derive(Clone, Debug)]
pub struct AudioAsset {
    pub id: u64,
    pub name: String,
    pub sample_rate: u32,
    pub left: Vec<i16>,
    pub right: Vec<i16>,
    /// `(min_amp, max_amp)` in `[-1.0, 1.0]` over every [`MIPMAP_BLOCK_FRAMES`] frames.
    pub peak_mipmap: Vec<(f32, f32)>,
}

impl AudioAsset {
    pub fn from_stereo_f32(
        id: u64,
        name: impl Into<String>,
        sample_rate: u32,
        left_f32: &[f32],
        right_f32: &[f32],
    ) -> Self {
        let len = left_f32.len().min(right_f32.len());
        let mut left = Vec::with_capacity(len);
        let mut right = Vec::with_capacity(len);
        for i in 0..len {
            let l = (left_f32[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
            let r = (right_f32[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
            left.push(l);
            right.push(r);
        }
        let peak_mipmap = Self::build_mipmap(&left, &right);
        Self {
            id,
            name: name.into(),
            sample_rate: sample_rate.max(8_000),
            left,
            right,
            peak_mipmap,
        }
    }

    pub fn from_stereo_i16(
        id: u64,
        name: impl Into<String>,
        sample_rate: u32,
        left: Vec<i16>,
        right: Vec<i16>,
    ) -> Self {
        let peak_mipmap = Self::build_mipmap(&left, &right);
        Self {
            id,
            name: name.into(),
            sample_rate: sample_rate.max(8_000),
            left,
            right,
            peak_mipmap,
        }
    }

    fn build_mipmap(left: &[i16], right: &[i16]) -> Vec<(f32, f32)> {
        const INV_32768: f32 = 1.0 / 32768.0;
        let len = left.len().min(right.len());
        if len == 0 {
            return Vec::new();
        }
        let buckets = len.div_ceil(MIPMAP_BLOCK_FRAMES);
        let mut peaks = Vec::with_capacity(buckets);
        for chunk_idx in 0..buckets {
            let start = chunk_idx * MIPMAP_BLOCK_FRAMES;
            let end = (start + MIPMAP_BLOCK_FRAMES).min(len);
            let mut min_v = 1.0_f32;
            let mut max_v = -1.0_f32;
            for i in start..end {
                let mono = 0.5 * (left[i] as f32 + right[i] as f32) * INV_32768;
                min_v = min_v.min(mono);
                max_v = max_v.max(mono);
            }
            peaks.push((min_v, max_v));
        }
        peaks
    }

    pub fn frame_count(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    pub fn duration_secs(&self) -> f64 {
        self.frame_count() as f64 / self.sample_rate.max(1) as f64
    }

    pub fn memory_bytes(&self) -> usize {
        self.left.capacity() * 2 + self.right.capacity() * 2 + self.peak_mipmap.capacity() * 8
    }
}
