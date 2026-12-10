//! A strip's controls as the rules see them: a descriptor each, the value in the song and the
//! engine's, and the edit through the model.

use crate::keys;
use cleo_engine::{Band, Control, SendSettings, StripControl, StripId, StripSettings};
use cleo_model::{Model, Song};
use cleo_module::{ParamDesc, Steps};

const fn desc(name: &'static str, default: u8) -> ParamDesc {
    ParamDesc {
        id: name,
        name,
        min: 0.0,
        max: 127.0,
        default: default as f32,
        steps: Steps::Count(128),
        unit: None,
        smoothing_ms: None,
        shown: None,
        automated: true,
    }
}

// The defaults of a new strip and of New's master (the song's).
const VOLUME: ParamDesc = desc(keys::STRIP_VOLUME, 100);
const MASTER_VOLUME: ParamDesc = desc(keys::STRIP_VOLUME, 112);
const PAN: ParamDesc = desc(keys::STRIP_PAN, 64);
const SENDS: [ParamDesc; 3] = [
    desc(keys::STRIP_SEND_1, 100),
    desc(keys::STRIP_SEND_2, 100),
    desc(keys::STRIP_SEND_3, 100),
];
const BASS: ParamDesc = desc(keys::STRIP_BASS, 64);
const MEDIUM: ParamDesc = desc(keys::STRIP_MEDIUM, 64);
const TREBLE: ParamDesc = desc(keys::STRIP_TREBLE, 64);
const FREQUENCY: ParamDesc = desc(keys::STRIP_FREQUENCY, 28);
const MASTER_FREQUENCY: ParamDesc = desc(keys::STRIP_FREQUENCY, 64);

/// The descriptor of a strip's control; a module parameter's is its module type's.
pub(crate) fn desc_of(song: &Song, strip: StripId, control: Control) -> &'static ParamDesc {
    match (strip, control) {
        (StripId::Node(uid), Control::Param(index)) => {
            &song.track(uid).module.module_type().params[usize::from(index)]
        }
        (StripId::Master, Control::Param(_)) => unreachable!("the master has no parameters"),
        (StripId::Master, Control::Volume) => &MASTER_VOLUME,
        (StripId::Node(_), Control::Volume) => &VOLUME,
        (_, Control::Pan) => &PAN,
        (_, Control::Send(slot)) => &SENDS[slot],
        (_, Control::Band(Band::Bass)) => &BASS,
        (_, Control::Band(Band::Medium)) => &MEDIUM,
        (_, Control::Band(Band::Treble)) => &TREBLE,
        (StripId::Master, Control::MediumFrequency) => &MASTER_FREQUENCY,
        (StripId::Node(_), Control::MediumFrequency) => &FREQUENCY,
    }
}

/// What the engine last published, as the song's value would read.
pub(super) fn published(model: &Model, strip: StripId, control: Control) -> f32 {
    let values = model.values(strip).expect("a live strip");
    match control {
        Control::Param(index) => values.param(usize::from(index)),
        Control::Send(slot) => f32::from(values.send_levels()[slot]),
        _ => f32::from(level(values.settings(), control)),
    }
}

/// The song's value.
pub(crate) fn song_value(model: &Model, strip: StripId, control: Control) -> f32 {
    let song = model.song();
    match (strip, control) {
        (StripId::Node(uid), Control::Param(index)) => {
            song.track(uid).module.params()[usize::from(index)]
        }
        (StripId::Node(uid), Control::Send(slot)) => {
            f32::from(song.track(uid).sends[slot].map_or(0, |send| send.level))
        }
        (StripId::Master, _) => f32::from(level(song.master.strip, control)),
        (StripId::Node(uid), _) => f32::from(level(song.track(uid).strip, control)),
    }
}

/// Edits the control's value through the model.
pub(super) fn edit(model: &mut Model, strip: StripId, control: Control, value: f32) {
    let level = value.round().clamp(0.0, 127.0) as u8;
    let control = match (strip, control) {
        (StripId::Node(uid), Control::Param(index)) => {
            model.set_param(uid, usize::from(index), value);
            return;
        }
        (StripId::Node(uid), Control::Send(slot)) => {
            let send = model.song().track(uid).sends[slot].expect("a level shows with its effect");
            model
                .set_send(uid, slot, Some(SendSettings { level, ..send }))
                .expect("the same effect closes no new loop");
            return;
        }
        (_, Control::Volume) => StripControl::Volume(level),
        (_, Control::Pan) => StripControl::Pan(level),
        (_, Control::Band(band)) => StripControl::Band(band, level),
        (_, Control::MediumFrequency) => StripControl::MediumFrequency(level),
        (StripId::Master, Control::Param(_) | Control::Send(_)) => {
            unreachable!("the master has no parameters and no sends")
        }
    };
    model.set_strip(strip, control);
}

fn level(settings: StripSettings, control: Control) -> u8 {
    match control {
        Control::Volume => settings.volume,
        Control::Pan => settings.pan,
        Control::Band(band) => settings.bands[band as usize],
        Control::MediumFrequency => settings.medium_frequency,
        Control::Param(_) | Control::Send(_) => unreachable!("not a strip setting"),
    }
}
