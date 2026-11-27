use crate::time;

/// The attack's end: it turns into the decay there.
pub const ATTACK_END: f32 = 0.9;
/// 2^-17, about −102 dB: below it the envelope is exactly 0 and stops.
pub const END_LEVEL: f32 = 1.0 / 131072.0;

/// The per-sample factors of an [`AttackDecay`], shared by the voices that use them.
#[derive(Clone, Copy, Debug)]
pub struct AttackDecayRates {
    pub attack: f64,
    pub decay: f64,
    pub release: f64,
    pub sustain: f32,
}

impl AttackDecayRates {
    /// `attack_s` is the time from 0 to [`ATTACK_END`]; the decay and release are time
    /// constants.
    pub fn from_times(
        attack_s: f64,
        decay_tau_s: f64,
        release_tau_s: f64,
        sustain: f32,
        fs: f64,
    ) -> Self {
        Self {
            attack: time::one_pole_factor(attack_s / std::f64::consts::LN_10, fs),
            decay: time::decay_multiplier(decay_tau_s, fs),
            release: time::decay_multiplier(release_tau_s, fs),
            sustain,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Attack,
    Decay,
    Idle,
}

/// An exponential attack towards 1 that turns into a decay at [`ATTACK_END`]; the decay holds at
/// the sustain level while the gate is held and falls by the release once it is not.
#[derive(Clone, Debug)]
pub struct AttackDecay {
    level: f32,
    stage: Stage,
}

impl Default for AttackDecay {
    fn default() -> Self {
        Self {
            level: 0.0,
            stage: Stage::Idle,
        }
    }
}

impl AttackDecay {
    /// Restarts the attack from the current level, so a retrigger does not click.
    pub fn trigger(&mut self) {
        self.stage = Stage::Attack;
    }

    pub fn is_idle(&self) -> bool {
        self.stage == Stage::Idle
    }

    pub fn tick(&mut self, rates: &AttackDecayRates, gate: bool) -> f32 {
        let level = f64::from(self.level);
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.level = (level + (1.0 - level) * rates.attack) as f32;
                if self.level >= ATTACK_END {
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay if (gate && (self.level <= rates.sustain)) => {}
            Stage::Decay => {
                self.level = if gate {
                    ((level * rates.decay) as f32).max(rates.sustain)
                } else {
                    (level * rates.release) as f32
                };
                if self.level < END_LEVEL {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{RATES, silent_from};

    const TIMES_S: [f64; 5] = [0.001, 0.01, 0.1, 1.0, 2.0];

    fn render(
        envelope: &mut AttackDecay,
        rates: &AttackDecayRates,
        gate: bool,
        len: usize,
    ) -> Vec<f32> {
        (0..len).map(|_| envelope.tick(rates, gate)).collect()
    }

    // The time where `levels`, sample 0 at time 0, first passes `level`, between samples linearly.
    fn crossing_s(levels: &[f32], level: f32, falling: bool, fs: f64) -> f64 {
        let passed = |v: f32| if falling { v <= level } else { v >= level };
        let i = levels
            .iter()
            .position(|&v| passed(v))
            .expect("the level is passed");
        let fraction = (level - levels[i - 1]) / (levels[i] - levels[i - 1]);
        (i as f64 - 1.0 + f64::from(fraction)) / fs
    }

    #[test]
    fn the_attack_reaches_its_end_in_its_time() {
        for fs in RATES {
            for attack_s in TIMES_S {
                let rates = AttackDecayRates::from_times(attack_s, 1.0, 1.0, 0.5, fs);
                let mut envelope = AttackDecay::default();
                envelope.trigger();
                let mut levels = vec![0.0];
                levels.extend(render(
                    &mut envelope,
                    &rates,
                    true,
                    (1.01 * attack_s * fs) as usize + 2,
                ));
                let error_percent = 100.0 * (crossing_s(&levels, 0.9, false, fs) / attack_s - 1.0);
                assert!(
                    error_percent.abs() < 1.0,
                    "{fs} Hz, {attack_s} s: {error_percent} %"
                );
            }
        }
    }

    #[test]
    fn the_decay_and_release_fall_by_their_time_constants() {
        for fs in RATES {
            for tau_s in TIMES_S {
                for gate in [true, false] {
                    let rates = AttackDecayRates::from_times(0.0, tau_s, tau_s, 0.0, fs);
                    let mut envelope = AttackDecay::default();
                    envelope.trigger();
                    let mut levels = vec![envelope.tick(&rates, gate)];
                    levels.extend(render(
                        &mut envelope,
                        &rates,
                        gate,
                        (2.0 * tau_s * fs) as usize,
                    ));
                    let tau = crossing_s(&levels, levels[0] / std::f32::consts::E, true, fs);
                    let error_percent = 100.0 * (tau / tau_s - 1.0);
                    assert!(
                        error_percent.abs() < 1.0,
                        "{fs} Hz, {tau_s} s: {error_percent} %"
                    );
                }
            }
        }
    }

    #[test]
    fn the_decay_holds_at_the_sustain_level_while_the_gate_is_held() {
        let rates = AttackDecayRates::from_times(0.001, 0.01, 0.01, 0.5, 48000.0);
        let mut envelope = AttackDecay::default();
        envelope.trigger();
        let levels = render(&mut envelope, &rates, true, 48000);
        assert_eq!(levels[24000..], vec![0.5; 24000]);
    }

    #[test]
    fn a_released_envelope_reaches_exactly_zero_within_twice_its_decay_plus_a_second() {
        for fs in RATES {
            for tau_s in TIMES_S {
                let rates = AttackDecayRates::from_times(0.001, tau_s, tau_s, 0.5, fs);
                let mut envelope = AttackDecay::default();
                envelope.trigger();
                let t60_s = tau_s * 1000.0_f64.ln();
                let bound = ((2.0 * t60_s + 1.0) * fs) as usize;
                let levels = render(&mut envelope, &rates, false, bound + 1);
                let silent = silent_from(&levels).expect("the envelope ends");
                assert!(silent <= bound, "{fs} Hz, {tau_s} s");
                assert!(envelope.is_idle());
            }
        }
    }

    #[test]
    fn attack_restarts_from_current_level() {
        for fs in RATES {
            let rates = AttackDecayRates::from_times(0.01, 0.05, 0.05, 0.0, fs);
            let mut envelope = AttackDecay::default();
            envelope.trigger();
            let mut level = envelope.tick(&rates, false);
            while (envelope.stage != Stage::Decay) || (level > 0.5) {
                level = envelope.tick(&rates, false);
            }
            envelope.trigger();
            let retriggered = render(&mut envelope, &rates, false, 10);
            assert!(
                retriggered[0] > level,
                "{fs} Hz: {level} then {}",
                retriggered[0]
            );
            assert!(
                retriggered.windows(2).all(|pair| pair[1] > pair[0]),
                "{fs} Hz"
            );
        }
    }

    #[test]
    fn an_idle_envelope_stays_at_zero() {
        let rates = AttackDecayRates::from_times(0.01, 0.05, 0.05, 0.5, 44100.0);
        let mut envelope = AttackDecay::default();
        assert!(
            render(&mut envelope, &rates, true, 100)
                .iter()
                .all(|&v| v == 0.0)
        );
    }
}
