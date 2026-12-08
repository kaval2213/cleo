//! Curtis's CEM3340 VCO (the data sheet's long edition, 1980): a triangle core whose exponential
//! converter's current charges and discharges `C_F` between 0 and `V_CC / 3`. At +15 V the
//! triangle (pin 10) swings 0–5 V; the saw (pin 8) is the triangle folded, 0–10 V, falling to 0
//! at the triangle's bottom; the pulse (pin 4) is high for the last `width` of the period. The
//! converter is exact at 1 V an octave: no tracking error, no drift. Each wave's events are
//! band-limited at their sub-sample times; the triangle's slope changes by the ramp's residual.
//! Hard sync is the board's, the data sheet's Figure 5: a master's reset pulls the triangle to its
//! bottom, restarting the period (saw 0, triangle 0 and rising, pulse low).

use crate::blep::{Blep, BlepTable, Wave};

const SAW_V: f32 = 10.0;
const TRIANGLE_V: f32 = 5.0;

/// One sample of the three outputs, each `LATENCY` samples late.
#[derive(Clone, Copy, Debug)]
pub struct Cem3340Out {
    /// Pin 8, 0–10 V.
    pub saw: f32,
    /// Pin 10, 0–5 V.
    pub triangle: f32,
    /// Pin 4's comparator, 0 or 1 between its edges: its top is the board's load.
    pub pulse: f32,
}

/// The three waves on one phase, from the period's start at the triangle's bottom.
#[derive(Clone, Debug, Default)]
pub struct Cem3340 {
    saw: Blep,
    triangle: Blep,
    pulse: Blep,
}

impl Cem3340 {
    pub const fn new() -> Self {
        Self {
            saw: Blep::new(),
            triangle: Blep::new(),
            pulse: Blep::new(),
        }
    }

    /// Starts at `phase`, 0 to 1, rather than at the period's start.
    pub const fn at_phase(phase: f64) -> Self {
        Self {
            saw: Blep::at_phase(phase),
            triangle: Blep::at_phase(phase),
            pulse: Blep::at_phase(phase),
        }
    }

    /// The next sample: `increment` the frequency over the rate, 0 to 0.5; the pulse high for
    /// the last `width` (0 to 1) of the period; `sync` restarts the period that many samples (0
    /// to 1) before this one, a master's [`wrap`](Self::wrap).
    pub fn tick(
        &mut self,
        table: &BlepTable,
        increment: f64,
        width: f64,
        sync: Option<f64>,
    ) -> Cem3340Out {
        let saw = self.saw.tick(table, increment, Wave::Saw, sync);
        let triangle = self.triangle.tick(table, increment, Wave::Triangle, sync);
        // low for the first 1 − width
        let low = self
            .pulse
            .tick(table, increment, Wave::Pulse(1.0 - width), sync);
        Cem3340Out {
            saw: SAW_V * (saw + 1.0) / 2.0,
            triangle: TRIANGLE_V * (triangle + 1.0) / 2.0,
            pulse: (1.0 - low) / 2.0,
        }
    }

    /// How many samples (0 to 1) before the last sample the period restarted within it, as
    /// [`Blep::wrap`].
    pub fn wrap(&self) -> Option<f64> {
        self.saw.wrap()
    }

