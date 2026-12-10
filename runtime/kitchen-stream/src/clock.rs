//! Moved from dsp-kitchen `dspk-stream` (live/clock.rs).
//!
//! The offset between a client's clock and a device's, from four timestamps (as NTP): the client
//! sends at `t0`, the device receives at `t1` and answers at `t2`, the client receives at `t3`.
//! offset = ((t1 − t0) + (t2 − t3)) / 2, round trip = (t3 − t0) − (t2 − t1). The sample with the
//! shortest round trip of the recent ones is the most accurate (least queueing).
//!
//! Two clocks also run at slightly different rates: ±20 ppm is 1.7 s a day, which matters for a
//! recording that runs overnight. [`ClockEstimate::fit`] fits a line through the exchanges of
//! the last [`WINDOW_NS`] (as LSL does): the offset now and the rate difference. Only the half
//! with the shortest round trips is used, since a long round trip is queueing, not clock.

use std::collections::VecDeque;

/// One exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSample {
    /// Device clock minus client clock (ns).
    pub offset_ns: i64,
    pub round_trip_ns: u64,
    /// When it was measured, on the client's clock (ns; the middle of the exchange).
    pub at_ns: u64,
}

impl ClockSample {
    pub fn from_exchange(client_sent: u64, device_received: u64, device_sent: u64, client_received: u64) -> Self {
        let (t0, t1, t2, t3) =
            (client_sent as i128, device_received as i128, device_sent as i128, client_received as i128);
        let offset = ((t1 - t0) + (t2 - t3)) / 2;
        let round_trip = ((t3 - t0) - (t2 - t1)).max(0);
        let at = (t0 + t3) / 2;
        Self { offset_ns: offset as i64, round_trip_ns: round_trip as u64, at_ns: at.max(0) as u64 }
    }
}

/// The line through the exchanges: the device's clock as a function of the client's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockFit {
    /// Device minus client clock at [`ClockFit::at_ns`] (ns).
    pub offset_ns: f64,
    /// How much faster the device's clock runs, in parts per million (negative: slower).
    pub rate_ppm: f64,
    /// The client time the offset is given at (the newest exchange used).
    pub at_ns: u64,
    /// Exchanges the line was fitted to.
    pub samples: usize,
    /// Root mean square of what the line leaves (ns): how well it fits.
    pub residual_ns: f64,
}

impl ClockFit {
    /// The device's clock when the client's reads `client_ns`.
    pub fn device_time(&self, client_ns: u64) -> f64 {
        let dt = client_ns as f64 - self.at_ns as f64;
        client_ns as f64 + self.offset_ns + dt * self.rate_ppm * 1e-6
    }

    /// The client's clock when the device's reads `device_ns`.
    pub fn client_time(&self, device_ns: u64) -> f64 {
        // device = client + offset + (client − at)·r  ⇒  client = (device − offset + at·r) / (1 + r)
        let r = self.rate_ppm * 1e-6;
        (device_ns as f64 - self.offset_ns + self.at_ns as f64 * r) / (1.0 + r)
    }
}

/// The exchanges of the last [`WINDOW_NS`], at most [`KEPT`].
#[derive(Debug, Clone, Default)]
pub struct ClockEstimate {
    samples: VecDeque<ClockSample>,
}

/// Exchanges kept (ten minutes at one a second).
pub const KEPT: usize = 600;
/// The span a fit looks back over (ns).
pub const WINDOW_NS: u64 = 600 * 1_000_000_000;
/// Exchanges a fit needs at least (fewer: no rate, only the offset).
pub const MIN_FIT: usize = 8;
/// The span a rate needs at least (ns): over shorter spans the noise is the slope.
pub const MIN_SPAN_NS: u64 = 10 * 1_000_000_000;

