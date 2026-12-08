//! Atlante's patch import: the single voice and 32-voice bulk dumps (system exclusive messages)
//! as the DX7's v1.8 firmware receives them (ajxs's annotated disassembly: the MIDI parser's
//! system exclusive branch, `MIDI_SYSEX_VALIDATE_CHECKSUM`, `PATCH_DESERIALISE`), more lenient
//! where it refuses: any channel, the byte count ignored, a bad or missing checksum, a truncated
//! bulk's whole voices, bare voice data; values out of range clamped.

use crate::atlante::ATLANTE;
use cleo_module::ParamDesc;
use std::ops::RangeInclusive;

/// A voice's values in the single voice dump's order: its controls, then the name's bytes.
pub const VOICE_BYTES: usize = 155;
/// The voice's controls: Atlante's first parameters, in the dump's order.
pub const CONTROLS: usize = 145;
const BULK_BYTES: usize = 4096;
/// A voice in the bulk.
const PACKED_BYTES: usize = 128;
const OPERATOR_BYTES: usize = 21;
const PACKED_OPERATOR_BYTES: usize = 17;
const OPERATORS: usize = 6;
const MANUFACTURER: u8 = 0x43;
const FORMAT_VOICE: u8 = 0;
const FORMAT_BULK: u8 = 9;
/// The header after `F0`: manufacturer, substatus and channel, format, the byte count's two
/// halves.
const HEADER_BYTES: usize = 5;
const NAME_CHARACTERS: RangeInclusive<u8> = 32..=127;

pub type Voice = [u8; VOICE_BYTES];

/// What the import read differently from a well-formed dump; `message` and `voice` count from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Warning {
    /// A file of exactly a voice's or a bulk's bytes and no `F0`, read as that data.
    BareData {
        bytes: usize,
    },
    /// A message that is no voice or bulk dump.
    Skipped {
        message: usize,
    },
    TrailingBytes {
        message: usize,
        bytes: usize,
    },
    /// `bytes` of `size`, its `voices` whole voices kept (a single voice none: refused).
    Truncated {
        message: usize,
        bytes: usize,
        size: usize,
        voices: usize,
    },
    NoChecksum {
        message: usize,
    },
    Checksum {
        message: usize,
        found: u8,
        expected: u8,
    },
    /// The voice's byte `index` (in `Voice`'s order) out of `range`, set to its nearest end.
    Clamped {
        message: usize,
        voice: usize,
        index: usize,
        value: u8,
        range: RangeInclusive<u8>,
    },
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Import {
    /// Each voice in range, with whether a bulk held it.
    pub voices: Vec<(Voice, bool)>,
    pub warnings: Vec<Warning>,
}

/// Every voice dump in a `.syx` file's bytes.
pub fn read(data: &[u8]) -> Import {
    let mut import = Import::default();
    let messages = messages(data);
    if messages.is_empty() && matches!(data.len(), VOICE_BYTES | BULK_BYTES) {
        let bytes = data.len();
        import.warnings.push(Warning::BareData { bytes });
        import.add(1, data, bytes == BULK_BYTES);
        return import;
    }
    for (message, body) in (1..).zip(&messages) {
        let size = match body.as_slice() {
            [MANUFACTURER, status, FORMAT_VOICE, ..] if status >> 4 == 0 => VOICE_BYTES,
            [MANUFACTURER, status, FORMAT_BULK, ..] if status >> 4 == 0 => BULK_BYTES,
            _ => {
                import.warnings.push(Warning::Skipped { message });
                continue;
            }
        };
        let data = body.get(HEADER_BYTES..).unwrap_or_default();
        let (payload, rest) = data.split_at(size.min(data.len()));
        if rest.len() > 1 {
            let bytes = rest.len() - 1;
            import
                .warnings
                .push(Warning::TrailingBytes { message, bytes });
        }
        let bulk = size == BULK_BYTES;
        if payload.len() < size {
            let voices = if bulk {
                payload.len() / PACKED_BYTES
            } else {
                0
            };
            import.warnings.push(Warning::Truncated {
                message,
                bytes: payload.len(),
                size,
                voices,
            });
            if bulk {
                import.add(message, &payload[..voices * PACKED_BYTES], bulk);
            }
            continue;
        }
        let expected = checksum(payload);
        match rest.first() {
            None => import.warnings.push(Warning::NoChecksum { message }),
            Some(&found) if found != expected => import.warnings.push(Warning::Checksum {
                message,
                found,
                expected,
            }),
            Some(_) => {}
        }
        import.add(message, payload, bulk);
    }
    import
}

