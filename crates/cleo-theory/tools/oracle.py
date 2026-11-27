#!/usr/bin/env python3
"""Write the expected values of the crate's tests into tests/data from music21."""
import argparse
import filecmp
import sys
import tempfile
from pathlib import Path

FOLDER = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(FOLDER.parent))

from music21 import analysis, chord, converter, corpus, harmony, key, midi, note, pitch, roman
from music21.figuredBass import possibility

DATA = FOLDER / 'tests' / 'data'


def ticks(quarter_length) -> int:
    value = quarter_length * 480
    assert value == int(value), f'{quarter_length} quarters is not a whole number of ticks'
    return int(value)


def tiny(directory: Path) -> None:
    rows = []
    strings = (DATA / 'tiny.txt').read_text().splitlines()
    for index, string in enumerate(strings):
        score = converter.parse('tinynotation: ' + string).stripTies()
        for n in score.flatten().notes:
            rows.append(f'{index}\t{ticks(n.offset)}\t{ticks(n.quarterLength)}\t{n.pitch.midi}\n')
    (directory / 'tiny.tsv').write_text(''.join(rows))


KEY_CORPUS_WORKS = [
    'bach/bwv66.6',
    'bach/bwv57.8',
    'bach/bwv250',
    'bach/bwv324',
    'joplin/maple_leaf_rag',
    'monteverdi/madrigal.3.1',
    'schoenberg/opus19/movement2',
    'luca/gloria',
    'mozart/k80/movement1',
]


def key_row(name: str, score) -> str:
    analyzer = analysis.discrete.KrumhanslSchmuckler()
    pitched = score.flatten().notesAndRests.getElementsNotOfClass(note.Unpitched)
    weights = analyzer._getPitchClassDistribution(pitched)
    solution = analyzer.getSolution(score)
    candidates = [solution, *solution.alternateInterpretations[:2]]
    fields = [name, *(repr(float(w)) for w in weights)]
    for k in candidates:
        fields += [str(k.tonic.pitchClass), k.mode, repr(k.correlationCoefficient)]
    return '\t'.join(fields) + '\n'


def key_analysis(directory: Path) -> None:
    rows = []
    strings = (DATA / 'tiny.txt').read_text().splitlines()
    for index, string in enumerate(strings):
        score = converter.parse('tinynotation: ' + string)
        if score.flatten().notes:
            rows.append(key_row(f'tiny:{index}', score))
    for work in KEY_CORPUS_WORKS:
        rows.append(key_row(work, corpus.parse(work)))
    (directory / 'key.tsv').write_text(''.join(rows))


ROMAN_KEYS = [
    'C', 'D-', 'D', 'E-', 'E', 'F', 'F#', 'G', 'A-', 'A', 'B-', 'B',
    'c', 'c#', 'd', 'e-', 'e', 'f', 'f#', 'g', 'g#', 'a', 'b-', 'b',
]
ROMAN_NUMERALS = ['I', 'II', 'III', 'IV', 'V', 'VI', 'VII', 'i', 'ii', 'iii', 'iv', 'v', 'vi', 'vii']
ROMAN_FIGURES = ['', '6', '64', '6/4', '7', '65', '6/5', '43', '4/3', '42', '4/2', '2']
ROMAN_SHAPES = [
    alteration + numeral + quality + figure
    for alteration in ['', 'b', '#']
    for numeral in ROMAN_NUMERALS
    for quality in ['', 'o', '°', '/o', 'ø', '+']
    for figure in ROMAN_FIGURES
]
ROMAN_SECONDARIES = [
    primary + '/' + alteration + numeral + quality
    for primary in ['V', 'V7', 'V65', 'V43', 'V42', 'viio7', 'vii/o7', 'viio6', 'IV', 'ii6']
    for alteration in ['', 'b', '#']
    for numeral in ROMAN_NUMERALS
    for quality in ['', 'o']
]
ROMAN_EXTRAS = [
    base + omission
    for base in ['I', 'i', 'V', 'V6', 'V7', 'V43', 'i64', 'viio6', 'IV', 'iio65']
    for omission in ['[no1]', '[no3]', '[no5]', '[no7]', '[no3][no5]', '[no3no5]', '[no2]']
] + [
    '-VI', 'bbVII', '##iv', 'V/V/V', 'V7/IV/V', 'viio7/V/ii', 'V6/V/III', 'viio6[no1]/V',
    'V/V[no3]',
]
ROMAN_CORE = [numeral + figure for numeral in ROMAN_NUMERALS
              for figure in ['', '6', '64', '7', '65', '43', '42']] + [
    primary + '/' + numeral for primary in ['V', 'V7', 'viio7'] for numeral in ROMAN_NUMERALS
]


