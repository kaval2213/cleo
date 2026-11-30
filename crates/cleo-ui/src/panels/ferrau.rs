//! Ferrau's panel: Pattern, Notes, String, Vibrato.

use super::{Panels, ROLL_HEIGHT, group, knob, param, pattern_group};
use crate::editors::step_roll::{self, ROWS, StepRoll};
use crate::keys;
use crate::strings::Strings;
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::Ui;

/// The fewest rows the step roll's thumb zooms in to.
const FEWEST_ROWS: f32 = 12.0;

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    pattern_group(ui, model, strings, uid);
    let roll = (panels.step_rolls.entry(uid)).or_insert_with(|| StepRoll::new(FEWEST_ROWS..=ROWS));
    let piano_roll = group(ui, &strings.get(keys::GROUP_NOTES), |ui| {
        step_roll::show(ui, strings, roll, model, uid, ROLL_HEIGHT)
    });
    for (key, ids) in [
        (keys::GROUP_STRING, &["attack-filter", "release-filter"][..]),
        (keys::GROUP_VIBRATO, &["vibrato-rate"]),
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
    fn attack_filter_and_rate_read_in_hz() {
        let strings = Strings::english();
        let ferrau = MODULE_TYPES.iter().find(|t| t.id == "ferrau").unwrap();
        let text = |id: &str, position: f32| {
            let desc = ferrau.params.iter().find(|desc| desc.id == id).unwrap();
            value_text(&strings, desc, position)
        };
        assert_eq!(text("attack-filter", 0.0), "7.02 Hz");
        assert_eq!(text("attack-filter", 127.0), "4.87 kHz");
        assert_eq!(text("release-filter", 58.0), "58");
        assert_eq!(text("vibrato-rate", 0.0), "2.00 Hz");
        assert_eq!(text("vibrato-rate", 127.0), "10.0 Hz");
    }
}
