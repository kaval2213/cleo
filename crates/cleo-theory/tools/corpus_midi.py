#!/usr/bin/env python3
"""List corpus works that fit Cleo's bars, export them as MIDI, and write the manifest of the chosen ones."""
import argparse
import sys
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

FOLDER = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(FOLDER.parent))

from music21 import common, corpus, meter

CONTENT = FOLDER / 'content'
CORPUS = FOLDER.parent / 'music21' / 'corpus'

MANIFEST_WORKS = [
    'bach/bwv66.6',
    'bach/bwv10.7',
    'bach/bwv140.7',
    'bach/bwv227.7',
    'bach/bwv245.14',
    'joplin/maple_leaf_rag',
    'liliuokalani/aloha_oe',
    'lusitano/allor_che_ignuda',
    'corelli/opus3no1/1grave',
    'beach/prayer_of_a_tired_child',
    'webern/webern_dormi_jesu_op_16_no_2',
]

MANIFEST_COLUMNS = [
    'path', 'composer', 'title', 'parts', 'bars', 'pickup', 'metre',
    'rights', 'creators', 'encoder', 'source',
]


def one_line(text) -> str:
    return ' '.join(str(text or '').split())


def fits_cleo_bars(time_signature: str) -> bool:
    quarters = meter.TimeSignature(time_signature).barDuration.quarterLength
    return (4 % quarters == 0) or (quarters % 4 == 0)


def list_candidates(query: str) -> None:
    for entry in corpus.search(query):
        metadata = entry.metadata
        metres = metadata.timeSignatures or []
        if (not metres) or (not all(fits_cleo_bars(metre) for metre in metres)):
            continue
        fields = [
            str(entry.sourcePath),
            one_line(metadata.composer),
            one_line(metadata.bestTitle),
            str(metadata.numberOfParts),
            ', '.join(metres),
        ]
        print('\t'.join(fields))


def output_name(corpus_path: str) -> str:
    return corpus_path.rsplit('.', 1)[0].replace('/', '_') + '.mid'


def export(works: list[str]) -> None:
    out = CONTENT / 'out'
    out.mkdir(parents=True, exist_ok=True)
    for work in works:
        score = corpus.parse(work)
        path = out / output_name(score.metadata.corpusFilePath)
        score.write('midi', fp=path)
        print(path.relative_to(FOLDER))


def identification(path: Path) -> ET.Element | None:
    if path.suffix == '.mxl':
        with zipfile.ZipFile(path) as archive:
            container = ET.fromstring(archive.read('META-INF/container.xml'))
            text = archive.read(container.find('.//{*}rootfile').get('full-path'))
    else:
        text = path.read_bytes()
    return ET.fromstring(text).find('identification')


def stated(texts) -> str:
    return ' / '.join(text for text in map(one_line, texts) if text) or 'none stated'


def texts(element: ET.Element | None, tag: str) -> list[str]:
    return [] if element is None else [found.text for found in element.findall(tag)]


def creators(element: ET.Element | None) -> list[str]:
    found = [] if element is None else element.findall('creator')
    return [f"{creator.get('type', 'creator')}: {creator.text}" for creator in found if creator.get('type') != 'composer']


def manifest_row(work: str) -> str:
    score = corpus.parse(work)
    corpus_path = score.metadata.corpusFilePath
    first_part = score.parts[0]
    measures = first_part.getElementsByClass('Measure')
    first = measures.first()
    pickup = first.duration.quarterLength if first.duration.quarterLength < first.barDuration.quarterLength else 0
    metres = dict.fromkeys(ts.ratioString for ts in first_part.recurse().getElementsByClass(meter.TimeSignature))
    found = identification(CORPUS / corpus_path)
    fields = [
        corpus_path,
        stated([score.metadata.composer]),
        one_line(score.metadata.bestTitle),
        str(len(score.parts)),
        str(len(measures)),
        str(common.numToIntOrFloat(pickup)),
        ', '.join(metres),
        stated(texts(found, 'rights')),
        stated(creators(found)),
        stated(texts(found, 'encoding/encoder')),
        stated(texts(found, 'source')),
    ]
    return '\t'.join(fields) + '\n'


def write_manifest() -> None:
    rows = ['\t'.join(MANIFEST_COLUMNS) + '\n', *(manifest_row(work) for work in MANIFEST_WORKS)]
    (CONTENT / 'manifest.tsv').write_text(''.join(rows))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    listing = commands.add_parser('list', help='print the matching works whose bars fit Cleo\'s 4/4 bars')
    listing.add_argument('query', help='a regular expression matched against the composer, title or path')
    exporting = commands.add_parser('export', help='write works as MIDI files into content/out/')
    exporting.add_argument(
        'works',
        nargs='*',
        default=MANIFEST_WORKS,
        help='corpus paths, as corpus.parse takes them (default: the works of the manifest)',
    )
    commands.add_parser('manifest', help='write content/manifest.tsv for the works in MANIFEST_WORKS')
    args = parser.parse_args()
    if args.command == 'list':
        list_candidates(args.query)
    elif args.command == 'export':
        export(args.works)
    else:
        write_manifest()
    return 0


if __name__ == '__main__':
    sys.exit(main())
