//! Offline band-limited resampler (windowed sinc, polyphase table).
//!
//! Songs are decoded up front, so quality matters more than latency here. The
//! kernel is a Blackman-windowed sinc with [`HALF_TAPS`] zero crossings on each
//! side, tabulated at [`PHASES`] sub-sample phases and linearly interpolated
//! between them. When down-sampling the cutoff is lowered to the target Nyquist
//! so nothing aliases.

use std::f64::consts::PI;

/// Zero crossings of the sinc on each side of the centre tap.
const HALF_TAPS: usize = 16;
/// Number of tabulated sub-sample phases.
const PHASES: usize = 512;

/// Resample interleaved `input` (`channels` channels) from `from_rate` to `to_rate`.
///
/// Returns a new interleaved buffer. If the rates are equal the input is copied.
pub fn resample_interleaved(
    input: &[f32],
    channels: usize,
    from_rate: u32,
    to_rate: u32,
) -> Vec<f32> {
    let mut out = Vec::new();
    let mut r = Resampler::new(channels, from_rate, to_rate);
    r.push(input, &mut |f| out.extend_from_slice(f));
    r.finish(&mut |f| out.extend_from_slice(f));
    out
}

/// Resamples a sound that comes in pieces. What comes out is the same as for
/// the whole sound at once, and only the frames around the current one are
/// kept: a whole song in `f32`, twice, was most of the memory that the start
/// of a song took (Dec 2026).
pub struct Resampler {
    channels: usize,
    from_rate: u32,
    to_rate: u32,
    /// `None`: the rates are equal.
    kernel: Option<Kernel>,
    /// Input that is still needed; it starts at frame `start`.
    held: Vec<f32>,
    start: usize,
    /// The next frame to put out.
    next: usize,
    acc: Vec<f32>,
    /// What one piece became.
    done: Vec<f32>,
}

struct Kernel {
    half_width: usize,
    /// `table[phase][k]` for `k` in `0..taps`, phase in `0..=PHASES` (one more
    /// row for the interpolation). Tap `k` sits at input offset
    /// `k - half_width + 1` from the frame at or before the exact position.
    table: Vec<f32>,
}

/// Input frames that are no longer needed go once there are this many.
const SPENT: usize = 1 << 14;

impl Resampler {
    pub fn new(channels: usize, from_rate: u32, to_rate: u32) -> Self {
        assert!(channels > 0, "channel count must be positive");
        let same = from_rate == to_rate || from_rate == 0 || to_rate == 0;
        let kernel = (!same).then(|| {
            // Cutoff relative to the input Nyquist (1.0 = no lowpass beyond input Nyquist).
            let cutoff = (f64::from(to_rate) / f64::from(from_rate)).min(1.0) * 0.95;
            // When down-sampling the kernel is stretched by 1/cutoff in input samples.
            let half_width = (HALF_TAPS as f64 / cutoff).ceil() as usize;
            let taps = 2 * half_width;
            let mut table = vec![0f32; (PHASES + 1) * taps];
            for (p, row) in table.chunks_exact_mut(taps).enumerate() {
                let frac = p as f64 / PHASES as f64;
                for (k, w) in row.iter_mut().enumerate() {
                    let x = (k as f64 - half_width as f64 + 1.0) - frac;
                    *w = (kernel(x, cutoff, half_width as f64)) as f32;
                }
            }
            Kernel { half_width, table }
        });
        Self {
            channels,
            from_rate,
            to_rate,
            kernel,
            held: Vec::new(),
            start: 0,
            next: 0,
            acc: vec![0.0; channels],
            done: Vec::new(),
        }
    }

    /// Frames that `frames` of input become.
    pub fn frames_out(&self, frames: usize) -> usize {
        if self.kernel.is_none() {
            return frames;
        }
        let ratio = f64::from(self.to_rate) / f64::from(self.from_rate);
        (frames as f64 * ratio).round() as usize
    }

    /// The next piece, in whole frames. `out` gets the frames that are done.
    pub fn push(&mut self, input: &[f32], out: &mut impl FnMut(&[f32])) {
        if self.kernel.is_none() {
            out(input);
            return;
        }
        self.held.extend_from_slice(input);
        self.run(None, out);
    }

    /// The input is over: the rest.
    pub fn finish(mut self, out: &mut impl FnMut(&[f32])) {
        let frames = self.start + self.held.len() / self.channels;
        let all = self.frames_out(frames);
        self.run(Some(all), out);
    }

    /// Up to frame `end`, or as far as the input reaches.
    fn run(&mut self, end: Option<usize>, out: &mut impl FnMut(&[f32])) {
        let Some(Kernel { half_width, table }) = &self.kernel else {
            return;
        };
        let (half_width, taps, channels) = (*half_width, 2 * half_width, self.channels);
        let in_frames = self.start + self.held.len() / channels;
        let step = f64::from(self.from_rate) / f64::from(self.to_rate);
        let mut first = 0;
        self.done.clear();
        while end.is_none_or(|end| self.next < end) {
            let pos = self.next as f64 * step;
            let base = pos.floor();
            let frac = pos - base;
            let base = base as usize;
            if end.is_none() && base + half_width >= in_frames {
                break;
            }
            let pf = frac * PHASES as f64;
            let p0 = pf.floor() as usize;
            let t = (pf - p0 as f64) as f32;
            let r0 = &table[p0 * taps..(p0 + 1) * taps];
            let r1 = &table[(p0 + 1) * taps..(p0 + 2) * taps];
            self.acc.fill(0.0);
            first = base as isize - half_width as isize + 1;
            for k in 0..taps {
                let idx = first + k as isize;
                if idx < 0 || idx as usize >= in_frames {
                    continue;
                }
                let w = r0[k] + (r1[k] - r0[k]) * t;
                let at = (idx as usize - self.start) * channels;
                for (a, s) in self.acc.iter_mut().zip(&self.held[at..at + channels]) {
                    *a += w * s;
                }
            }
            self.done.extend_from_slice(&self.acc);
            self.next += 1;
        }
        out(&self.done);
        // The next frame starts no earlier than the last one.
        let spent = usize::try_from(first).map_or(0, |f| f.saturating_sub(self.start));
        if spent >= SPENT {
            self.held.drain(..spent * channels);
            self.start += spent;
        }
    }
}

