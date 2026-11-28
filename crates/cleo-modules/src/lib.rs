//! Cleo's modules: each one's descriptor, its saved state and the `Module` that plays it.

#[cfg(any(test, feature = "test-module"))]
mod probe;

#[cfg(any(test, feature = "test-module"))]
pub use probe::{ProbeEffectState, ProbeState};

use cleo_module::{Module, ModuleType, Setup};
use serde::{Deserialize, Serialize};

/// Every module a song can hold.
pub static MODULE_TYPES: &[&ModuleType] = &[
    #[cfg(any(test, feature = "test-module"))]
    &probe::PROBE,
    #[cfg(any(test, feature = "test-module"))]
    &probe::PROBE_EFFECT,
];

/// A module's saved state: its parameters' values and its own data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ModuleState {
    #[cfg(any(test, feature = "test-module"))]
    Probe(probe::ProbeState),
    #[cfg(any(test, feature = "test-module"))]
    ProbeEffect(probe::ProbeEffectState),
}

/// What every module's state type does.
trait State {
    fn module_type(&self) -> &'static ModuleType;
    /// One value a `ParamDesc`, in the descriptor's order.
    fn params(&self) -> &[f32];
    fn params_mut(&mut self) -> &mut [f32];
    fn build(&self, setup: &Setup) -> Box<dyn Module>;
}

impl ModuleState {
    /// A new module's state, `None` for an id no module has.
    pub fn new(id: &str) -> Option<Self> {
        match id {
            #[cfg(any(test, feature = "test-module"))]
            "probe" => Some(Self::Probe(probe::ProbeState::default())),
            #[cfg(any(test, feature = "test-module"))]
            "probe-effect" => Some(Self::ProbeEffect(probe::ProbeEffectState::default())),
            _ => None,
        }
    }

    pub fn module_type(&self) -> &'static ModuleType {
        self.state().module_type()
    }

    pub fn params(&self) -> &[f32] {
        self.state().params()
    }

    /// The edge rule: a value outside the parameter's range is clamped, a NaN is its default.
    pub fn set_param(&mut self, index: usize, value: f32) {
        let desc = &self.module_type().params[index];
        self.state_mut().params_mut()[index] = if value.is_nan() {
            desc.default
        } else {
            value.clamp(desc.min, desc.max)
        };
    }

    pub fn build(&self, setup: &Setup) -> Box<dyn Module> {
        self.state().build(setup)
    }

    fn state(&self) -> &dyn State {
        match *self {
            #[cfg(any(test, feature = "test-module"))]
            Self::Probe(ref state) => state,
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeEffect(ref state) => state,
        }
    }

    fn state_mut(&mut self) -> &mut dyn State {
        match *self {
            #[cfg(any(test, feature = "test-module"))]
            Self::Probe(ref mut state) => state,
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeEffect(ref mut state) => state,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_has_its_own_id_and_new_state() {
        for (i, module_type) in MODULE_TYPES.iter().enumerate() {
            assert!(
                MODULE_TYPES[..i]
                    .iter()
                    .all(|other| other.id != module_type.id),
                "{} is listed twice",
                module_type.id,
            );
            let state = ModuleState::new(module_type.id).expect("every listed type has a state");
            assert_eq!(state.module_type().id, module_type.id);
            let defaults: Vec<f32> = module_type.params.iter().map(|desc| desc.default).collect();
            assert_eq!(state.params(), defaults);
        }
        assert_eq!(ModuleState::new("no such module"), None);
    }

    #[test]
    fn set_param_clamps_and_takes_the_default_for_nan() {
        let mut state = ModuleState::new("probe").unwrap();
        state.set_param(0, 2.0);
        assert_eq!(state.params()[0], 1.0);
        state.set_param(0, -1.0);
        assert_eq!(state.params()[0], 0.0);
        state.set_param(0, f32::NAN);
        assert_eq!(state.params()[0], probe::PROBE.params[0].default);
    }
}