def roman_row(key_name: str, figure: str) -> str:
    k = key.Key(key_name)
    rn = roman.RomanNumeral(
        figure,
        k,
        sixthMinor=roman.Minor67Default.CAUTIONARY,
        seventhMinor=roman.Minor67Default.CAUTIONARY,
    )
    pitch_classes = ','.join(str(pc) for pc in sorted({p.pitchClass for p in rn.pitches}))
    return (f'{k.tonic.pitchClass}\t{k.mode}\t{figure}\t{rn.root().pitchClass}'
            f'\t{rn.bass().pitchClass}\t{pitch_classes}\n')


def roman_numerals(directory: Path) -> None:
    rows = [roman_row(key_name, figure)
            for key_name in ['C', 'c']
            for figure in ROMAN_SHAPES + ROMAN_SECONDARIES + ROMAN_EXTRAS]
    rows += [roman_row(key_name, figure) for key_name in ROMAN_KEYS for figure in ROMAN_CORE]
    (directory / 'roman.tsv').write_text(''.join(rows))


ROMANTEXT_FIXTURES = ['blues', 'modulation', 'siciliana']


def romantext(directory: Path) -> None:
    rows = []
    for name in ROMANTEXT_FIXTURES:
        score = converter.parse(DATA / 'romantext' / f'{name}.rntxt', format='romantext')
        for measure in score.parts[0].getElementsByClass('Measure'):
            for n in measure.notesAndRests:
                continued = (n.tie is not None) and (n.tie.type in ('stop', 'continue'))
                if continued or isinstance(n, harmony.NoChord):
                    continue
                fields = [name, str(measure.number), str(ticks(n.offset))]
                if isinstance(n, roman.RomanNumeral):
                    pitch_classes = ','.join(
                        str(pc) for pc in sorted({p.pitchClass for p in n.pitches}))
                    fields += [str(n.key.tonic.pitchClass), n.key.mode, n.figure, pitch_classes]
                else:
                    fields += ['-', '-', 'NC', '-']
                rows.append('\t'.join(fields) + '\n')
    (directory / 'romantext.tsv').write_text(''.join(rows))


CHORDNAME_ROOTS = ['C', 'D-', 'D', 'E-', 'E', 'F', 'F#', 'G', 'A-', 'A', 'B-', 'B']


def chordname(directory: Path) -> None:
    rows = []
    for kind in harmony.CHORD_TYPES:
        for root in CHORDNAME_ROOTS:
            spelled = sorted(harmony.ChordSymbol(root=root, kind=kind).pitches,
                             key=lambda p: p.ps)
            pitch_classes = ','.join(str(pc) for pc in sorted({p.pitchClass for p in spelled}))
            for inversion in range(len(spelled)):
                voicing = [pitch.Pitch(p.nameWithOctave) for p in spelled]
                for p in voicing[:inversion]:
                    p.octave += 2
                c = chord.Chord(voicing)
                figure, found = harmony.chordSymbolFigureFromChord(c, True)
                exact = all(word not in figure for word in ('add', 'omit', 'Cannot'))
                named = [str(c.root().pitchClass), found] if exact else ['-', '-']
                fields = [kind, str(spelled[0].pitchClass), str(inversion),
                          str(c.bass().pitchClass), pitch_classes, *named]
                rows.append('\t'.join(fields) + '\n')
    (directory / 'chordname.tsv').write_text(''.join(rows))


SINGLE_RULES = {
    'voiceCrossing': possibility.voiceCrossing,
    'not upperPartsWithinLimit': lambda p: not possibility.upperPartsWithinLimit(p),
    'not pitchesWithinLimit': lambda p: not possibility.pitchesWithinLimit(p),
}
PAIR_RULES = {
    'parallelFifths': possibility.parallelFifths,
    'parallelOctaves': possibility.parallelOctaves,
    'hiddenFifths': possibility.hiddenFifths,
    'hiddenOctaves': possibility.hiddenOctaves,
    'voiceOverlap': possibility.voiceOverlap,
}


def realize_check(lines) -> list[str]:
    """Return the rules music21 finds broken in the output of examples/realize_dump.rs."""
    progressions: dict[str, list[tuple]] = {}
    for line in lines:
        name, _, *keys = line.rstrip('\n').split('\t')
        top_first = tuple(pitch.Pitch(midi=int(k)) for k in reversed(keys))
        progressions.setdefault(name, []).append(top_first)
    broken = []
    for name, voicings in progressions.items():
        for index, voicing in enumerate(voicings):
            broken += [f'{name} chord {index}: {rule}'
                       for rule, test in SINGLE_RULES.items() if test(voicing)]
        for index, pair in enumerate(zip(voicings, voicings[1:])):
            broken += [f'{name} chords {index}-{index + 1}: {rule}'
                       for rule, test in PAIR_RULES.items() if test(*pair)]
    if not progressions:
        broken.append('no voicings on standard input')
    return broken


