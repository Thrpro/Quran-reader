//! Streaming windowed-sinc resampler to 16 kHz mono for microphone input.
const TAPS: isize = 16;

pub struct Resampler {
    from: f64,
    to: f64,
    /// Input history; `base` is the absolute index of `buf[0]`.
    buf: Vec<f32>,
    base: usize,
    /// Next output sample's absolute index.
    next: usize,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self {
            from: from as f64,
            to: to as f64,
            buf: Vec::new(),
            base: 0,
            next: 0,
        }
    }

    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        if self.from == self.to {
            out.extend_from_slice(samples);
            return;
        }
        self.buf.extend_from_slice(samples);
        let ratio = self.from / self.to;
        let cutoff = (self.to / self.from).min(1.0) * 0.95;
        let end = (self.base + self.buf.len()) as isize;
        loop {
            let pos = self.next as f64 * ratio;
            let center = pos.floor() as isize;
            // Wait until the whole filter support is available.
            let reach = (TAPS as f64 / cutoff).ceil() as isize;
            if center + reach >= end {
                break;
            }
            let mut acc = 0.0f64;
            let mut norm = 0.0f64;
            for i in (center - reach + 1)..=(center + reach) {
                if i < self.base as isize {
                    continue;
                }
                let d = (i as f64 - pos) * cutoff;
                let span = d / TAPS as f64;
                if span.abs() >= 1.0 {
                    continue;
                }
                let sinc = if d.abs() < 1e-9 {
                    1.0
                } else {
                    (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d)
                };
                let w = sinc * (0.5 + 0.5 * (std::f64::consts::PI * span).cos());
                acc += w * self.buf[i as usize - self.base] as f64;
                norm += w;
            }
            out.push(if norm.abs() > 1e-9 {
                (acc / norm) as f32
            } else {
                0.0
            });
            self.next += 1;
        }
        // Drop input that no future output can reach.
        let reach = (TAPS as f64 / cutoff).ceil() as usize;
        let keep_from = ((self.next as f64 * ratio).floor() as usize).saturating_sub(reach + 1);
        if keep_from > self.base {
            let drop = (keep_from - self.base).min(self.buf.len());
            self.buf.drain(..drop);
            self.base += drop;
        }
    }
}
