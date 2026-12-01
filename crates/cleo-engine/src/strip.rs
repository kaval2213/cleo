use cleo_dsp::{Response, Svf};
use cleo_module::{Event, EventKind, ParamDesc};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};

// The gains move 2 % of the way a frame at 44100 Hz: a time constant of 50 frames there, the same
// time at every rate.
const RAMP_S: f64 = 50.0 / 44100.0;
// Where a ramp stops on its target: −120 dB of a gain, inaudible.
const GAIN_SNAP: f32 = 1e-6;
const EQUALISER_SNAP: f64 = 1e-4;
const METER_FALL_DB_PER_S: f64 = 72.0;
const NO_PATTERN: u8 = u8::MAX;

const BASS_HZ: f64 = 160.0;
const TREBLE_HZ: f64 = 5000.0;
const SHELF_Q: f64 = 0.707;
const MEDIUM_Q: f64 = 0.5;

/// A mixer strip after its module: the equaliser, volume, pan and mute, with the meters and the
/// two points the sends read. Controls are 0–127.
#[derive(Debug)]
pub struct Strip {
    ramp: f32,
    meter_fall: f32,
    settings: StripSettings,
    gains: [f32; 2],
    gain_targets: [f32; 2],
    /// The mute score's, apart from the user's: either mutes.
    bar_muted: bool,
    mute_gain: f32,
    mute_target: f32,
    peaks: [f32; 2],
    equaliser: Equaliser,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Band {
    Bass,
    Medium,
    Treble,
}

/// A strip's controls as the user set them, 0–127.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StripSettings {
    pub volume: u8,
    pub pan: u8,
    pub muted: bool,
    pub equaliser: bool,
    /// By `Band`.
    pub bands: [u8; 3],
    pub medium_frequency: u8,
}

