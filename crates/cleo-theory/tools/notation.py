#!/usr/bin/env python3
"""Render a TinyNotation string, a RomanText file or a MusicXML file as SVG: music21 writes LilyPond, lilypond draws it."""
import argparse
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

FOLDER = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(FOLDER.parent))

from music21 import converter, harmony, roman, stream
from music21.lily.translate import LilypondConverter

MUSICXML_SUFFIXES = {'.musicxml', '.xml', '.mxl'}


def romantext_score(path: Path):
    score = converter.parse(path, format='romantext', forceSource=True)
    score.remove(list(score.recurse().getElementsByClass(harmony.NoChord)), recurse=True)
    for numeral in score.recurse().getElementsByClass(roman.RomanNumeral):
        numeral.lyric = numeral.figure
    return score


def musicxml_score(source: str):
    score = converter.parse(source, forceSource=True)
    for measure in score.recurse().getElementsByClass(stream.Measure):
        if not measure.hasVoices():
            continue
        first_voice = measure.voices[0]
        for element in list(measure.getElementsByOffset(0).getElementsNotOfClass(stream.Voice)):
            measure.remove(element)
            first_voice.insert(0, element)
    return score


def score_of(source: str):
    suffix = Path(source).suffix.lower()
    if suffix == '.rntxt':
        return romantext_score(Path(source))
    if suffix in MUSICXML_SUFFIXES:
        return musicxml_score(source)
    return converter.parse('tinynotation: ' + source)


def render(score, output: Path) -> None:
    with tempfile.TemporaryDirectory() as directory:
        lilypond = Path(directory) / 'score.ly'
        writer = LilypondConverter()
        writer.loadFromMusic21Object(score)
        writer.headerScheme.content = ''
        writer.writeLyFile(fp=lilypond)
        subprocess.run(
            [
                'lilypond',
                '--silent',
                '--svg',
                '-dcrop',
                '-dno-point-and-click',
                '-o', str(lilypond.with_suffix('')),
                str(lilypond),
            ],
            check=True,
        )
        shutil.move(lilypond.with_suffix('.cropped.svg'), output)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('input', help='a .rntxt or .musicxml (.xml, .mxl) file; anything else is read as a TinyNotation string')
    parser.add_argument('output', type=Path, help='the SVG file to write')
    args = parser.parse_args()
    render(score_of(args.input), args.output)
    return 0


if __name__ == '__main__':
    sys.exit(main())