impl Import {
    /// A single voice's 155 bytes or whole packed voices, clamped.
    fn add(&mut self, message: usize, payload: &[u8], bulk: bool) {
        let voices: Vec<Voice> = if bulk {
            let (voices, _) = payload.as_chunks::<PACKED_BYTES>();
            voices.iter().map(unpack).collect()
        } else {
            vec![payload.try_into().expect("a single voice's bytes")]
        };
        for (voice, mut values) in (1..).zip(voices) {
            for (index, value) in values.iter_mut().enumerate() {
                let range = range(index);
                if !range.contains(value) {
                    let clamped = (*value).clamp(*range.start(), *range.end());
                    self.warnings.push(Warning::Clamped {
                        message,
                        voice,
                        index,
                        value: *value,
                        range,
                    });
                    *value = clamped;
                }
            }
            self.voices.push((values, bulk));
        }
    }
}

/// Each message's data bytes: from an `F0` to the first status byte that is not real time
/// (MIDI's rule, `F7` the usual end; real time bytes inside are skipped), the data's end ending
/// the last.
fn messages(data: &[u8]) -> Vec<Vec<u8>> {
    (data.iter().enumerate())
        .filter(|&(_, &byte)| byte == 0xF0)
        .map(|(start, _)| {
            (data[start + 1..].iter().copied())
                .filter(|&byte| byte < 0xF8)
                .take_while(|&byte| byte < 0x80)
                .collect()
        })
        .collect()
}

fn checksum(payload: &[u8]) -> u8 {
    payload
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte))
        & 0x7F
}

/// The control a voice's byte sets, `None` for the name's.
pub fn control(index: usize) -> Option<&'static ParamDesc> {
    ATLANTE.params[..CONTROLS].get(index)
}

/// A byte's range: its control's, or the name's characters.
fn range(index: usize) -> RangeInclusive<u8> {
    control(index).map_or(NAME_CHARACTERS, |desc| 0..=desc.max as u8)
}

/// A bulk's voice to the single voice's order, its packed fields masked as the firmware's.
fn unpack(packed: &[u8; PACKED_BYTES]) -> Voice {
    let mut voice = [0; VOICE_BYTES];
    let (operators, _) = voice.as_chunks_mut::<OPERATOR_BYTES>();
    let (packed_operators, _) = packed.as_chunks::<PACKED_OPERATOR_BYTES>();
    for (out, p) in operators.iter_mut().zip(packed_operators).take(OPERATORS) {
        // R1–R4, L1–L4, BREAK POINT, LEFT DEPTH, RIGHT DEPTH
        out[..11].copy_from_slice(&p[..11]);
        out[11] = p[11] & 3;
        out[12] = p[11] >> 2 & 3;
        out[13] = p[12] & 7;
        out[14] = p[13] & 3;
        out[15] = p[13] >> 2;
        out[16] = p[14];
        out[17] = p[15] & 1;
        out[18] = p[15] >> 1;
        out[19] = p[16];
        out[20] = p[12] >> 3;
    }
    let out = &mut voice[OPERATORS * OPERATOR_BYTES..];
    let p = &packed[OPERATORS * PACKED_OPERATOR_BYTES..];
    // the pitch EG's eight, ALGORITHM
    out[..9].copy_from_slice(&p[..9]);
    out[9] = p[9] & 7;
    out[10] = p[9] >> 3;
    // LFO SPEED, DELAY, PMD, AMD
    out[11..15].copy_from_slice(&p[10..14]);
    out[15] = p[14] & 1;
    out[16] = p[14] >> 1 & 7;
    out[17] = p[14] >> 4;
    // TRANSPOSE, the name
    out[18..].copy_from_slice(&p[15..]);
    voice
}

