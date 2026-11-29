//! Song properties: the song's info and picture, confirmed or cancelled as a whole.

use crate::dialogs::{self, Buttons, Kind, Notice};
use crate::keys;
use crate::state::UiState;
use crate::strings::Strings;
use cleo_model::{Info, Model};
use egui::load::SizedTexture;
use egui::{
    Button, ColorImage, Context, Grid, Id, Image, Key, Modifiers, TextEdit, TextureHandle,
    TextureOptions, vec2,
};
use std::path::Path;

/// What a frame of the dialog asks of the window.
pub(crate) enum Asked {
    ChoosePicture,
    /// Confirmed or cancelled; the info is the dialog's.
    Closed {
        confirmed: bool,
    },
}

pub(crate) struct SongProperties {
    pub(crate) info: Info,
    /// Answers Save As's request instead of editing the song itself.
    pub(crate) answering: bool,
    /// `None` without a picture.
    texture: Option<TextureHandle>,
    /// The picture changed since the texture was made.
    stale: bool,
}

impl SongProperties {
    /// Over the song's info; a new song's empty author, e-mail and website are the last ones
    /// confirmed.
    pub(crate) fn new(model: &Model, state: &UiState, answering: bool) -> Self {
        let mut info = model.song().info.clone();
        if model.file().is_none() {
            let fields = [
                (&mut info.author, &state.last_author),
                (&mut info.email, &state.last_email),
                (&mut info.website, &state.last_website),
            ];
            for (field, last) in fields {
                if field.is_empty() {
                    last.clone_into(field);
                }
            }
        }
        Self {
            info,
            answering,
            texture: None,
            stale: true,
        }
    }

    pub(crate) fn set_picture(&mut self, picture: Vec<u8>) {
        self.info.picture = Some(picture);
        self.stale = true;
    }

    pub(crate) fn show(&mut self, ctx: &Context, strings: &Strings) -> Option<Asked> {
        let buttons = Buttons {
            affirmative: (strings.get(keys::OK), true),
            others: vec![(strings.get(keys::CANCEL), false)],
            cancel: false,
        };
        if self.stale {
            self.texture = texture(ctx, self.info.picture.as_deref());
            self.stale = false;
        }
        let (info, texture) = (&mut self.info, &mut self.texture);
        let mut asked = None;
        let id = Id::unique("song properties");
        let confirmed = dialogs::modal(ctx, strings, id, false, &buttons, |ui| {
            ui.heading(strings.get(keys::SONG_PROPERTIES_TITLE));
            Grid::new("song info").num_columns(2).show(ui, |ui| {
                let fields = [
                    (keys::SONG_TITLE, &mut info.name),
                    (keys::SONG_AUTHOR, &mut info.author),
                    (keys::SONG_AUTHOR_INFO, &mut info.author_info),
                    (keys::SONG_EMAIL, &mut info.email),
                    (keys::SONG_WEBSITE, &mut info.website),
                    (keys::SONG_STYLE, &mut info.style),
                    (keys::SONG_YEAR, &mut info.year),
                ];
                for (key, field) in fields {
                    let label = ui.label(strings.get(key));
                    ui.add(TextEdit::singleline(field)).labelled_by(label.id);
                    ui.end_row();
                }
                let label = ui.label(strings.get(keys::SONG_COMMENT));
                let comment = TextEdit::multiline(&mut info.comment).desired_rows(4);
                let comment = ui.add(comment).labelled_by(label.id);
                // Enter is a new line here, not the dialog's OK.
                if comment.has_focus() {
                    ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
                }
                ui.end_row();
                ui.label(strings.get(keys::SONG_PICTURE));
                ui.vertical(|ui| {
                    if let Some(texture) = texture {
                        let image = Image::from_texture(SizedTexture::from_handle(texture));
                        ui.add(image.max_size(vec2(128.0, 128.0)));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(strings.get(keys::SONG_PICTURE_CHOOSE)).clicked() {
                            asked = Some(Asked::ChoosePicture);
                        }
                        let remove = Button::new(strings.get(keys::SONG_PICTURE_REMOVE));
                        if ui.add_enabled(info.picture.is_some(), remove).clicked() {
                            info.picture = None;
                            *texture = None;
                        }
                    });
                });
                ui.end_row();
            });
        });
        confirmed
            .map(|confirmed| Asked::Closed { confirmed })
            .or(asked)
    }
}

/// The file's bytes when their content reads as a PNG, JPEG or GIF picture, whatever the
/// file's name; else an error naming the file.
pub(crate) fn read_picture(strings: &Strings, path: &Path) -> Result<Vec<u8>, Notice> {
    let refused = |reason: String| Notice {
        kind: Kind::Error,
        text: strings.format(
            keys::SONG_PICTURE_REFUSED,
            &[("file", path.display().to_string().into())],
        ),
        reason: Some(reason),
    };
    let bytes = std::fs::read(path).map_err(|error| refused(error.to_string()))?;
    image::load_from_memory(&bytes).map_err(|error| refused(error.to_string()))?;
    Ok(bytes)
}