/// Blackman-windowed sinc lowpass, `x` in input samples.
fn kernel(x: f64, cutoff: f64, half_width: f64) -> f64 {
    if x.abs() >= half_width {
        return 0.0;
    }
    let sinc = if x.abs() < 1e-12 {
        1.0
    } else {
        let a = PI * x * cutoff;
        a.sin() / a
    };
    // Blackman window over [-half_width, half_width].
    let n = (x + half_width) / (2.0 * half_width);
    let w = 0.42 - 0.5 * (2.0 * PI * n).cos() + 0.08 * (4.0 * PI * n).cos();
    cutoff * sinc * w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, freq: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| (2.0 * PI * freq * i as f64 / rate as f64).sin() as f32)
            .collect()
    }

    /// Amplitude of `freq` in `x` (single-bin DFT), ignoring the edges.
    fn tone_amplitude(x: &[f32], rate: u32, freq: f64) -> f64 {
        let skip = x.len() / 8;
        let body = &x[skip..x.len() - skip];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in body.iter().enumerate() {
            let ph = 2.0 * PI * freq * i as f64 / rate as f64;
            re += *s as f64 * ph.cos();
            im += *s as f64 * ph.sin();
        }
        2.0 * (re * re + im * im).sqrt() / body.len() as f64
    }

    #[test]
    fn length_scales_with_ratio() {
        let x = vec![0.0f32; 44_100 * 2];
        let y = resample_interleaved(&x, 2, 44_100, 48_000);
        assert_eq!(y.len(), 48_000 * 2);
    }

    #[test]
    fn identity_when_rates_match() {
        let x = sine(48_000, 440.0, 1000);
        assert_eq!(resample_interleaved(&x, 1, 48_000, 48_000), x);
    }

    #[test]
    fn pieces_give_the_same_as_the_whole() {
        let x: Vec<f32> = (0..200_000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 16) as f32 / 65_536.0 - 0.5)
            .collect();
        for (from, to) in [(44_100, 48_000), (96_000, 44_100), (48_000, 48_000)] {
            let whole = resample_interleaved(&x, 2, from, to);
            assert_eq!(
                whole.len() / 2,
                Resampler::new(2, from, to).frames_out(100_000)
            );
            let mut r = Resampler::new(2, from, to);
            let mut out = Vec::new();
            let mut most = 0;
            for (i, piece) in x.chunks(2 * 1153).enumerate() {
                // Of every size, empty ones too.
                let cut = (i * 2) % piece.len();
                for piece in [&piece[..cut], &piece[cut..]] {
                    r.push(piece, &mut |f| out.extend_from_slice(f));
                }
                most = most.max(r.held.len());
            }
            r.finish(&mut |f| out.extend_from_slice(f));
            assert!(out == whole, "{from} to {to}");
            assert!(most < 2 * (SPENT + 4000), "{most} samples kept");
        }
        assert!(resample_interleaved(&[], 2, 44_100, 48_000).is_empty());
    }

    #[test]
    fn upsample_preserves_tone() {
        let x = sine(44_100, 1000.0, 44_100);
        let y = resample_interleaved(&x, 1, 44_100, 48_000);
        let amp = tone_amplitude(&y, 48_000, 1000.0);
        assert!((amp - 1.0).abs() < 0.02, "amplitude {amp}");
        // Compare against an ideal 48 kHz sine sample by sample (away from the edges).
        let ideal = sine(48_000, 1000.0, y.len());
        let err = y[1000..y.len() - 1000]
            .iter()
            .zip(&ideal[1000..ideal.len() - 1000])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 0.01, "max error {err}");
    }

    #[test]
    fn downsample_removes_content_above_nyquist() {
        // 30 kHz at 96 kHz cannot exist at 48 kHz and must be filtered, not aliased to 18 kHz.
        let x = sine(96_000, 30_000.0, 96_000);
        let y = resample_interleaved(&x, 1, 96_000, 48_000);
        assert!(tone_amplitude(&y, 48_000, 18_000.0) < 0.01);
        let x = sine(96_000, 1000.0, 96_000);
        let y = resample_interleaved(&x, 1, 96_000, 48_000);
        assert!((tone_amplitude(&y, 48_000, 1000.0) - 1.0).abs() < 0.02);
    }

    #[test]
    fn stereo_channels_stay_separate() {
        let frames = 4800;
        let mut x = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            x.push(0.5);
            x.push(0.0);
        }
        let y = resample_interleaved(&x, 2, 48_000, 44_100);
        for f in y.chunks_exact(2).skip(200).take(3000) {
            assert!((f[0] - 0.5).abs() < 0.01, "left {}", f[0]);
            assert!(f[1].abs() < 1e-6, "right {}", f[1]);
        }
    }
}