def part_notes(parts) -> list[list[tuple]]:
    return [sorted((ticks(n.offset), ticks(n.quarterLength), p.midi)
                   for n in part.stripTies().flatten().notes for p in n.pitches)
            for part in parts]


def musicxml_expected(stem: str) -> list[list[tuple]]:
    if stem == 'voices':
        lines = (DATA / 'musicxml' / 'voices.txt').read_text().splitlines()
        return [sorted(note for line in lines
                       for note in part_notes([converter.parse('tinynotation: ' + line)])[0])]
    if stem == 'chorale':
        soprano, alto, tenor, bass = part_notes(corpus.parse('bach/bwv227.7').expandRepeats().parts)
        return [sorted(soprano + alto), sorted(tenor + bass)]
    rows = [row.split('\t') for row in (DATA / 'tiny.tsv').read_text().splitlines()]
    return [sorted(tuple(int(field) for field in fields) for index, *fields in rows if index == stem)]


def musicxml_check(directory: Path) -> list[str]:
    """Return the files of examples/musicxml_dump.rs whose notes music21 reads differently."""
    paths = sorted(directory.glob('*.musicxml'))
    broken = []
    for path in paths:
        notes = part_notes(converter.parse(path, forceSource=True).parts)
        expected = musicxml_expected(path.stem)
        if notes != expected:
            broken.append(f'{path.name}: music21 reads {notes}, expected {expected}')
    if not paths:
        broken.append(f'no .musicxml files in {directory}')
    return broken


def midi_event_fields(event: midi.MidiEvent) -> list[str]:
    if isinstance(event.type, midi.MetaEvents):
        return [f'ff{event.type.value:02x}', '-', event.data.hex()]
    if isinstance(event.type, midi.SysExEvents):
        return [f'{event.type.value:02x}', '-', event.data.hex()]
    if isinstance(event.type, midi.ChannelModeMessages):
        status, data = 0xb0, [event.type.value, event.parameter2]
    else:
        status = event.type.value
        one_byte = (midi.ChannelVoiceMessages.PROGRAM_CHANGE,
                    midi.ChannelVoiceMessages.CHANNEL_KEY_PRESSURE)
        data = [event.data] if event.type in one_byte else [event.parameter1, event.parameter2]
    return [f'{status:02x}', str(event.channel - 1), bytes(data).hex()]


def midi_files(directory: Path) -> None:
    (directory / 'midi').mkdir(exist_ok=True)
    for path in sorted((DATA / 'midi').glob('*.mid')):
        file = midi.MidiFile()
        file.open(path)
        file.read()
        file.close()
        rows = [f'header\t{file.format}\t{file.ticksPerQuarterNote}\n']
        for index, track in enumerate(file.tracks):
            tick = 0
            for event in track.events:
                if isinstance(event, midi.DeltaTime):
                    tick += event.time
                    continue
                rows.append('\t'.join([str(index), str(tick), *midi_event_fields(event)]) + '\n')
        (directory / 'midi' / path.with_suffix('.tsv').name).write_text(''.join(rows))


GENERATORS = {
    'tiny': tiny,
    'key': key_analysis,
    'roman': roman_numerals,
    'romantext': romantext,
    'chordname': chordname,
    'midi': midi_files,
}


def differing_files(generated: Path) -> list[str]:
    differing = []
    for path in sorted(generated.rglob('*')):
        if path.is_dir():
            continue
        relative = path.relative_to(generated)
        committed = DATA / relative
        if (not committed.exists()) or (not filecmp.cmp(path, committed, shallow=False)):
            differing.append(str(relative))
    return differing


def report(broken: list[str]) -> int:
    for message in broken:
        print(message, file=sys.stderr)
    return 1 if broken else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('target', choices=['all', *GENERATORS, 'realize-check', 'musicxml-check'])
    parser.add_argument('directory', nargs='?', type=Path,
                        help='musicxml-check: the output directory of examples/musicxml_dump.rs')
    parser.add_argument(
        '--check',
        action='store_true',
        help='regenerate into a temporary directory and fail if tests/data differs',
    )
    args = parser.parse_args()
    if args.target == 'realize-check':
        return report(realize_check(sys.stdin))
    if args.target == 'musicxml-check':
        if args.directory is None:
            parser.error('musicxml-check needs the directory')
        return report(musicxml_check(args.directory))
    names = list(GENERATORS) if args.target == 'all' else [args.target]
    if not args.check:
        for name in names:
            GENERATORS[name](DATA)
        return 0
    with tempfile.TemporaryDirectory() as temporary:
        generated = Path(temporary)
        for name in names:
            GENERATORS[name](generated)
        differing = differing_files(generated)
    for relative in differing:
        print(f'tests/data/{relative} differs from music21; run tools/oracle.py without --check',
              file=sys.stderr)
    return 1 if differing else 0


if __name__ == '__main__':
    sys.exit(main())