impl Default for StripSettings {
    fn default() -> Self {
        Self {
            volume: 100,
            pan: 64,
            muted: false,
            equaliser: false,
            bands: [64; 3],
            medium_frequency: 28,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripControl {
    Volume(u8),
    Pan(u8),
    Mute(bool),
    Equaliser(bool),
    Band(Band, u8),
    MediumFrequency(u8),
}

impl Strip {
    pub fn new(fs: f64) -> Self {
        let ramp = ramp_factor(fs);
        let mut strip = Self {
            ramp: ramp as f32,
            meter_fall: meter_fall(fs),
            settings: StripSettings::default(),
            gains: [0.0; 2],
            gain_targets: [0.0; 2],
            bar_muted: false,
            mute_gain: 1.0,
            mute_target: 1.0,
            peaks: [0.0; 2],
            equaliser: Equaliser::new(fs, ramp),
        };
        strip.set_gain_targets();
        strip.gains = strip.gain_targets;
        strip
    }

    pub fn settings(&self) -> StripSettings {
        self.settings
    }

    /// Volume and pan keep following their values while muted, so unmuting ramps to them.
    pub fn set(&mut self, control: StripControl) {
        let settings = &mut self.settings;
        match control {
            StripControl::Volume(volume) => {
                settings.volume = volume.min(127);
                self.set_gain_targets();
            }
            StripControl::Pan(pan) => {
                settings.pan = pan.min(127);
                self.set_gain_targets();
            }
            StripControl::Mute(muted) => {
                settings.muted = muted;
                self.set_mute_target();
            }
            StripControl::Equaliser(on) => {
                settings.equaliser = on;
                self.equaliser.set_on(on);
            }
            StripControl::Band(band, gain) => {
                settings.bands[band as usize] = gain.min(127);
                self.equaliser.target[band as usize] = band_gain_db(gain.min(127));
            }
            StripControl::MediumFrequency(frequency) => {
                settings.medium_frequency = frequency.min(127);
                self.equaliser.target[MEDIUM_HZ] = medium_hz(frequency.min(127));
            }
        }
    }

    pub(crate) fn mute_bar(&mut self, muted: bool) {
        self.bar_muted = muted;
        self.set_mute_target();
    }

    fn set_mute_target(&mut self) {
        let muted = self.settings.muted || self.bar_muted;
        self.mute_target = if muted { 0.0 } else { 1.0 };
    }

    /// Muted and ramped all the way down.
    pub fn silent(&self) -> bool {
        (self.mute_target == 0.0) && (self.mute_gain == 0.0)
    }

    /// Each channel's peak after volume, pan and mute, falling 72 dB a second.
    pub fn peaks(&self) -> [f32; 2] {
        self.peaks
    }

    /// `pre` is the module's output while unmuted, `post` the strip's output.
    pub fn process(
        &mut self,
        input: [&[f32]; 2],
        pre: &mut [&mut [f32]; 2],
        post: &mut [&mut [f32]; 2],
    ) {
        let frames = input[0].len();
        assert!(
            [
                input[1].len(),
                pre[0].len(),
                pre[1].len(),
                post[0].len(),
                post[1].len()
            ]
            .iter()
            .all(|&len| len == frames),
            "every channel of a strip's block has its frame count",
        );
        for i in 0..frames {
            self.mute_gain = approach(self.mute_gain, self.mute_target, self.ramp);
            let x = [input[0][i], input[1][i]];
            let y = self.equaliser.frame(x);
            for c in 0..2 {
                pre[c][i] = x[c] * self.mute_gain;
                self.gains[c] = approach(self.gains[c], self.gain_targets[c], self.ramp);
                let out = y[c] * self.gains[c] * self.mute_gain;
                post[c][i] = out;
                self.peaks[c] = out.abs().max(self.peaks[c] * self.meter_fall);
            }
        }
    }

    fn set_gain_targets(&mut self) {
        let gain = volume_gain(self.settings.volume);
        let [left, right] = pan_gains(self.settings.pan);
        self.gain_targets = [gain * left, gain * right];
    }
}

/// A meter's factor a frame.
pub(crate) fn meter_fall(fs: f64) -> f32 {
    10.0_f64.powf(-METER_FALL_DB_PER_S / 20.0 / fs) as f32
}

/// A strip's meters and settings, and its module's parameters, as the engine last published
/// them, for the UI to read each frame.
#[derive(Debug, Default)]
pub struct StripValues {
    peaks: [AtomicU32; 2],
    volume: AtomicU8,
    pan: AtomicU8,
    muted: AtomicBool,
    equaliser: AtomicBool,
    bands: [AtomicU8; 3],
    medium_frequency: AtomicU8,
    send_levels: [AtomicU8; 3],
    pattern: AtomicU8,
    /// `NO_PATTERN` while no selection waits for its bar start.
    queued: AtomicU8,
    /// `f32` bits by index: the value the module last got from the UI, a lane or a learned CC.
    params: Box<[AtomicU32]>,
    /// `f32` bits by index: the module's indicators at its last block's end.
    indicators: Box<[AtomicU32]>,
}

impl StripValues {
    /// The master's has no parameters and no indicators.
    pub(crate) fn new(params: &[ParamDesc], indicators: usize) -> Self {
        Self {
            params: (params.iter())
                .map(|param| AtomicU32::new(param.default.to_bits()))
                .collect(),
            indicators: (0..indicators).map(|_| AtomicU32::new(0)).collect(),
            queued: AtomicU8::new(NO_PATTERN),
            ..Self::default()
        }
    }

    /// A parameter's value; before the engine's first block, its default.
    pub fn param(&self, index: usize) -> f32 {
        f32::from_bits(self.params[index].load(Relaxed))
    }

    /// The block's parameter events in frame order, so the last of each stays.
    pub(crate) fn publish_params(&self, events: &[Event]) {
        for event in events {
            if let EventKind::Param { index, value } = event.kind {
                self.params[usize::from(index)].store(value.to_bits(), Relaxed);
            }
        }
    }

    /// An indicator's value; 0 before the engine's first block.
    pub fn indicator(&self, index: usize) -> f32 {
        f32::from_bits(self.indicators[index].load(Relaxed))
    }

    pub(crate) fn publish_indicators(&self, values: &[f32]) {
        for (indicator, value) in self.indicators.iter().zip(values) {
            indicator.store(value.to_bits(), Relaxed);
        }
    }

    /// The pattern the module plays; 0 for a module without patterns.
    pub fn pattern(&self) -> u8 {
        self.pattern.load(Relaxed)
    }

    /// The pattern selected while playing, which plays from the next bar start.
    pub fn queued(&self) -> Option<u8> {
        Some(self.queued.load(Relaxed)).filter(|&queued| queued != NO_PATTERN)
    }

    pub(crate) fn publish_pattern(&self, pattern: u8, queued: Option<u8>) {
        self.pattern.store(pattern, Relaxed);
        self.queued.store(queued.unwrap_or(NO_PATTERN), Relaxed);
    }

    pub fn peaks(&self) -> [f32; 2] {
        self.peaks
            .each_ref()
            .map(|peak| f32::from_bits(peak.load(Relaxed)))
    }

    pub fn settings(&self) -> StripSettings {
        StripSettings {
            volume: self.volume.load(Relaxed),
            pan: self.pan.load(Relaxed),
            muted: self.muted.load(Relaxed),
            equaliser: self.equaliser.load(Relaxed),
            bands: self.bands.each_ref().map(|band| band.load(Relaxed)),
            medium_frequency: self.medium_frequency.load(Relaxed),
        }
    }

    /// By slot; 0 for an empty slot, and always 0 for the master.
    pub fn send_levels(&self) -> [u8; 3] {
        self.send_levels.each_ref().map(|level| level.load(Relaxed))
    }

    pub(crate) fn publish(&self, strip: &Strip, send_levels: [u8; 3]) {
        for (peak, value) in self.peaks.iter().zip(strip.peaks()) {
            peak.store(value.to_bits(), Relaxed);
        }
        let settings = strip.settings();
        self.volume.store(settings.volume, Relaxed);
        self.pan.store(settings.pan, Relaxed);
        self.muted.store(settings.muted, Relaxed);
        self.equaliser.store(settings.equaliser, Relaxed);
        for (band, value) in self.bands.iter().zip(settings.bands) {
            band.store(value, Relaxed);
        }
        self.medium_frequency
            .store(settings.medium_frequency, Relaxed);
        for (level, value) in self.send_levels.iter().zip(send_levels) {
            level.store(value, Relaxed);
        }
    }
}

pub(crate) fn ramp_factor(fs: f64) -> f64 {
    1.0 - (-1.0 / (RAMP_S * fs)).exp()
}

pub(crate) fn approach(value: f32, target: f32, ramp: f32) -> f32 {
    let next = value + ramp * (target - value);
    if (next - target).abs() < GAIN_SNAP {
        target
    } else {
        next
    }
}

/// The volume law, also the sends' level: `43 i / 128 − 40` dB, 0 silent.
pub(crate) fn volume_gain(volume: u8) -> f32 {
    if volume == 0 {
        return 0.0;
    }
    10.0_f32.powf((43.0 * f32::from(volume) / 128.0 - 40.0) / 20.0)
}

/// Constant power, 64 the exact centre: 0–64 and 64–127 each cover half the way.
fn pan_gains(pan: u8) -> [f32; 2] {
    let right = if pan <= 64 {
        f32::from(pan) / 128.0
    } else {
        0.5 + f32::from(pan - 64) / 126.0
    };
    [(1.0 - right).sqrt(), right.sqrt()]
}

// 1–127 is −12 to +12 dB, 64 flat; 0 is −12.19 dB.
fn band_gain_db(gain: u8) -> f64 {
    (f64::from(gain) - 64.0) * 24.0 / 126.0
}

// The control's 100–1900 Hz in 127 steps, centred at `3 f − 200`: 100–5500 Hz.
fn medium_hz(frequency: u8) -> f64 {
    3.0 * (100.0 + 1800.0 * f64::from(frequency) / 127.0) - 200.0
}

// The equaliser's ramped values: the three bands' gains, then the medium's centre.
const MEDIUM_HZ: usize = 3;

#[derive(Debug)]
struct Equaliser {
    on: bool,
    fs: f64,
    ramp: f64,
    target: [f64; 4],
    current: [f64; 4],
    filters: [[Svf; 3]; 2],
}

impl Equaliser {
    fn new(fs: f64, ramp: f64) -> Self {
        let target = [0.0, 0.0, 0.0, medium_hz(28)];
        Self {
            on: false,
            fs,
            ramp,
            target,
            current: target,
            filters: Self::fresh_filters(&target, fs),
        }
    }

    fn bands(values: &[f64; 4]) -> [(Response, f64, f64); 3] {
        [
            (
                Response::LowShelf {
                    gain_db: values[Band::Bass as usize],
                },
                BASS_HZ,
                SHELF_Q,
            ),
            (
                Response::Bell {
                    gain_db: values[Band::Medium as usize],
                },
                values[MEDIUM_HZ],
                MEDIUM_Q,
            ),
            (
                Response::HighShelf {
                    gain_db: values[Band::Treble as usize],
                },
                TREBLE_HZ,
                SHELF_Q,
            ),
        ]
    }

    fn fresh_filters(values: &[f64; 4], fs: f64) -> [[Svf; 3]; 2] {
        let channel = Self::bands(values).map(|(response, hz, q)| Svf::new(response, hz, q, fs));
        [channel.clone(), channel]
    }

    // Switching on starts from the values as they are, with no history.
    fn set_on(&mut self, on: bool) {
        if on && !self.on {
            self.current = self.target;
            self.filters = Self::fresh_filters(&self.current, self.fs);
        }
        self.on = on;
    }

    fn frame(&mut self, x: [f32; 2]) -> [f32; 2] {
        if !self.on {
            return x;
        }
        let mut moved = false;
        for (current, &target) in self.current.iter_mut().zip(&self.target) {
            let difference = target - *current;
            if difference.abs() < EQUALISER_SNAP {
                *current = target;
            } else {
                *current += self.ramp * difference;
                moved = true;
            }
        }
        if moved {
            for (i, (response, hz, q)) in Self::bands(&self.current).into_iter().enumerate() {
                for channel in &mut self.filters {
                    channel[i].set(response, hz, q, self.fs);
                }
            }
        }
        [0, 1].map(|c| {
            let y = self.filters[c]
                .iter_mut()
                .fold(f64::from(x[c]), |y, svf| svf.tick(y));
            y as f32
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counting_alloc::allocations_in;
    use cleo_dsp::test_util::{RATES, impulse, response};
    use std::f32::consts::FRAC_1_SQRT_2;

    fn run(strip: &mut Strip, input: f32, frames: usize) -> [Vec<f32>; 2] {
        let input = vec![input; frames];
        let mut pre = [vec![0.0; frames], vec![0.0; frames]];
        let mut post = [vec![0.0; frames], vec![0.0; frames]];
        let [pre_left, pre_right] = &mut pre;
        let [post_left, post_right] = &mut post;
        strip.process(
            [&input, &input],
            &mut [pre_left, pre_right],
            &mut [post_left, post_right],
        );
        post
    }

    #[test]
    fn pan_64_is_the_exact_centre() {
        assert_eq!(pan_gains(64), [FRAC_1_SQRT_2; 2]);
        assert_eq!(pan_gains(0), [1.0, 0.0]);
        assert_eq!(pan_gains(127), [0.0, 1.0]);
        for pan in 0..=127 {
            let [left, right] = pan_gains(pan);
            assert!(
                (left.hypot(right) - 1.0).abs() < 1e-6,
                "pan {pan} keeps the power"
            );
        }
        assert_eq!(Strip::new(48000.0).settings().pan, 64);
    }

    #[test]
    fn unmute_ramps_to_the_current_gains() {
        for fs in RATES {
            let tenth = (fs / 10.0) as usize;
            let mut strip = Strip::new(fs);
            strip.set(StripControl::Volume(127));
            run(&mut strip, 1.0, tenth);
            strip.set(StripControl::Mute(true));
            run(&mut strip, 1.0, tenth);
            strip.set(StripControl::Volume(40));
            let muted = run(&mut strip, 1.0, tenth);
            assert!(muted[0].iter().all(|&y| y == 0.0), "muted at {fs} Hz");
            strip.set(StripControl::Mute(false));
            let unmuted = run(&mut strip, 1.0, tenth);
            let gain = volume_gain(40) * FRAC_1_SQRT_2;
            for channel in unmuted {
                assert!(
                    channel.iter().all(|&y| y <= gain),
                    "never above the new gain at {fs} Hz"
                );
                assert!((channel[tenth - 1] - gain).abs() < 1e-6, "at {fs} Hz");
            }
        }
    }

    #[test]
    fn the_gain_ramp_takes_the_same_time_at_every_rate() {
        for fs in RATES {
            let mut strip = Strip::new(fs);
            strip.set(StripControl::Volume(0));
            let frames = (RAMP_S * fs).round() as usize;
            let [left, _] = run(&mut strip, 1.0, frames);
            let start = volume_gain(100) * FRAC_1_SQRT_2;
            let fraction = left[frames - 1] / start;
            assert!(
                (fraction - (-1.0_f32).exp()).abs() < 0.01,
                "one time constant leaves 1/e at {fs} Hz: {fraction}"
            );
        }
    }

    #[test]
    fn meter_falls_72_db_a_second() {
        for fs in RATES {
            let mut strip = Strip::new(fs);
            strip.set(StripControl::Volume(127));
            run(&mut strip, 1.0, 1000);
            let peak = strip.peaks()[0];
            run(&mut strip, 0.0, fs as usize);
            let fall_db = 20.0 * (strip.peaks()[0] / peak).log10();
            assert!((fall_db + 72.0).abs() < 0.1, "at {fs} Hz: {fall_db} dB");
        }
    }

    #[test]
    fn medium_cut_mirrors_the_boost() {
        let fs = 48000.0;
        let measure = |frequency: u8, gain: u8| {
            let mut equaliser = Equaliser::new(fs, ramp_factor(fs));
            equaliser.target[Band::Medium as usize] = band_gain_db(gain);
            equaliser.target[MEDIUM_HZ] = medium_hz(frequency);
            equaliser.set_on(true);
            let h: Vec<f32> = impulse(fs as usize)
                .into_iter()
                .map(|x| equaliser.frame([x, x])[0])
                .collect();
            (0..=60)
                .map(|i| 20.0 * 1000.0_f64.powf(f64::from(i) / 60.0))
                .map(|hz| 20.0 * response(&h, hz, fs).0.log10())
                .collect::<Vec<f64>>()
        };
        for frequency in [0, 28, 127] {
            for step in [1, 32, 63] {
                let boost = measure(frequency, 64 + step);
                let cut = measure(frequency, 64 - step);
                for (boost_db, cut_db) in boost.iter().zip(&cut) {
                    assert!(
                        (boost_db + cut_db).abs() < 0.01,
                        "frequency {frequency}, step {step}: {boost_db} and {cut_db} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn strip_process_allocates_nothing() {
        let frames = 256;
        let input = vec![0.5; frames];
        let mut pre = [vec![0.0; frames], vec![0.0; frames]];
        let mut post = [vec![0.0; frames], vec![0.0; frames]];
        let mut strip = Strip::new(48000.0);
        strip.set(StripControl::Equaliser(true));
        strip.set(StripControl::Band(Band::Treble, 100));
        strip.set(StripControl::Mute(true));
        let [pre_left, pre_right] = &mut pre;
        let [post_left, post_right] = &mut post;
        let allocations = allocations_in(|| {
            strip.process(
                [&input, &input],
                &mut [pre_left, pre_right],
                &mut [post_left, post_right],
            );
        });
        assert_eq!(allocations, 0);
    }
}
