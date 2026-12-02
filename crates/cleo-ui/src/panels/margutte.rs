//! Margutte's panel: Pattern, Notes, Oscillator, Filter, Envelope.

use super::{Panels, ROLL_HEIGHT, group, knob, octave_switch, param, pattern_group};
use crate::editors::step_roll::{self, ROWS, StepRoll};
use crate::strings::Strings;
use crate::{keys, widgets};
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::Ui;

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    pattern_group(ui, model, strings, uid);
    let roll = (panels.step_rolls.entry(uid)).or_insert_with(|| StepRoll::new(ROWS..=ROWS));
    let piano_roll = group(ui, &strings.get(keys::GROUP_NOTES), |ui| {
        let asked = step_roll::show(ui, strings, roll, model, uid, ROLL_HEIGHT);
        octave_switch(ui, model, strings, uid);
        asked
    });
    let title = strings.get(keys::GROUP_OSCILLATOR);
    group(ui, &title, |ui| {
        widgets::switch(ui, model, strings, param(model, uid, "waveform", &title));
        knob(ui, model, strings, param(model, uid, "tuning", &title));
    });
    for (key, ids) in [
        (keys::GROUP_FILTER, &["cutoff", "resonance", "env-mod"][..]),
        (keys::GROUP_ENVELOPE, &["decay", "accent"]),
    ] {
        let title = strings.get(key);
        group(ui, &title, |ui| {
            for id in ids {
                knob(ui, model, strings, param(model, uid, id, &title));
            }
        });
    }
    piano_roll
}

#[cfg(test)]
mod tests {
    use crate::Strings;
    use crate::widgets::value_text;
    use cleo_modules::MODULE_TYPES;

    #[test]
    fn decay_reads_the_filter_envelope_s_time_to_10_percent() {
        let strings = Strings::english();
        let margutte = MODULE_TYPES.iter().find(|t| t.id == "margutte").unwrap();
        let decay = margutte
            .params
            .iter()
            .find(|desc| desc.id == "decay")
            .unwrap();
        assert_eq!(value_text(&strings, decay, 0.0), "168 ms");
        assert_eq!(value_text(&strings, decay, 1.0), "2.40 s");
    }
}