/// The name as the DX7's LCD shows it (an HD44780: ASCII but ¥, → and ←), trailing spaces
/// dropped.
pub fn name(voice: &Voice) -> String {
    let shown: String = (voice[CONTROLS..].iter())
        .map(|&byte| lcd_char(byte))
        .collect();
    shown.trim_end_matches(' ').to_owned()
}

/// The LCD's character for a name's byte, 32–127.
pub fn lcd_char(byte: u8) -> char {
    match byte {
        0x5C => '¥',
        0x7E => '→',
        0x7F => '←',
        byte => char::from(byte),
    }
}

/// The name's byte showing `c` on the LCD, a space for a character it lacks.
pub fn lcd_byte(c: char) -> u8 {
    match c {
        '¥' => 0x5C,
        '→' => 0x7E,
        '←' => 0x7F,
        ' '..='}' if (c != '\\') && (c != '~') => c as u8,
        _ => b' ',
    }
}

/// The voice's controls and its name's characters as a preset's values by parameter id.
pub fn values(voice: &Voice) -> impl Iterator<Item = (&'static str, f32)> {
    (ATLANTE.params[..VOICE_BYTES].iter())
        .zip(voice)
        .map(|(desc, &value)| (desc.id, f32::from(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALGORITHM: usize = 134;
    const NAME: usize = 145;
    const OP6_DETUNE: usize = 20;
    const OP6_MODE: usize = 17;
    const OP6_COARSE: usize = 18;

    fn data(file: &str) -> std::path::PathBuf {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/atlante");
        std::path::Path::new(folder).join(file)
    }

    /// The 32 test voices as the model wrote their bulk.
    fn bulk() -> Vec<u8> {
        std::fs::read(data("sysex-bulk.syx")).expect("the bulk's vectors")
    }

    /// Their 155 values, as the model reads them.
    fn voices() -> Vec<Voice> {
        let text = std::fs::read_to_string(data("sysex-voices.txt")).expect("the voices' vectors");
        (text.lines())
            .map(|line| {
                let values: Vec<u8> = line.split(' ').map(|v| v.parse().unwrap()).collect();
                values.try_into().expect("155 values")
            })
            .collect()
    }

    fn single(voice: &[u8]) -> Vec<u8> {
        let mut out = vec![0xF0, MANUFACTURER, 0x00, FORMAT_VOICE, 0x01, 0x1B];
        out.extend_from_slice(voice);
        out.extend([checksum(voice), 0xF7]);
        out
    }

    /// The firmware's `PATCH_SERIALISE` layout, for the inverse.
    fn pack(v: &Voice) -> Vec<u8> {
        let mut out = Vec::new();
        for p in v.as_chunks::<OPERATOR_BYTES>().0.iter().take(OPERATORS) {
            out.extend_from_slice(&p[..11]);
            out.extend([
                p[12] << 2 | p[11],
                p[20] << 3 | p[13],
                p[15] << 2 | p[14],
                p[16],
                p[18] << 1 | p[17],
                p[19],
            ]);
        }
        out.extend_from_slice(&v[126..135]);
        out.push(v[136] << 3 | v[135]);
        out.extend_from_slice(&v[137..141]);
        out.push(v[143] << 4 | v[142] << 1 | v[141]);
        out.extend_from_slice(&v[144..]);
        out
    }

    fn read_voices(data: &[u8]) -> (Vec<Voice>, Vec<Warning>) {
        let import = read(data);
        let voices = import.voices.iter().map(|(voice, _)| *voice).collect();
        (voices, import.warnings)
    }

    #[test]
    fn the_32_voices_unpack_equal_to_the_model_s() {
        let import = read(&bulk());
        let expected: Vec<(Voice, bool)> = voices().into_iter().map(|v| (v, true)).collect();
        assert_eq!(
            import,
            Import {
                voices: expected,
                warnings: Vec::new()
            }
        );
    }

    #[test]
    fn pack_and_unpack_are_inverse_on_the_32_voices() {
        for voice in voices() {
            assert_eq!(unpack(pack(&voice).as_slice().try_into().unwrap()), voice);
        }
    }

    #[test]
    fn a_single_voice_and_a_bulk_round_trip_bit_equal() {
        let voices = voices();
        let one = single(&voices[0]);
        assert_eq!(one.len(), 163);
        assert_eq!(read(&one).voices, vec![(voices[0], false)]);
        assert_eq!(read(&one).warnings, []);
        let mut written = vec![0xF0, MANUFACTURER, 0x00, FORMAT_BULK, 0x20, 0x00];
        let payload: Vec<u8> = voices.iter().flat_map(pack).collect();
        written.extend(&payload);
        written.extend([checksum(&payload), 0xF7]);
        assert_eq!(written, bulk());
    }

    #[test]
    fn a_bad_checksum_loads_with_one_warning() {
        let mut bad = bulk();
        let at = bad.len() - 2;
        let expected = bad[at];
        bad[at] = (expected + 1) & 0x7F;
        let (got, warnings) = read_voices(&bad);
        assert_eq!(got, voices());
        assert_eq!(
            warnings,
            [Warning::Checksum {
                message: 1,
                found: (expected + 1) & 0x7F,
                expected,
            }]
        );
    }

    #[test]
    fn a_missing_checksum_loads_with_one_warning() {
        let mut cut = bulk();
        cut.truncate(cut.len() - 2);
        let (got, warnings) = read_voices(&cut);
        assert_eq!(got, voices());
        assert_eq!(warnings, [Warning::NoChecksum { message: 1 }]);
    }

    #[test]
    fn a_bulk_truncated_by_100_bytes_gives_31_voices_and_one_warning() {
        let bulk = bulk();
        let (got, warnings) = read_voices(&bulk[..6 + 4096 - 100]);
        assert_eq!(got, voices()[..31]);
        assert_eq!(
            warnings,
            [Warning::Truncated {
                message: 1,
                bytes: 3996,
                size: BULK_BYTES,
                voices: 31,
            }]
        );
    }

    #[test]
    fn a_truncated_single_voice_is_refused_with_one_warning() {
        let (got, warnings) = read_voices(&single(&voices()[0])[..100]);
        assert_eq!(got, Vec::<Voice>::new());
        assert_eq!(
            warnings,
            [Warning::Truncated {
                message: 1,
                bytes: 94,
                size: VOICE_BYTES,
                voices: 0,
            }]
        );
    }

    #[test]
    fn bytes_after_the_checksum_are_ignored_with_one_warning() {
        let mut long = single(&voices()[0]);
        long.insert(long.len() - 1, 0x11);
        long.insert(long.len() - 1, 0x22);
        let (got, warnings) = read_voices(&long);
        assert_eq!(got, voices()[..1]);
        assert_eq!(
            warnings,
            [Warning::TrailingBytes {
                message: 1,
                bytes: 2
            }]
        );
    }

    #[test]
    fn algorithm_40_detune_15_and_a_name_byte_5_are_clamped_with_three_warnings() {
        let mut wild = voices()[0];
        (wild[ALGORITHM], wild[NAME], wild[OP6_DETUNE]) = (40, 5, 15);
        let (got, warnings) = read_voices(&single(&wild));
        assert_eq!(
            (got[0][ALGORITHM], got[0][NAME], got[0][OP6_DETUNE]),
            (31, 32, 14)
        );
        let clamped = |index, value, range| Warning::Clamped {
            message: 1,
            voice: 1,
            index,
            value,
            range,
        };
        assert_eq!(
            warnings,
            [
                clamped(OP6_DETUNE, 15, 0..=14),
                clamped(ALGORITHM, 40, 0..=31),
                clamped(NAME, 5, 32..=127),
            ]
        );
    }

    #[test]
    fn a_packed_coarse_of_63_is_clamped_to_31() {
        let mut packed = bulk();
        // operator 6's COARSE 63 and MODE 1 in its packed byte
        packed[6 + 15] = 0x7F;
        let at = packed.len() - 2;
        packed[at] = checksum(&packed[6..at]);
        let (got, warnings) = read_voices(&packed);
        assert_eq!((got[0][OP6_COARSE], got[0][OP6_MODE]), (31, 1));
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn real_time_bytes_inside_are_skipped() {
        let bulk = bulk();
        let mut timed = bulk[..100].to_vec();
        timed.extend([0xF8, 0xFE]);
        timed.extend(&bulk[100..]);
        assert_eq!(read_voices(&timed), (voices(), Vec::new()));
    }

    #[test]
    fn a_foreign_message_before_two_dumps_is_skipped_with_one_warning() {
        let voices = voices();
        let mut file = vec![0xF0, 0x41, 0x10, 0x16, 0xF7];
        file.extend(single(&voices[0]));
        file.extend(bulk());
        let import = read(&file);
        let expected: Vec<(Voice, bool)> = std::iter::once((voices[0], false))
            .chain(voices.iter().map(|&v| (v, true)))
            .collect();
        assert_eq!(import.voices, expected);
        assert_eq!(import.warnings, [Warning::Skipped { message: 1 }]);
    }

    #[test]
    fn bare_bulk_data_is_read_with_one_warning() {
        let bulk = bulk();
        let (got, warnings) = read_voices(&bulk[6..bulk.len() - 2]);
        assert_eq!(got, voices());
        assert_eq!(warnings, [Warning::BareData { bytes: BULK_BYTES }]);
    }

    #[test]
    fn any_channel_is_read() {
        let mut other = single(&voices()[0]);
        other[2] = 0x0F;
        assert_eq!(read_voices(&other), (voices()[..1].to_vec(), Vec::new()));
    }

    #[test]
    fn a_parameter_change_is_skipped() {
        let (got, warnings) = read_voices(&[0xF0, MANUFACTURER, 0x10, 0x01, 0x06, 0x30, 0xF7]);
        assert_eq!(got, Vec::<Voice>::new());
        assert_eq!(warnings, [Warning::Skipped { message: 1 }]);
    }

    #[test]
    fn the_name_shows_the_lcd_s_characters() {
        assert_eq!(name(&voices()[0]), "ALG 01  →¥");
        let mut voice = voices()[0];
        voice[NAME..].copy_from_slice(b"E.PIANO\x7f  ");
        assert_eq!(name(&voice), "E.PIANO←");
        let typed: Vec<u8> = "Ünï¥→\\~←".chars().map(lcd_byte).collect();
        assert_eq!(typed, b" n \x5C\x7E  \x7F");
    }

    #[test]
    fn the_values_are_atlante_s_first_155_parameters_and_their_ranges() {
        let voice = voices()[0];
        let values: Vec<_> = values(&voice).collect();
        assert_eq!(values.len(), VOICE_BYTES);
        assert_eq!(values[NAME], ("name-1", f32::from(voice[NAME])));
        assert_eq!(values[VOICE_BYTES - 1].0, "name-10");
        assert_eq!(values[0], ("op6-r1", f32::from(voice[0])));
        assert_eq!(
            values[ALGORITHM],
            ("algorithm", f32::from(voice[ALGORITHM]))
        );
        assert_eq!(values[CONTROLS - 1].0, "transpose");
        assert_eq!(range(OP6_DETUNE), 0..=14);
        assert_eq!(range(CONTROLS - 1), 0..=48);
    }
}
