//! Streaming 80-bin log-mel filterbank at 16 kHz, matching the features the
//! listener model was trained on (Kaldi-style: 25 ms Povey window, 10 ms shift,
//! snip_edges, per-frame DC removal, pre-emphasis 0.97, no dither).
pub const SAMPLE_RATE: u32 = 16_000;
pub const MELS: usize = 80;
const WIN: usize = 400;
const HOP: usize = 160;
const NFFT: usize = 512;
const EPS: f64 = 1.192_092_895_507_812_5e-7;

struct MelFilter {
    start: usize,
    weights: Vec<f64>,
}

pub struct Fbank {
    pending: Vec<f32>,
    window: Vec<f64>,
    bank: Vec<MelFilter>,
    cos: Vec<f64>,
    sin: Vec<f64>,
    reversed: Vec<usize>,
    re: Vec<f64>,
    im: Vec<f64>,
}

fn mel(hz: f64) -> f64 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

impl Default for Fbank {
    fn default() -> Self {
        Self::new()
    }
}

impl Fbank {
    pub fn new() -> Self {
        let window = (0..WIN)
            .map(|i| {
                (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (WIN - 1) as f64).cos())
                    .powf(0.85)
            })
            .collect();
        let lo = mel(20.0);
        let hi = mel(SAMPLE_RATE as f64 / 2.0 - 400.0);
        let step = (hi - lo) / (MELS + 1) as f64;
        let bank = (0..MELS)
            .map(|m| {
                let (l, c, r) = (
                    lo + m as f64 * step,
                    lo + (m + 1) as f64 * step,
                    lo + (m + 2) as f64 * step,
                );
                let mut start = None;
                let mut weights = Vec::new();
                for k in 0..NFFT / 2 {
                    let f = mel(k as f64 * SAMPLE_RATE as f64 / NFFT as f64);
                    let v = ((f - l) / (c - l)).min((r - f) / (r - c));
                    if v > 0.0 {
                        start.get_or_insert(k);
                        weights.push(v);
                    }
                }
                MelFilter {
                    start: start.unwrap_or(0),
                    weights,
                }
            })
            .collect();
        let angle = |k: usize| -2.0 * std::f64::consts::PI * k as f64 / NFFT as f64;
        let bits = NFFT.trailing_zeros();
        Self {
            pending: Vec::new(),
            window,
            bank,
            cos: (0..NFFT / 2).map(|k| angle(k).cos()).collect(),
            sin: (0..NFFT / 2).map(|k| angle(k).sin()).collect(),
            reversed: (0..NFFT)
                .map(|i| i.reverse_bits() >> (usize::BITS - bits))
                .collect(),
            re: vec![0.0; NFFT],
            im: vec![0.0; NFFT],
        }
    }

    fn fft(&mut self) {
        let (re, im) = (&mut self.re, &mut self.im);
        for i in 0..NFFT {
            let j = self.reversed[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= NFFT {
            let half = len / 2;
            let stride = NFFT / len;
            let mut i = 0;
            while i < NFFT {
                for k in 0..half {
                    let (wr, wi) = (self.cos[k * stride], self.sin[k * stride]);
                    let (a, b) = (i + k, i + k + half);
                    let xr = re[b] * wr - im[b] * wi;
                    let xi = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
                i += len;
            }
            len <<= 1;
        }
    }

    /// Accepts 16 kHz samples in [-1, 1] and appends every newly complete
    /// frame (80 values each) to `out`. Returns the number of frames added.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) -> usize {
        self.pending.extend_from_slice(samples);
        let mut off = 0;
        let mut frames = 0;
        while off + WIN <= self.pending.len() {
            let frame = &self.pending[off..off + WIN];
            let mean = frame.iter().map(|&x| x as f64).sum::<f64>() / WIN as f64;
            self.re.fill(0.0);
            self.im.fill(0.0);
            for i in 0..WIN {
                let x = frame[i] as f64 - mean;
                let prev = if i > 0 { frame[i - 1] as f64 - mean } else { x };
                self.re[i] = (x - 0.97 * prev) * self.window[i];
            }
            self.fft();
            for filter in &self.bank {
                let mut e = 0.0;
                for (j, w) in filter.weights.iter().enumerate() {
                    let k = filter.start + j;
                    e += w * (self.re[k] * self.re[k] + self.im[k] * self.im[k]);
                }
                out.push(e.max(EPS).ln() as f32);
            }
            off += HOP;
            frames += 1;
        }
        self.pending.drain(..off);
        frames
    }
}