    /// The phase from the period's start, 0 to 1, at the last sample's end, as [`Blep::phase`].
    pub fn phase(&self) -> f64 {
        self.saw.phase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LATENCY;
    use crate::test_util::{RATES, alias_db};

    fn render(hz: f64, fs: f64, width: f64, len: usize) -> Vec<Cem3340Out> {
        let table = BlepTable::new();
        let mut vco = Cem3340::new();
        (0..4096 + len)
            .map(|_| vco.tick(&table, hz / fs, width, None))
            .skip(4096)
            .collect()
    }

    #[test]
    fn the_three_waves_stay_band_limited_to_c9() {
        for fs in RATES {
            for key in [29, 60, 69, 96, 108, 120] {
                let hz = 440.0 * ((f64::from(key) - 69.0) / 12.0).exp2();
                for width in [0.5, 0.1] {
                    let out = render(hz, fs, width, 1 << 17);
                    let pick = |wave: fn(&Cem3340Out) -> f32| out.iter().map(wave).collect();
                    let waves: [(&str, Vec<f32>); 3] = [
                        ("saw", pick(|o| o.saw)),
                        ("triangle", pick(|o| o.triangle)),
                        ("pulse", pick(|o| o.pulse)),
                    ];
                    for (name, y) in waves {
                        let alias = alias_db(&y, hz, fs);
                        assert!(
                            alias < -80.0,
                            "{name} {width} key {key} at {fs} Hz: {alias:.1} dB"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_waves_span_the_data_sheets_volts_and_the_pulse_ends_its_period() {
        // 100 samples a period; the n-th sample from the start is at the phase (n + 1) / 100,
        // LATENCY samples late. Far from the edges each wave is its naive one.
        let table = BlepTable::new();
        let mut vco = Cem3340::new();
        let out: Vec<Cem3340Out> = (0..300)
            .map(|_| vco.tick(&table, 0.01, 0.25, None))
            .collect();
        let at = |phase_percent: usize| out[100 + phase_percent - 1 + LATENCY];
        assert!((at(25).saw - 2.5).abs() < 1e-3, "{}", at(25).saw);
        assert!((at(75).saw - 7.5).abs() < 1e-3, "{}", at(75).saw);
        assert!((at(25).triangle - 2.5).abs() < 1e-3, "{}", at(25).triangle);
        assert!((at(75).triangle - 2.5).abs() < 1e-3, "{}", at(75).triangle);
        assert!(at(50).pulse.abs() < 1e-3, "{}", at(50).pulse);
        assert!((at(88).pulse - 1.0).abs() < 1e-3, "{}", at(88).pulse);
    }

    #[test]
    fn a_synced_period_restarts_at_the_masters_reset_band_limited_off_its_harmonics() {
        for fs in RATES {
            let table = BlepTable::new();
            let master_hz = 220.0;
            for ratio in [1.5, 2.37, 3.9] {
                let (mut master, mut slave) = (Cem3340::new(), Cem3340::new());
                let saws: Vec<f32> = (0..4096 + (1 << 17))
                    .map(|_| {
                        master.tick(&table, master_hz / fs, 0.5, None);
                        let sync = master.wrap();
                        slave.tick(&table, ratio * master_hz / fs, 0.5, sync).saw
                    })
                    .skip(4096)
                    .collect();
                let alias = alias_db(&saws, master_hz, fs);
                assert!(alias < -80.0, "{ratio} at {fs} Hz: {alias:.1} dB");
            }
        }
    }

    #[test]
    fn a_reset_mid_period_gives_the_saw_0_the_triangle_0_rising_and_the_pulse_low() {
        // 200 samples a period, reset at the phase 0.7, where the pulse is high: from it each
        // wave is its naive one from the period's start, LATENCY samples late
        let table = BlepTable::new();
        let mut vco = Cem3340::new();
        let out: Vec<Cem3340Out> = (0..500)
            .map(|n| vco.tick(&table, 0.005, 0.8, (n == 339).then_some(0.0)))
            .collect();
        let after = |samples: usize| out[339 + samples + LATENCY];
        assert!(
            (out[319 + LATENCY].pulse - 1.0).abs() < 1e-3,
            "high before the reset"
        );
        assert!((after(20).saw - 1.0).abs() < 1e-3, "{}", after(20).saw);
        assert!(
            (after(20).triangle - 1.0).abs() < 1e-3,
            "{}",
            after(20).triangle
        );
        assert!(
            (after(30).triangle - 1.5).abs() < 1e-3,
            "{}",
            after(30).triangle
        );
        assert!(after(20).pulse.abs() < 1e-3, "{}", after(20).pulse);
    }
}