/// `None` without a picture or for one that does not decode.
fn texture(ctx: &Context, picture: Option<&[u8]>) -> Option<TextureHandle> {
    let image = image::load_from_memory(picture?).ok()?.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let pixels = ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    Some(ctx.load_texture("song picture", pixels, TextureOptions::LINEAR))
}

#[cfg(test)]
mod tests {
    use super::read_picture;
    use crate::app::tests::harness;
    use crate::browser::tests::TempDir;
    use crate::file_dialog::{FileKind, Mode};
    use crate::state::UiState;
    use crate::strings::Strings;
    use cleo_model::{Info, SaveMode, open_song, save_song};
    use egui::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use image::{ImageFormat, RgbImage};
    use std::io::Cursor;

    fn picture(format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        RgbImage::new(2, 2).write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    fn field(harness: &Harness<'_, crate::App>, label: &str) -> String {
        let field = harness.get_by_role_and_label(Role::TextInput, label);
        field.value().unwrap_or_default()
    }

    fn song_info(harness: &mut Harness<'_, crate::App>) -> Info {
        harness.state_mut().model_mut().song().info.clone()
    }

    #[test]
    fn last_author_fills_a_new_songs_empty_fields() {
        let mut engine = None;
        let state = UiState {
            last_author: "Ada".to_owned(),
            last_email: "ada@example.org".to_owned(),
            last_website: "ada.example".to_owned(),
            ..UiState::default()
        };
        let mut harness = harness(&mut engine, state);
        let model = harness.state_mut().model_mut();
        let mut own = model.song().info.clone();
        own.website = "own.example".to_owned();
        model.set_info(own);
        harness.state_mut().song_properties();
        harness.run();
        assert_eq!(field(&harness, "Author"), "Ada");
        assert_eq!(field(&harness, "E-mail"), "ada@example.org");
        assert_eq!(field(&harness, "Website"), "own.example", "the song's kept");

        harness.get_by_role_and_label(Role::Button, "OK").click();
        harness.run();
        let info = song_info(&mut harness);
        assert_eq!(
            (info.author.as_str(), info.website.as_str()),
            ("Ada", "own.example")
        );
        assert_eq!(harness.state().state().last_website, "own.example");
    }

    #[test]
    fn author_is_stored_as_the_author() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.state_mut().song_properties();
        harness.run();
        harness
            .get_by_role_and_label(Role::TextInput, "Author")
            .focus();
        harness.run();
        (harness.get_by_role_and_label(Role::TextInput, "Author")).type_text("Ada");
        harness.run();
        harness.get_by_role_and_label(Role::Button, "OK").click();
        harness.run();

        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        let mut song = harness.state_mut().model_mut().song().clone();
        save_song(&path, &mut song, SaveMode::ByPath).unwrap();
        let (loaded, _) = open_song(&path).unwrap();
        assert_eq!(loaded.info.author, "Ada");
        assert_eq!(loaded.info.name, "", "not the title");
        assert_eq!(harness.state().state().last_author, "Ada");
    }

    #[test]
    fn non_image_picture_is_refused_and_the_old_stays() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let old = picture(ImageFormat::Png);
        let model = harness.state_mut().model_mut();
        let mut info = model.song().info.clone();
        info.picture = Some(old.clone());
        model.set_info(info);
        harness.state_mut().song_properties();
        harness.run();

        let dir = TempDir::new();
        let text = dir.0.join("notes.png");
        std::fs::write(&text, "not a picture").unwrap();
        let chosen = Some(text.clone());
        (harness.state_mut()).file_chosen((FileKind::Picture, Mode::Open), chosen);
        harness.run();
        let message = format!(
            "{} is not a PNG, JPEG or GIF picture; the song keeps its picture.",
            text.display()
        );
        assert!(harness.query_by_label(&message).is_some(), "names the file");
        harness.key_press(egui::Key::Enter);
        harness.run();
        harness.get_by_role_and_label(Role::Button, "OK").click();
        harness.run();
        assert_eq!(song_info(&mut harness).picture, Some(old));
    }

    #[test]
    fn picture_format_is_read_from_content() {
        let strings = Strings::english();
        let dir = TempDir::new();
        let files = [
            ("a.png", ImageFormat::Png),
            ("b.jpg", ImageFormat::Jpeg),
            ("c.jpeg", ImageFormat::Jpeg),
            ("d.JPG", ImageFormat::Jpeg),
            ("e.gif", ImageFormat::Gif),
            ("png-named.gif", ImageFormat::Png),
        ];
        for (name, format) in files {
            let path = dir.0.join(name);
            let bytes = picture(format);
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(read_picture(&strings, &path).ok(), Some(bytes), "{name}");
        }
    }
}