impl ClockEstimate {
    pub fn add(&mut self, sample: ClockSample) {
        if self.samples.len() == KEPT {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
        let newest = sample.at_ns;
        while self.samples.front().is_some_and(|s| newest.saturating_sub(s.at_ns) > WINDOW_NS) {
            self.samples.pop_front();
        }
    }

    /// The sample with the shortest round trip (`None` before the first).
    pub fn best(&self) -> Option<ClockSample> {
        self.samples.iter().min_by_key(|s| s.round_trip_ns).copied()
    }

    /// Exchanges kept.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// The line through the quieter half of the exchanges (shortest round trips): offset and
    /// rate. With fewer than [`MIN_FIT`] exchanges, or spanning less than [`MIN_SPAN_NS`], the
    /// rate is 0 and the offset is the best exchange's. `None` before the first.
    pub fn fit(&self) -> Option<ClockFit> {
        let best = self.best()?;
        let newest = self.samples.back()?.at_ns;
        let mut quiet: Vec<ClockSample> = self.samples.iter().copied().collect();
        quiet.sort_by_key(|s| s.round_trip_ns);
        quiet.truncate(quiet.len().div_ceil(2).max(MIN_FIT.min(quiet.len())));
        let span = quiet.iter().map(|s| s.at_ns).max()? - quiet.iter().map(|s| s.at_ns).min()?;
        if quiet.len() < MIN_FIT || span < MIN_SPAN_NS {
            return Some(ClockFit {
                offset_ns: best.offset_ns as f64,
                rate_ppm: 0.0,
                at_ns: newest,
                samples: 1,
                residual_ns: 0.0,
            });
        }
        // Least squares of offset on time, centred on the newest exchange (x in seconds)
        let n = quiet.len() as f64;
        let xs: Vec<f64> = quiet.iter().map(|s| (s.at_ns as f64 - newest as f64) * 1e-9).collect();
        let ys: Vec<f64> = quiet.iter().map(|s| s.offset_ns as f64).collect();
        let (mx, my) = (xs.iter().sum::<f64>() / n, ys.iter().sum::<f64>() / n);
        let sxx: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum();
        let sxy: f64 = xs.iter().zip(&ys).map(|(x, y)| (x - mx) * (y - my)).sum();
        let slope = sxy / sxx; // ns per second
        let intercept = my - slope * mx; // at x = 0, the newest exchange
        let residual = (xs.iter().zip(&ys).map(|(x, y)| (y - (intercept + slope * x)).powi(2)).sum::<f64>() / n).sqrt();
        Some(ClockFit {
            offset_ns: intercept,
            rate_ppm: slope / 1e3, // ns/s → µs/s = ppm
            at_ns: newest,
            samples: quiet.len(),
            residual_ns: residual,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_and_round_trip() {
        // Device 1 000 ns ahead; 200 ns each way; 50 ns inside the device
        let s = ClockSample::from_exchange(10_000, 11_200, 11_250, 10_450);
        assert_eq!(s.offset_ns, 1_000);
        assert_eq!(s.round_trip_ns, 400);
        assert_eq!(s.at_ns, 10_225);
        let mut e = ClockEstimate::default();
        e.add(ClockSample { offset_ns: 900, round_trip_ns: 5_000, at_ns: 10_000 });
        e.add(s);
        assert_eq!(e.best(), Some(s));
    }

    /// A small deterministic generator (no dependency): uniform in [0, 1).
    fn uniform(state: &mut u64) -> f64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        (*state >> 11) as f64 / (1u64 << 53) as f64
    }

    #[test]
    fn a_drift_of_20_ppm_is_found_through_network_noise() {
        // The device runs 20 ppm fast and starts 3 ms ahead; exchanges once a second for ten
        // minutes; each way takes 200 µs plus queueing of up to 5 ms, not the same both ways
        let (rate, start) = (20e-6, 3_000_000.0);
        let device = |client: f64| client + start + client * rate;
        let mut e = ClockEstimate::default();
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        for i in 0..600u64 {
            let t0 = 1_000_000_000.0 * i as f64;
            let out = 200_000.0 + uniform(&mut rng) * 5_000_000.0;
            let back = 200_000.0 + uniform(&mut rng) * 5_000_000.0;
            let t1 = device(t0 + out);
            let t2 = t1 + 50_000.0;
            let t3 = t0 + out + 50_000.0 / (1.0 + rate) + back;
            e.add(ClockSample::from_exchange(t0 as u64, t1 as u64, t2 as u64, t3 as u64));
        }
        let fit = e.fit().expect("a fit");
        assert!((fit.rate_ppm - 20.0).abs() < 0.5, "rate {} ppm", fit.rate_ppm);
        let now = fit.at_ns;
        let truth = device(now as f64) - now as f64;
        assert!((fit.offset_ns - truth).abs() < 200_000.0, "offset {} vs {truth}", fit.offset_ns);
        // An hour later the line is still right within a millisecond (offset alone: 72 ms off)
        let later = now + 3_600 * 1_000_000_000;
        let err = fit.device_time(later) - device(later as f64);
        assert!(err.abs() < 1_000_000.0, "an hour later: {err} ns");
        // Back and forth
        let d = fit.device_time(later);
        assert!((fit.client_time(d as u64) - later as f64).abs() < 2.0);
    }

    #[test]
    fn too_few_exchanges_give_the_best_offset_and_no_rate() {
        let mut e = ClockEstimate::default();
        e.add(ClockSample { offset_ns: 500, round_trip_ns: 100, at_ns: 1 });
        e.add(ClockSample { offset_ns: 900, round_trip_ns: 900, at_ns: 2 });
        let fit = e.fit().expect("a fit");
        assert_eq!((fit.offset_ns, fit.rate_ppm, fit.samples), (500.0, 0.0, 1));
        assert!(ClockEstimate::default().fit().is_none());
    }

    #[test]
    fn old_exchanges_leave_the_window() {
        let mut e = ClockEstimate::default();
        e.add(ClockSample { offset_ns: 1, round_trip_ns: 1, at_ns: 0 });
        e.add(ClockSample { offset_ns: 2, round_trip_ns: 2, at_ns: WINDOW_NS + 1 });
        assert_eq!(e.len(), 1);
    }
}
