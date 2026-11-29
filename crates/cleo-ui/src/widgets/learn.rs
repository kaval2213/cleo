//! The learn popup: the MIDI controller that moves a control. Mod+click on a learnable control,
//! or any click on one while the popup is open, opens it there; Learn takes the controller of
//! the next CC the engine sees.

use crate::keys;
use crate::strings::Strings;
use cleo_engine::{Command, Control, PortId, StripId};
use cleo_model::{LearnedControl, Model};
use egui::{ComboBox, Context, DragValue, Event, Id, Popup, PopupCloseBehavior, Response, Ui};

/// The controllers 120–127 are channel mode messages.
const CONTROLLERS: u8 = 119;

/// The one popup's state.
#[derive(Clone, Default)]
struct Learn {
    /// The control it is open on.
    target: Option<Id>,
    /// The pass it last showed in: a click closing it still opens it on the control clicked.
    shown: Option<u64>,
    row: Row,
    /// Learn waits for the engine's next CC.
    waiting: bool,
    /// The controller the engine reported, for the popup's next pass.
    learnt: Option<(PortId, u8, u8)>,
}

/// What the popup edits; off moves nothing and is not saved.
#[derive(Clone, Default, PartialEq)]
struct Row {
    on: bool,
    port: Option<String>,
    channel: Option<u8>,
    controller: u8,
}

fn id() -> Id {
    Id::unique("learn popup")
}

fn state(ctx: &Context) -> Learn {
    ctx.data(|data| data.get_temp(id())).unwrap_or_default()
}

fn store(ctx: &Context, learn: Learn) {
    ctx.data_mut(|data| data.insert_temp(id(), learn));
}

/// Showing now or in the last pass, or closed by this pass's click: a click on a control opens
/// the popup there.
fn open(ctx: &Context, learn: &Learn) -> bool {
    let pass = ctx.cumulative_pass_nr();
    match (learn.target, learn.shown) {
        (Some(_), Some(shown)) => shown + 1 >= pass,
        (None, Some(shown)) => shown == pass,
        (_, None) => false,
    }
}

/// The engine's learned controller, from `Model::drain_recorded`, for the waiting popup.
pub fn learnt(ctx: &Context, controller: (PortId, u8, u8)) {
    let mut learn = state(ctx);
    if learn.waiting {
        learn.learnt = Some(controller);
        store(ctx, learn);
    }
}

/// A press or a click on a control this pass opens the popup rather than acting.
pub(super) fn takes_clicks(ui: &Ui) -> bool {
    let command = ui.input(|input| {
        input.modifiers.command
            || (input.events.iter()).any(|event| {
                matches!(event, Event::PointerButton { modifiers, .. } if modifiers.command)
            })
    });
    command || open(ui.ctx(), &state(ui.ctx()))
}

pub(super) fn is_open_on(ctx: &Context, control: Id) -> bool {
    let learn = state(ctx);
    (learn.target == Some(control)) && open(ctx, &learn)
}

/// Opens the popup on `control`, its row as the song holds it.
pub(super) fn open_on(ctx: &Context, model: &mut Model, control: Id, strip: StripId, of: Control) {
    if state(ctx).waiting {
        model.remote().send(Command::LearnNext(false));
    }
    let row = learned(model, strip, of).map_or_else(Row::default, |learned| Row {
        on: true,
        port: learned.port.clone(),
        channel: learned.channel,
        controller: learned.controller,
    });
    let learn = Learn {
        target: Some(control),
        shown: Some(ctx.cumulative_pass_nr()),
        row,
        ..Learn::default()
    };
    store(ctx, learn);
}

/// The controller moving `control` of `strip`.
pub(super) fn learned(model: &Model, strip: StripId, control: Control) -> Option<&LearnedControl> {
    let all = match strip {
        StripId::Master => &model.song().master.learned,
        StripId::Node(uid) => &model.song().track(uid).learned,
    };
    all.iter().find(|learned| learned.control == control)
}

/// The popup under `response` while it is open on it; Escape or a click outside closes it,
/// keeping what it set.
pub(super) fn popup(
    ctx: &Context,
    model: &mut Model,
    strings: &Strings,
    response: &Response,
    strip: StripId,
    control: Control,
) {
    let mut learn = state(ctx);
    if learn.target != Some(response.id) {
        return;
    }
    if let Some((port, channel, controller)) = learn.learnt.take() {
        if controller > CONTROLLERS {
            model.remote().send(Command::LearnNext(true));
        } else {
            let port = (model.inputs().iter())
                .find(|(id, _)| *id == port)
                .map(|(_, name)| name.clone());
            learn.row = Row {
                on: true,
                port,
                channel: Some(channel),
                controller,
            };
            learn.waiting = false;
            set(model, strip, control, &learn.row);
        }
    }
    let mut row = learn.row.clone();
    let mut toggle = false;
    let shown = Popup::from_response(response)
        .id(response.id.with("learn"))
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut row.on, strings.get(keys::LEARN_ON));
                let any = strings.get(keys::LEARN_ANY);
                let port = ui.label(strings.get(keys::LEARN_PORT));
                ComboBox::from_id_salt("port")
                    .selected_text(row.port.clone().unwrap_or_else(|| any.clone()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut row.port, None, any.as_str());
                        for (_, name) in model.inputs() {
                            ui.selectable_value(&mut row.port, Some(name.clone()), name);
                        }
                    })
                    .response
                    .labelled_by(port.id);
                let channel = |channel: Option<u8>| match channel {
                    None => any.clone(),
                    Some(channel) => (channel + 1).to_string(),
                };
                let label = ui.label(strings.get(keys::LEARN_CHANNEL));
                ComboBox::from_id_salt("channel")
                    .selected_text(channel(row.channel))
                    .show_ui(ui, |ui| {
                        for option in std::iter::once(None).chain((0..16).map(Some)) {
                            ui.selectable_value(&mut row.channel, option, channel(option));
                        }
                    })
                    .response
                    .labelled_by(label.id);
                let label = ui.label(strings.get(keys::LEARN_CONTROLLER));
                // A saved controller above the range shows as it is.
                let controller = DragValue::new(&mut row.controller)
                    .range(0..=CONTROLLERS)
                    .clamp_existing_to_range(false);
                ui.add(controller).labelled_by(label.id);
                toggle = (ui.selectable_label(learn.waiting, strings.get(keys::LEARN))).clicked();
            });
        });
    if row != learn.row {
        set(model, strip, control, &row);
        learn.row = row;
    }
    if toggle {
        learn.waiting = !learn.waiting;
        model.remote().send(Command::LearnNext(learn.waiting));
    }
    learn.shown = Some(ctx.cumulative_pass_nr());
    if shown.is_some_and(|shown| shown.response.should_close()) {
        if learn.waiting {
            model.remote().send(Command::LearnNext(false));
        }
        learn.target = None;
        learn.waiting = false;
    }
    // The app drains the engine's report in the next frame's logic.
    if learn.waiting {
        ctx.request_repaint_after(super::FRAME);
    }
    store(ctx, learn);
}

fn set(model: &mut Model, strip: StripId, control: Control, row: &Row) {
    let learned = row.on.then(|| LearnedControl {
        port: row.port.clone(),
        channel: row.channel,
        controller: row.controller,
        control,
    });
    model.set_learned(strip, control, learned);
}
