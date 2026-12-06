//! Erminia: a 6-voice polyphonic synthesizer whose voice is a circuit model: one master clock
//! divided for each voice into a saw, a pulse and a square an octave down, mixed by resistors with
//! one noise, under an envelope chip a voice and a delayed LFO. The cited pages are the service
//! notes' (first edition, 10 April 1983).

use crate::circuit::{Ir3r01, Ir3r01Rates};
use crate::margutte_control::taper_a;
use crate::note_block::{NotePattern, NotePlayer, Play, Slot, Turn, VoicePolicy};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::{BlepEdges, BlepTable, END_LEVEL, Noise, time};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;

/// A panel position 0–1.
const fn position(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: 1.0,
        default,
        steps: Steps::Continuous,
        unit: None,
        smoothing_ms: None,
        shown: None,
        automated: true,
    }
}

/// A switch of the labelled positions.
const fn switch(
    id: &'static str,
    name: &'static str,
    labels: &'static [&'static str],
    default: f32,
) -> ParamDesc {
    ParamDesc {
        max: (labels.len() - 1) as f32,
        steps: Steps::Labels(labels),
        ..position(id, name, default)
    }
}

const OFF_ON: [&str; 2] = ["erminia-off", "erminia-on"];

pub(crate) static ERMINIA: ModuleType = ModuleType {
    id: "erminia",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        ParamDesc {
            min: -1.0,
            ..position("bender", "erminia-bender", 0.0)
        },
        position("bend-dco", "erminia-bend-dco", 1.0),
        position("bend-vcf", "erminia-bend-vcf", 0.0),
        switch(
            "octave",
            "erminia-octave",
            &[
                "erminia-octave-down",
                "erminia-octave-normal",
                "erminia-octave-up",
            ],
            1.0,
        ),
        switch("lfo-trig", "erminia-lfo-trig", &OFF_ON, 0.0),
        position("lfo-rate", "erminia-lfo-rate", 0.5),
        position("lfo-delay", "erminia-lfo-delay", 0.0),
        switch(
            "lfo-mode",
            "erminia-lfo-mode",
            &["erminia-lfo-mode-auto", "erminia-lfo-mode-man"],
            0.0,
        ),
        switch(
            "range",
            "erminia-range",
            &["erminia-range-16", "erminia-range-8", "erminia-range-4"],
            1.0,
        ),
        position("dco-lfo", "erminia-dco-lfo", 0.0),
        position("pwm", "erminia-pwm", 0.0),
        switch(
            "pwm-mode",
            "erminia-pwm-mode",
            &[
                "erminia-pwm-mode-lfo",
                "erminia-pwm-mode-man",
                "erminia-pwm-mode-env",
            ],
            1.0,
        ),
        switch("pulse", "erminia-pulse", &OFF_ON, 0.0),
        switch("saw", "erminia-saw", &OFF_ON, 1.0),
        switch("sub", "erminia-sub", &OFF_ON, 0.0),
        position("sub-level", "erminia-sub-level", 0.0),
        position("noise", "erminia-noise", 0.0),
        switch(
            "hpf",
            "erminia-hpf",
            &[
                "erminia-hpf-0",
                "erminia-hpf-1",
                "erminia-hpf-2",
                "erminia-hpf-3",
            ],
            0.0,
        ),
        position("vcf-freq", "erminia-vcf-freq", 1.0),
        position("vcf-res", "erminia-vcf-res", 0.0),
        position("vcf-env", "erminia-vcf-env", 0.0),
        switch(
            "vcf-polarity",
            "erminia-vcf-polarity",
            &["erminia-vcf-polarity-plus", "erminia-vcf-polarity-minus"],
            0.0,
        ),
        position("vcf-lfo", "erminia-vcf-lfo", 0.0),
        position("vcf-kybd", "erminia-vcf-kybd", 0.0),
        switch(
            "vca-mode",
            "erminia-vca-mode",
            &["erminia-vca-mode-env", "erminia-vca-mode-gate"],
            0.0,
        ),
        // 0 dB
        position("vca-level", "erminia-vca-level", 5.0 / 6.0),
        position("attack", "erminia-attack", 0.0),
        position("decay", "erminia-decay", 0.5),
        position("sustain", "erminia-sustain", 1.0),
        position("release", "erminia-release", 0.3),
        switch("chorus-1", "erminia-chorus-1", &OFF_ON, 0.0),
        switch("chorus-2", "erminia-chorus-2", &OFF_ON, 0.0),
        ParamDesc {
            min: -50.0,
            max: 50.0,
            unit: Some(Unit::Cents),
            ..position("tune", "erminia-tune", 0.0)
        },
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const BENDER: usize = 0;
const BEND_DCO: usize = 1;
const LFO_TRIG: usize = 4;
const LFO_RATE: usize = 5;
const LFO_DELAY: usize = 6;
const LFO_MODE: usize = 7;
const RANGE: usize = 8;
const DCO_LFO: usize = 9;
const PWM: usize = 10;
const PWM_MODE: usize = 11;
const PULSE: usize = 12;
const SAW: usize = 13;
const SUB: usize = 14;
const SUB_LEVEL: usize = 15;
const NOISE: usize = 16;
const VCA_MODE: usize = 24;
const ATTACK: usize = 26;
const DECAY: usize = 27;
const SUSTAIN: usize = 28;
const RELEASE: usize = 29;
const TUNE: usize = 32;
const PARAMS: usize = 33;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ErminiaState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for ErminiaState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| ERMINIA.params[i].default),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for ErminiaState {
    fn module_type(&self) -> &'static ModuleType {
        &ERMINIA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Erminia::new(self, setup.fs))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Erminia(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Erminia(NotePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Erminia(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const VOICES: usize = 6;

/// The master oscillator at TUNE's middle (p. 14), the port's A4 at 440 Hz.
const MASTER_HZ: f64 = 1_902_810.0;
const A4_HZ: f64 = 440.0;
/// RANGE's 16', 8', 4'.
const RANGES: [f64; 3] = [0.5, 1.0, 2.0];
/// The counters' 16 bits.
const LONGEST_DIVISOR: f64 = 65535.0;

/// TP3: the saw falls from 0 V to −12 V at every pitch.
const SAW_PP: f64 = 12.0;
/// IC45's low output, the comparator on ±15 V.
const RAIL: f64 = 13.5;
/// D1 and D2.
const DIODE_V: f64 = 0.6;
/// R37 + R24; with the saw off TR3 grounds their junction, leaving R24.
const R_SAW: f64 = 15e3 + 68e3;
const R_SAW_OFF: f64 = 68e3;
/// R28 + R25 through D2.
const R_PULSE: f64 = 39e3 + 56e3;
/// R22 through D1.
const R_SUB: f64 = 47e3;
/// R21.
const R_NOISE: f64 = 39e3;
/// R23, and C5 into R14 and R6 (the filter's input).
const G_LOAD: f64 = 1.0 / 10e3 + 1.0 / (10e3 + 560.0);
/// TR4's swing at SUB full.
const SUB_V: f64 = 12.0;
/// TP23 at NOISE full.
const NOISE_PP: f64 = 5.0;
/// The noise's xorshift seed.
const NOISE_SEED: u32 = 2463534242;
/// C5 10 µF into R14 + R6.
const C5_TAU_S: f64 = 10e-6 * (10e3 + 560.0);

const ATTACK_S: [f64; 2] = [1e-3, 3.0];
/// The decay's and the release's, each to −60 dB.
const FALL_S: [f64; 2] = [2e-3, 12.0];
const LFO_HZ: [f64; 2] = [0.3, 20.0];
/// The master clock's swing at DCO LFO full (p. 14).
const LFO_CENTS: f64 = 300.0;
/// TP20's ramp at DELAY TIME full, −12 V to 7 V; the LFO is silent below 1 V.
const DELAY_RAMP_S: f64 = 3.0;
const DELAY_SILENT: f64 = 13.0 / 19.0;
/// R47 into C9.
const VCA_TAU_S: f64 = 5.6e3 * 0.22e-6;
/// The bender at its end with BEND SENS DCO full (adjustment 3).
const BEND_CENTS: f64 = 700.0;

/// `low` at `p` 0 to `high` at 1, exponential.
fn sweep(p: f32, [low, high]: [f64; 2]) -> f64 {
    low * (high / low).powf(f64::from(p))
}

/// The counter's divisor for the key at the range: the master clock over the equal-tempered key,
/// to the nearest integer, as the CPU's table.
fn divisor(key: u8, range: f64) -> f64 {
    let hz = A4_HZ * ((f64::from(key) - 69.0) / 12.0).exp2() * range;
    (MASTER_HZ / hz).round().clamp(1.0, LONGEST_DIVISOR)
}

/// The bender (−1 … 1) through BEND SENS DCO (VR4, 10k A) loaded by R6 22k and R4 1k, in cents.
fn bend_cents(lever: f64, depth: f32) -> f64 {
    let lower = 10e3 * taper_a(f64::from(depth));
    let loaded = 1.0 / (1.0 / lower + 1.0 / 23e3);
    BEND_CENTS * lever * loaded / (10e3 - lower + loaded)
}

/// What the voices read, from the panel.
struct Controls {
    /// TUNE and the bender, in cents on the master clock.
    cents: f64,
    lfo_cents: f64,
    lfo_hz: f64,
    delay_s: f64,
    /// LFO TRIG's held in MAN, `None` in AUTO.
    trigger: Option<bool>,
    pwm: f64,
    pwm_mode: usize,
    mixer: Mixer,
    gate_mode: bool,
    rates: Ir3r01Rates,
    range: f64,
}

impl Controls {
    fn new(params: &[f32; PARAMS], bend: f64, fs: f64) -> Self {
        let on = |index: usize| params[index] >= 0.5;
        let sub = f64::from(params[SUB_LEVEL]) * SUB_V;
        Self {
            cents: f64::from(params[TUNE]) + bend_cents(bend, params[BEND_DCO]),
            lfo_cents: LFO_CENTS * f64::from(params[DCO_LFO]),
            lfo_hz: sweep(params[LFO_RATE], LFO_HZ),
            delay_s: DELAY_RAMP_S * f64::from(params[LFO_DELAY]),
            trigger: on(LFO_MODE).then(|| on(LFO_TRIG)),
            pwm: f64::from(params[PWM]),
            pwm_mode: (params[PWM_MODE] as usize).min(2),
            mixer: Mixer {
                saw: on(SAW),
                pulse: on(PULSE),
                // D1 conducts only for a swing past its drop
                sub: if on(SUB) && (sub > DIODE_V) { sub } else { 0.0 },
                noise: f64::from(params[NOISE]) * NOISE_PP / 2.0,
            },
            gate_mode: on(VCA_MODE),
            rates: Ir3r01Rates::new(
                sweep(params[ATTACK], ATTACK_S),
                sweep(params[DECAY], FALL_S),
                sweep(params[RELEASE], FALL_S),
                f64::from(params[SUSTAIN]),
                fs,
            ),
            range: RANGES[(params[RANGE] as usize).min(2)],
        }
    }
}

/// Node M: the sources' branches into R23 and C5's load, each by its resistor; D2 and D1 pass
/// the pulse's and the sub's low halves only.
#[derive(Clone, Copy)]
struct Mixer {
    saw: bool,
    pulse: bool,
    /// The sub's swing in volts, 0 off.
    sub: f64,
    /// The noise's peak in volts.
    noise: f64,
}

/// What the switches leave conducting at an instant.
#[derive(Clone, Copy)]
struct Branches {
    sub_low: bool,
    pulse_low: bool,
}

impl Mixer {
    /// The current into M without the saw, and the conductance M sees.
    fn sum(&self, at: Branches, noise_v: f64) -> (f64, f64) {
        let mut current = noise_v / R_NOISE;
        let mut conductance = G_LOAD
            + 1.0 / R_NOISE
            + if self.saw {
                1.0 / R_SAW
            } else {
                1.0 / R_SAW_OFF
            };
        if self.pulse && at.pulse_low {
            current += (DIODE_V - RAIL) / R_PULSE;
            conductance += 1.0 / R_PULSE;
        }
        if (self.sub > 0.0) && at.sub_low {
            current += (DIODE_V - self.sub) / R_SUB;
            conductance += 1.0 / R_SUB;
        }
        (current, conductance)
    }

    /// M's volts with the saw at `frac` of its fall.
    fn node(&self, frac: f64, at: Branches, noise_v: f64) -> f64 {
        let (current, conductance) = self.sum(at, noise_v);
        let saw = if self.saw { SAW_PP * frac / R_SAW } else { 0.0 };
        (current - saw) / conductance
    }

    /// M's change a period of the saw.
    fn slope(&self, at: Branches) -> f64 {
        if self.saw {
            -SAW_PP / R_SAW / self.sum(at, 0.0).1
        } else {
            0.0
        }
    }
}

struct Voice {
    key: u8,
    divisor: f64,
    /// The counter's place in its period, 0 to 1.
    phase: f64,
    branches: Branches,
    edges: BlepEdges,
    /// C5's high pass: its last input and its output.
    c5: (f64, f64),
    envelope: Ir3r01,
    c9: f64,
    /// Its note faded out since the last start.
    faded: bool,
}

impl Voice {
    fn new() -> Self {
        Self {
            key: 69,
            divisor: divisor(69, 1.0),
            phase: 0.0,
            branches: Branches {
                sub_low: false,
                pulse_low: false,
            },
            edges: BlepEdges::new(),
            c5: (0.0, 0.0),
            envelope: Ir3r01::default(),
            c9: 0.0,
            faded: false,
        }
    }

    /// The key's divisor; a note after a fade from silence, else from where the envelope stands.
    fn start(&mut self, key: u8, range: f64) {
        self.key = key;
        self.divisor = divisor(key, range);
        if self.faded {
            self.envelope = Ir3r01::default();
            self.c9 = 0.0;
            self.faded = false;
        }
        self.envelope.retrigger();
    }

    /// Node M one sample on, band-limited, `LATENCY` samples late: the counter's edge resets the
    /// saw, toggles the sub's flip-flop and turns the comparator low; the comparator turns high
    /// when the saw falls past the PWM voltage, at `low_part` of the period. Each edge's jump
    /// and change of slope take `Blep`'s residuals at its time.
    fn dco(
        &mut self,
        blep: &BlepTable,
        mixer: &Mixer,
        step: f64,
        low_part: f64,
        noise_v: f64,
    ) -> f64 {
        let edge = |edges: &mut BlepEdges, before: f64, frac: [f64; 2], at: [Branches; 2]| {
            let jump = mixer.node(frac[1], at[1], 0.0) - mixer.node(frac[0], at[0], 0.0);
            let slope = (mixer.slope(at[1]) - mixer.slope(at[0])) * step;
            edges.add(blep, before, jump as f32, slope as f32);
        };
        let start = self.phase;
        // a moving PWM voltage may cross the saw itself: taken at the sample's start
        let low = start < low_part;
        if low != self.branches.pulse_low {
            let after = Branches {
                pulse_low: low,
                ..self.branches
            };
            edge(&mut self.edges, 1.0, [start; 2], [self.branches, after]);
            self.branches = after;
        }
        let end = start + step;
        if self.branches.pulse_low && (low_part <= end) {
            let after = Branches {
                pulse_low: false,
                ..self.branches
            };
            let before = (end - low_part) / step;
            edge(
                &mut self.edges,
                before,
                [low_part; 2],
                [self.branches, after],
            );
            self.branches = after;
        }
        self.phase = end;
        if end >= 1.0 {
            self.phase -= 1.0;
            let after = Branches {
                sub_low: !self.branches.sub_low,
                pulse_low: true,
            };
            edge(
                &mut self.edges,
                self.phase / step,
                [1.0, 0.0],
                [self.branches, after],
            );
            self.branches = after;
            if low_part <= self.phase {
                let after = Branches {
                    pulse_low: false,
                    ..self.branches
                };
                let before = (self.phase - low_part) / step;
                edge(
                    &mut self.edges,
                    before,
                    [low_part; 2],
                    [self.branches, after],
                );
                self.branches = after;
            }
        }
        let naive = mixer.node(self.phase, self.branches, noise_v);
        f64::from(self.edges.push(naive as f32))
    }
}

struct Erminia {
    fs: f64,
    blep: BlepTable,
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    params: [f32; PARAMS],
    /// The bender, −1 … 1, from its control or MIDI's pitch bend.
    bend: f64,
    controls: Controls,
    policy: VoicePolicy,
    slots: [Slot<u8>; VOICES],
    /// The channel the cyclic assignment tries first.
    next: usize,
    voices: [Voice; VOICES],
    noise: Noise,
    lfo_phase: f64,
    /// Seconds since TOTAL GATE's last rise, `None` before the first.
    since_gate: Option<f64>,
    total_gate: bool,
    c5_pole: f64,
    c9_factor: f64,
}

impl Erminia {
    fn new(state: &ErminiaState, fs: f64) -> Self {
        let params = state.params;
        let bend = f64::from(params[BENDER]);
        Self {
            fs,
            blep: BlepTable::new(),
            patterns: state.patterns.clone(),
            player: NotePlayer::new(),
            params,
            bend,
            controls: Controls::new(&params, bend, fs),
            policy: VoicePolicy::new(fs),
            slots: std::array::from_fn(|_| Slot::new(69)),
            next: 0,
            voices: std::array::from_fn(|_| Voice::new()),
            noise: Noise::new(NOISE_SEED),
            lfo_phase: 0.0,
            since_gate: None,
            total_gate: false,
            c5_pole: time::decay_multiplier(C5_TAU_S, fs),
            c9_factor: time::one_pole_factor(VCA_TAU_S, fs),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        if index == BENDER {
            self.bend = f64::from(value);
        }
        self.panel_moved();
    }

    fn panel_moved(&mut self) {
        self.controls = Controls::new(&self.params, self.bend, self.fs);
        for voice in &mut self.voices {
            voice.divisor = divisor(voice.key, self.controls.range);
        }
    }

    /// The triangle (IC11, IC12) under the delay's VCA (IC14), −1 … 1: TOTAL GATE's rise (the
    /// first key after none, or LFO TRIG in MAN) restarts TP20's ramp, silent for 13/19 of it,
    /// then opening linearly; in MAN the LFO is 0 while LFO TRIG is up.
    fn lfo(&mut self) -> f64 {
        let c = &self.controls;
        self.lfo_phase = (self.lfo_phase + c.lfo_hz / self.fs).fract();
        let gate = c
            .trigger
            .unwrap_or_else(|| self.slots.iter().any(Slot::held));
        if gate && !self.total_gate {
            self.since_gate = Some(0.0);
        }
        self.total_gate = gate;
        let Some(since) = self.since_gate.as_mut() else {
            return 0.0;
        };
        let level = if c.delay_s > 0.0 {
            ((*since / c.delay_s - DELAY_SILENT) / (1.0 - DELAY_SILENT)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        *since += 1.0 / self.fs;
        if c.trigger == Some(false) {
            return 0.0;
        }
        let triangle = 1.0 - 4.0 * ((self.lfo_phase + 0.25).fract() - 0.5).abs();
        triangle * level
    }

    /// The master oscillator's Hz with the delayed LFO at `l`: TUNE, the bender and the LFO in
    /// cents, moving every voice alike.
    fn clock(&self, l: f64) -> f64 {
        let c = &self.controls;
        MASTER_HZ * ((c.cents + c.lfo_cents * l) / 1200.0).exp2()
    }

    // shortcut: the output is node M's volts under C9, the filter passing it through, until the
    // filter and the VCA's tanh give TP4's volts and the output's full scale.
    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        for i in frames {
            let l = self.lfo();
            let clock = self.clock(l);
            let c = &self.controls;
            let noise_v = c.mixer.noise * f64::from(self.noise.next().expect("endless"));
            let mut sum = 0.0;
            for (slot, voice) in self.slots.iter_mut().zip(&mut self.voices) {
                let share = match self.policy.tick(slot) {
                    Turn::Start => {
                        voice.start(slot.note, c.range);
                        1.0
                    }
                    Turn::Sound(share) => share,
                };
                if !slot.sounding {
                    continue;
                }
                voice.faded |= share < 1.0;
                let e = voice.envelope.tick(&c.rates, slot.gate);
                let x = match c.pwm_mode {
                    0 => c.pwm * (1.0 + l) / 2.0,
                    1 => c.pwm,
                    _ => c.pwm * e,
                };
                // a key past the machine's can pass the Nyquist frequency
                let step = (clock / voice.divisor / self.fs).min(0.5);
                let m = voice.dco(&self.blep, &c.mixer, step, 0.5 - 0.45 * x, noise_v);
                let (last, y) = &mut voice.c5;
                *y = self.c5_pole * (*y + m - *last);
                *last = m;
                let target = if c.gate_mode {
                    f64::from(u8::from(slot.gate))
                } else {
                    e
                };
                voice.c9 += (target - voice.c9) * self.c9_factor;
                let end = f64::from(END_LEVEL);
                if (!slot.gate) && (voice.c9 < end) && (target < end) {
                    voice.c9 = 0.0;
                    slot.sounding = false;
                }
                sum += share * (voice.c5.1 * voice.c9) as f32;
            }
            outputs[0][i] = sum;
            outputs[1][i] = sum;
        }
    }

    fn end_all(&mut self) {
        self.player.end_all(&mut |_| {});
        VoicePolicy::release_all(&mut self.slots);
    }
}

/// A pattern's or a MIDI note on the voices; velocity, cutoff and balance are not heard.
fn play(policy: &mut VoicePolicy, slots: &mut [Slot<u8>], next: &mut usize, play: Play) {
    match play {
        Play::On { key, .. } => policy.note_on_cyclic(slots, next, key),
        Play::Off { key } => VoicePolicy::release(slots, |&note| note == key),
    }
}

impl Module for Erminia {
    fn process(&mut self, block: &mut Block<'_>) {
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.render(&mut block.outputs, start..event.frame);
            start = event.frame;
            let Self {
                player,
                patterns,
                policy,
                slots,
                next,
                ..
            } = self;
            let mut on_voices = |kind: Play| play(policy, slots, next, kind);
            match event.kind {
                EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => on_voices(Play::On {
                    key,
                    velocity,
                    cutoff: 64,
                    balance: 64,
                }),
                EventKind::Midi(Midi::NoteOff { key, .. }) => on_voices(Play::Off { key }),
                EventKind::Midi(Midi::PitchBend { value, .. }) => {
                    self.bend = ((f64::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0);
                    self.panel_moved();
                }
                EventKind::Param { index, value } => self.set_param(usize::from(index), value),
                EventKind::Step {
                    sixteenth,
                    sequence: false,
                    ..
                } => {
                    let pattern = &patterns[usize::from(player.playing())];
                    player.step(pattern, sixteenth, &mut on_voices);
                }
                EventKind::Pattern { index, since } => player.pattern(index, since, &mut on_voices),
                EventKind::Chord(chord) => player.chord(chord),
                EventKind::Play | EventKind::Stop => self.end_all(),
                EventKind::Midi(_) | EventKind::Step { .. } => {}
            }
        }
        let frames = block.frames();
        self.render(&mut block.outputs, start..frames);
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, NotePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.end_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::{BLOCK, note, note_off, process};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};

    fn module(params: &[(usize, f32)], fs: f64) -> Erminia {
        let mut state = ErminiaState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        Erminia::new(&state, fs)
    }

    /// The module's output over `seconds` with the key held from the start.
    fn held(params: &[(usize, f32)], key: u8, seconds: f64, fs: f64) -> Vec<f32> {
        let len = (seconds * fs) as usize;
        process(&mut module(params, fs), len, BLOCK, &[(0, note(key, 100))])
    }

    /// The rising crossings of the middle between the signal's extremes, between samples
    /// linearly.
    fn crossings(signal: &[f32]) -> Vec<f64> {
        let top = signal.iter().fold(f32::MIN, |a, &b| a.max(b));
        let bottom = signal.iter().fold(f32::MAX, |a, &b| a.min(b));
        let mean = f64::from(top + bottom) / 2.0;
        (signal.windows(2).enumerate())
            .filter_map(|(i, pair)| {
                let (a, b) = (f64::from(pair[0]) - mean, f64::from(pair[1]) - mean);
                ((a < 0.0) && (b >= 0.0)).then(|| i as f64 + a / (a - b))
            })
            .collect()
    }

    /// The saw's pitch from its falls through the mean, mid-ramp, where linear interpolation
    /// between samples is exact but for the edges' far ripples.
    fn saw_hz(signal: &[f32], fs: f64) -> f64 {
        let inverted: Vec<f32> = signal.iter().map(|&x| -x).collect();
        period_frequency(&inverted, fs).unwrap()
    }

    fn cents(hz: f64, reference_hz: f64) -> f64 {
        1200.0 * (hz / reference_hz).log2()
    }

    /// From `from_s` on: C5's high pass settles with a time constant of 0.106 s.
    fn steady(signal: &[f32], from_s: f64, fs: f64) -> &[f32] {
        &signal[(from_s * fs) as usize..]
    }

    #[test]
    fn divisors_are_the_nearest_integers_and_every_key_sounds_at_its_divisor() {
        for (range, key, expected) in [
            (0, 36, 58184.0),
            (1, 36, 29092.0),
            (1, 69, 4325.0),
            (1, 96, 909.0),
            (2, 96, 455.0),
        ] {
            assert_eq!(divisor(key, RANGES[range]), expected, "key {key}");
        }
        for fs in RATES {
            for (range, &factor) in RANGES.iter().enumerate() {
                for key in 36..=96 {
                    let y = held(&[(RANGE, range as f32)], key, 1.75, fs);
                    let hz = saw_hz(steady(&y, 1.5, fs), fs);
                    let off = cents(hz, MASTER_HZ / divisor(key, factor));
                    assert!(off.abs() < 0.01, "{fs} Hz, range {range}, key {key}: {off}");
                }
            }
        }
    }

    #[test]
    fn tune_and_the_bender_move_the_master_clock_to_their_ends() {
        for fs in RATES {
            let exact = MASTER_HZ / divisor(69, 1.0);
            let pitch = |params: &[(usize, f32)], events: &[(usize, EventKind)]| {
                let mut events = events.to_vec();
                events.push((0, note(69, 100)));
                let y = process(
                    &mut module(params, fs),
                    (1.75 * fs) as usize,
                    BLOCK,
                    &events,
                );
                cents(saw_hz(steady(&y, 1.5, fs), fs), exact)
            };
            for (params, expected) in [
                (vec![(TUNE, -50.0)], -50.0),
                (vec![(TUNE, 50.0)], 50.0),
                (vec![(BENDER, -1.0)], -700.0),
                (vec![(BENDER, 1.0)], 700.0),
            ] {
                let off = pitch(&params, &[]) - expected;
                assert!(off.abs() < 0.1, "{fs} Hz, {params:?}: {off}");
            }
            let bend = |value| EventKind::Midi(Midi::PitchBend { channel: 0, value });
            let down = pitch(&[], &[(0, bend(0))]);
            let up = pitch(&[], &[(0, bend(16383))]);
            assert!((down + 700.0).abs() < 0.1, "{fs} Hz: {down}");
            assert!((up - 700.0 * 8191.0 / 8192.0).abs() < 0.1, "{fs} Hz: {up}");
        }
    }

    #[test]
    fn the_lfo_at_its_peaks_and_dco_lfo_full_moves_the_clock_300_cents_each_way() {
        for fs in RATES {
            let triangle = lfo(&[(LFO_RATE, 1.0)], 0.06, fs);
            let highest = triangle.iter().fold(f32::MIN, |a, &b| a.max(b));
            let lowest = triangle.iter().fold(f32::MAX, |a, &b| a.min(b));
            // 20 Hz moves the triangle 0.004 a sample at 44100 Hz
            assert!((highest > 0.998) && (lowest < -0.998), "{fs} Hz");
            let module = module(&[(DCO_LFO, 1.0)], fs);
            for (l, expected) in [(1.0, 300.0), (-1.0, -300.0)] {
                let off = cents(module.clock(l), MASTER_HZ) - expected;
                assert!(off.abs() < 0.1, "{fs} Hz, {l}: {off}");
            }
        }
    }

    /// Saw, pulse at 50 % and 95 %, sub alone, at full.
    const WAVES: [&[(usize, f32)]; 4] = [
        &[],
        &[(SAW, 0.0), (PULSE, 1.0)],
        &[(SAW, 0.0), (PULSE, 1.0), (PWM, 1.0)],
        &[(SAW, 0.0), (SUB, 1.0), (SUB_LEVEL, 1.0)],
    ];

    #[test]
    fn saw_pulse_and_sub_alias_at_most_80_db_down_to_c7_at_4_feet() {
        for fs in RATES {
            for (range, key) in [(0, 36), (1, 36), (1, 69), (1, 96), (2, 96)] {
                let hz = MASTER_HZ / divisor(key, RANGES[range]);
                for (wave, params) in WAVES.iter().enumerate() {
                    let mut params = params.to_vec();
                    params.push((RANGE, range as f32));
                    let fundamental = if wave == 3 { hz / 2.0 } else { hz };
                    // alias_db parts harmonics 32 bins apart; C5's settling stays under 20 Hz
                    let len = (40.0 * fs / fundamental).log2().ceil().exp2().max(65536.0);
                    let y = held(&params, key, 1.01 + len / fs, fs);
                    let alias = alias_db(steady(&y, 1.0, fs), fundamental, fs);
                    assert!(
                        alias <= -80.0,
                        "{fs} Hz, key {key} range {range} wave {wave}: {alias}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pulse_is_high_for_half_to_95_percent_of_the_period() {
        for fs in RATES {
            for (pwm, expected) in [(0.0, 0.5), (0.5, 0.725), (1.0, 0.95)] {
                let y = held(&[(SAW, 0.0), (PULSE, 1.0), (PWM, pwm)], 57, 1.1, fs);
                let y = steady(&y, 1.0, fs);
                let rises = crossings(y);
                let falls = crossings(&y.iter().map(|&x| -x).collect::<Vec<_>>());
                let period = (rises[rises.len() - 1] - rises[0]) / (rises.len() - 1) as f64;
                let first_fall = falls.iter().find(|&&fall| fall > rises[0]).unwrap();
                let high = (first_fall - rises[0]) / period;
                assert!(
                    (high - expected).abs() < 0.001,
                    "{fs} Hz, PWM {pwm}: {high}"
                );
            }
        }
    }

    #[test]
    fn each_source_alone_swings_node_m_as_the_mixer_gives() {
        let sources: [(&[(usize, f32)], f64); 4] = [
            (WAVES[0], 0.721),
            (WAVES[1], 0.653),
            (WAVES[3], 1.128),
            (&[(SAW, 0.0), (NOISE, 1.0)], 0.550),
        ];
        for fs in RATES {
            for (params, expected) in sources {
                let y = held(params, 57, 2.0, fs);
                let y = steady(&y, 1.0, fs);
                let top = y.iter().fold(f32::MIN, |a, &b| a.max(b));
                let bottom = y.iter().fold(f32::MAX, |a, &b| a.min(b));
                let swing = f64::from(top - bottom);
                assert!(
                    (swing / expected - 1.0).abs() < 0.01,
                    "{fs} Hz, {params:?}: {swing}"
                );
            }
        }
    }

    /// Seconds from the first level to the envelope's crossing of `level`, from the sample before
    /// it on the exponential through that one and its predecessor toward `asymptote`.
    fn envelope_time(levels: &[f64], level: f64, asymptote: f64, fs: f64) -> f64 {
        let n = (levels.iter())
            .position(|&x| (x - level) * (levels[0] - level) <= 0.0)
            .unwrap();
        let ratio = (asymptote - levels[n - 1]) / (asymptote - levels[n - 2]);
        let rest = ((asymptote - level) / (asymptote - levels[n - 1])).ln() / ratio.ln();
        ((n - 1) as f64 + rest) / fs
    }

    #[test]
    fn attack_reaches_the_peak_and_decay_and_release_fall_60_db_in_their_times() {
        for fs in RATES {
            for p in [0.0, 1.0] {
                let expected = [sweep(p, ATTACK_S), sweep(p, FALL_S)];
                let rates = Ir3r01Rates::new(expected[0], expected[1], expected[1], 0.0, fs);
                let mut envelope = Ir3r01::default();
                let mut attack = vec![0.0];
                while attack[attack.len() - 1] < 1.0 {
                    attack.push(envelope.tick(&rates, true));
                }
                let attack_s = envelope_time(&attack, 1.0, 1.5, fs);
                let len = (13.0 * fs) as usize;
                let mut decay = vec![1.0];
                decay.extend((0..len).map(|_| envelope.tick(&rates, true)));
                let decay_s = envelope_time(&decay, 1e-3, 0.0, fs);
                let mut release = vec![1.0];
                let mut envelope = Ir3r01::default();
                while envelope.tick(&rates, true) < 1.0 {}
                release.extend((0..len).map(|_| envelope.tick(&rates, false)));
                let release_s = envelope_time(&release, 1e-3, 0.0, fs);
                for (time, expected) in [(attack_s, expected[0]), (decay_s, expected[1])] {
                    assert!((time / expected - 1.0).abs() < 0.01, "{fs} Hz, {p}: {time}");
                }
                assert!((release_s / expected[1] - 1.0).abs() < 0.01, "{fs} Hz, {p}");
            }
        }
    }

    /// The LFO's output over `seconds`, LFO TRIG held in MAN from the start.
    fn lfo(params: &[(usize, f32)], seconds: f64, fs: f64) -> Vec<f32> {
        let mut params = params.to_vec();
        params.extend([(LFO_MODE, 1.0), (LFO_TRIG, 1.0)]);
        let mut module = module(&params, fs);
        (0..(seconds * fs) as usize)
            .map(|_| module.lfo() as f32)
            .collect()
    }

    #[test]
    fn lfo_runs_from_03_to_20_hz() {
        for fs in RATES {
            for (rate, expected) in [(0.0, 0.3), (1.0, 20.0)] {
                let hz = period_frequency(&lfo(&[(LFO_RATE, rate)], 10.0, fs), fs).unwrap();
                assert!((hz / expected - 1.0).abs() < 0.001, "{fs} Hz, {rate}: {hz}");
            }
        }
    }

    #[test]
    fn delay_at_full_keeps_the_lfo_silent_to_2_05_s_and_opens_it_fully_at_3_s() {
        for fs in RATES {
            // the first key after none restarts the ramp; a release does not close it
            let mut module = module(&[(LFO_DELAY, 1.0), (LFO_RATE, 1.0)], fs);
            let Erminia {
                policy,
                slots,
                next,
                ..
            } = &mut module;
            play(
                policy,
                slots,
                next,
                Play::On {
                    key: 60,
                    velocity: 100,
                    cutoff: 64,
                    balance: 64,
                },
            );
            let mut levels = Vec::new();
            for n in 0..(3.5 * fs) as usize {
                if n == (0.5 * fs) as usize {
                    VoicePolicy::release_all(&mut module.slots);
                }
                levels.push(module.lfo().abs());
            }
            let opens = levels.iter().position(|&x| x > 0.0).unwrap() as f64 / fs;
            let full = levels.iter().position(|&x| x > 0.999).unwrap() as f64 / fs;
            assert!((opens / 2.0526 - 1.0).abs() < 0.01, "{fs} Hz: {opens}");
            assert!((full / 3.0 - 1.0).abs() < 0.01, "{fs} Hz: {full}");
        }
    }

    #[test]
    fn gate_mode_rises_10_to_90_percent_in_2_7_ms() {
        for fs in RATES {
            let mut module = module(&[(VCA_MODE, 1.0)], fs);
            let mut out = [vec![0.0; 1], vec![0.0; 1]];
            let Erminia {
                policy,
                slots,
                next,
                ..
            } = &mut module;
            play(
                policy,
                slots,
                next,
                Play::On {
                    key: 60,
                    velocity: 100,
                    cutoff: 64,
                    balance: 64,
                },
            );
            let c9: Vec<f64> = (0..(0.02 * fs) as usize)
                .map(|_| {
                    let [left, right] = &mut out;
                    module.render(&mut [left, right], 0..1);
                    module.voices[0].c9
                })
                .collect();
            let at = |level: f64| {
                let n = c9.iter().position(|&x| x >= level).unwrap();
                (n - 1) as f64 + (level - c9[n - 1]) / (c9[n] - c9[n - 1])
            };
            let ms = 1000.0 * (at(0.9) - at(0.1)) / fs;
            assert!((ms / 2.707 - 1.0).abs() < 0.01, "{fs} Hz: {ms}");
        }
    }

    #[test]
    fn channels_are_assigned_cyclically_and_the_first_held_is_stolen() {
        let mut module = module(&[], 48000.0);
        let mut out = [vec![0.0; 1], vec![0.0; 1]];
        let mut channels = Vec::new();
        let on = |key| Play::On {
            key,
            velocity: 100,
            cutoff: 64,
            balance: 64,
        };
        let keys = [
            on(60),
            on(62),
            on(64),
            Play::Off { key: 62 },
            on(65),
            on(67),
            on(69),
            on(71),
            on(72),
        ];
        for kind in keys {
            let Erminia {
                policy,
                slots,
                next,
                ..
            } = &mut module;
            play(policy, slots, next, kind);
            if let Play::On { .. } = kind {
                channels.push((*next + VOICES - 1) % VOICES + 1);
            }
            for _ in 0..100 {
                let [left, right] = &mut out;
                module.render(&mut [left, right], 0..1);
            }
        }
        assert_eq!(channels, [1, 2, 3, 4, 5, 6, 2, 1]);
        let sounding: Vec<u8> = module.slots.iter().map(|slot| slot.note).collect();
        assert_eq!(
            sounding,
            [72, 71, 64, 65, 67, 69],
            "the stolen voice after its fade"
        );
    }

    #[test]
    fn velocity_is_not_heard() {
        let fs = 48000.0;
        let play = |velocity| {
            process(
                &mut module(&[], fs),
                4800,
                BLOCK,
                &[(0, note(60, velocity))],
            )
        };
        assert_eq!(play(1), play(127));
    }

    #[test]
    fn a_released_note_ends_at_exactly_0() {
        for fs in RATES {
            for params in [vec![(RELEASE, 1.0)], vec![(RELEASE, 1.0), (VCA_MODE, 1.0)]] {
                let len = (26.5 * fs) as usize;
                let events = [(0, note(60, 100)), ((0.5 * fs) as usize, note_off(60))];
                let y = process(&mut module(&params, fs), len, BLOCK, &events);
                let silent = silent_from(&y).expect("the tail ends") as f64 / fs;
                assert!(
                    silent < 0.5 + 2.0 * 12.0 + 1.0,
                    "{fs} Hz, {params:?}: {silent}"
                );
            }
        }
    }

    #[test]
    fn no_nan_with_every_control_at_its_ends_and_six_voices_stolen_at_once() {
        for fs in RATES {
            let ends = |pick: fn(&ParamDesc) -> f32| -> Vec<(usize, f32)> {
                (ERMINIA.params.iter().enumerate())
                    .map(|(index, desc)| (index, pick(desc)))
                    .collect()
            };
            for params in [ends(|desc| desc.min), ends(|desc| desc.max)] {
                let mut events: Vec<(usize, EventKind)> =
                    (0..6).map(|i| (0, note(36 + 12 * i, 100))).collect();
                events.extend((0..6).map(|i| (100, note(127 - i, 100))));
                events.push((
                    200,
                    EventKind::Midi(Midi::PitchBend {
                        channel: 0,
                        value: 16383,
                    }),
                ));
                let y = process(
                    &mut module(&params, fs),
                    (1.0 * fs) as usize,
                    BLOCK,
                    &events,
                );
                assert!(
                    y.iter().all(|x| x.abs() < 15.85),
                    "{fs} Hz: finite, under +24 dBFS"
                );
            }
        }
    }
}
