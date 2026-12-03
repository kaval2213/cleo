use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};

/// Every shipped catalogue by its language.
const CATALOGUES: &[(&str, &str)] = &[("en", include_str!("../i18n/en/main.ftl"))];

const ENGLISH: &str = CATALOGUES[0].1;

/// The UI's strings: the chosen catalogue, then English for a key it lacks.
pub struct Strings {
    bundles: Vec<FluentBundle<FluentResource>>,
}

impl Strings {
    pub fn english() -> Self {
        Self::new(&[])
    }

    /// The catalogues as `(language, ftl)`, searched in order before English.
    pub fn new(catalogues: &[(&str, &str)]) -> Self {
        let bundles = (catalogues.iter())
            .chain(std::iter::once(&("en", ENGLISH)))
            .map(|&(language, ftl)| bundle(language, ftl))
            .collect();
        Self { bundles }
    }

    /// The key itself when no catalogue has it.
    pub fn get(&self, key: &str) -> String {
        self.format(key, &[])
    }

    /// With the message's placeables by name.
    pub fn format(&self, key: &str, args: &[(&str, FluentValue<'_>)]) -> String {
        let args: FluentArgs = args.iter().cloned().collect();
        for bundle in &self.bundles {
            if let Some(pattern) = bundle.get_message(key).and_then(|message| message.value()) {
                let mut errors = Vec::new();
                return bundle
                    .format_pattern(pattern, Some(&args), &mut errors)
                    .into_owned();
            }
        }
        key.to_owned()
    }
}

/// A catalogue that does not parse keeps the messages that do; the tests parse every one.
fn bundle(language: &str, ftl: &str) -> FluentBundle<FluentResource> {
    let resource = FluentResource::try_new(ftl.to_owned()).unwrap_or_else(|(resource, _)| resource);
    let mut bundle = FluentBundle::new(vec![language.parse().unwrap_or_default()]);
    // egui draws the Unicode isolation marks around placeables as boxes, and shapes no
    // right-to-left text they would guard.
    bundle.set_use_isolating(false);
    bundle.add_resource_overriding(resource);
    bundle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys;
    use cleo_module::Steps;
    use cleo_modules::{Lane, MODULE_TYPES, ModuleState};
    use fluent_bundle::FluentResource;
    use fluent_syntax::ast::Entry;
    use std::collections::BTreeSet;

    fn used_keys() -> BTreeSet<String> {
        let descriptors = MODULE_TYPES.iter().flat_map(|module_type| {
            module_type.params.iter().flat_map(|desc| {
                let labels = match desc.steps {
                    Steps::Labels(labels) => labels,
                    Steps::Continuous | Steps::Count(_) => &[],
                };
                std::iter::once(desc.name).chain(labels.iter().copied())
            })
        });
        let drum_lines = (MODULE_TYPES.iter())
            .filter(|module_type| !module_type.id.starts_with("probe"))
            .filter_map(|module_type| ModuleState::new(module_type.id)?.pattern(0))
            .flat_map(|pattern| {
                let lines = pattern.hits().map_or(&[][..], |hits| hits.lines());
                lines.iter().map(|line| line.name)
            });
        let modules = MODULE_TYPES.iter().flat_map(|module_type| {
            let name = format!("module-{}", module_type.id);
            [format!("{name}-tooltip"), name]
        });
        let lanes = [
            Lane::VELOCITY,
            Lane::VIBRATO,
            Lane::ACCENT,
            Lane::VOLUME,
            Lane::CUTOFF,
            Lane::BALANCE,
        ]
        .map(|lane| [lane.label.to_owned(), format!("{}-short", lane.label)]);
        (keys::ALL.iter().chain(keys::UNDO))
            .copied()
            .chain(descriptors)
            .chain(drum_lines)
            .map(str::to_owned)
            .chain(modules)
            .chain(lanes.into_iter().flatten())
            .collect()
    }

    #[test]
    fn english_catalogue_holds_every_key() {
        for (language, ftl) in CATALOGUES {
            if let Err((_, errors)) = FluentResource::try_new((*ftl).to_owned()) {
                panic!("{language}'s catalogue does not parse: {errors:?}");
            }
        }
        let english = FluentResource::try_new(ENGLISH.to_owned()).unwrap();
        let catalogue: BTreeSet<String> = english
            .entries()
            .filter_map(|entry| match entry {
                Entry::Message(message) => Some(message.id.name.to_owned()),
                _ => None,
            })
            .collect();
        let used = used_keys();
        let missing: Vec<_> = used.difference(&catalogue).collect();
        assert!(missing.is_empty(), "keys missing in English: {missing:?}");
        let unused: Vec<_> = catalogue.difference(&used).collect();
        assert!(unused.is_empty(), "English keys no code uses: {unused:?}");
    }

    #[test]
    fn missing_key_falls_back_to_english() {
        let strings = Strings::new(&[("fr", "tab-mixer = Mélangeur")]);
        assert_eq!(strings.get(keys::MIXER), "Mélangeur");
        assert_eq!(strings.get(keys::PIANO_ROLL), "Piano roll");
        assert_eq!(strings.get("no-such-key"), "no-such-key");
    }
}
