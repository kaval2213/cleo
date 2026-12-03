#!/usr/bin/env python3
"""Builds the drum machines' samples from two CC0-1.0 libraries.

    python3 -I tools/drum-samples.py {marfisa,brigliadoro}

Clones Virtuosity Drums (Versilian Studios, Karoryfer Samples) and the
Versilian Community Sample Library into libraries/ (sparse, blobless) at
pinned commits, sums a kit take's microphones, cuts every take, normalises it to its peak, dithers it to
16 bits (TPDF) and writes resources/<module>/<line>-<layer>-<take>.flac at
the source's rate. resources.toml keeps each file's SHA-256 and i16 scale
(the take is i16 * scale on the source's full scale) and each line's
loudness per layer. A run whose module is already in resources.toml checks
every file against it, writes only missing files and never rewrites the toml.
"""

import hashlib
import os
import re
import statistics
import subprocess
import sys
import tomllib
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
LIBRARIES = ROOT / "libraries"
RESOURCES = ROOT / "resources"
TOML = RESOURCES / "resources.toml"

LIBS = {
    "vd": ("https://github.com/sfzinstruments/virtuosity_drums", "9f04cf9a734527edfbb0a4eee1f674e45bbf71bc"),
    "vcsl": ("https://github.com/sgossner/VCSL", "c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e"),
}
CC0_HEADER = "Creative Commons Legal Code\n\nCC0 1.0 Universal"

# Dynamic marks soft to loud, for layers named by them.
DYNAMICS = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff"]

# Virtuosity Drums: the overhead pair, the one set every percussion instrument has.
VD = "Samples/perc/oh/"
# VCSL's percussion is one stereo mix per instrument.
VI = "Idiophones/Struck Idiophones/"
VM = "Membranophones/Struck Membranophones/"

L = r"(?P<layer>\d+)"
T = r"(?P<take>\d+)"
DYN = r"(?P<layer>[pmf]+)"

# (id, library, pattern, layers, takes in all). A pattern is a folder and a
# file name regex; a layer group orders the layers soft to loud (a number,
# a velocity range's low end, or a dynamic mark), a take group orders the
# takes. A list of patterns gives one layer each.
MARFISA = [
    ("conga-1", "vd", VD + rf"conga/Conga_22_HitN_{L}_\d+_rr{T}_Overhead\.wav", 3, 24),
    ("conga-2", "vcsl", VM + rf"Conga/Quinto_HitN_v{L}_rr{T}_Sum\.wav", 3, 6),
    ("cabasa", "vcsl", VI + rf"Cabasa/Cabasa1_Hit_rr{T}_Mid\.wav", 1, 2),
    ("shaker", "vcsl", VI + rf"Shaker, Small/Mid_ShakerHighFaster_Down_rr{T}\.wav", 1, 2),
    ("derbuka-1", "vcsl", VM + rf"Darbuka/Darbuka_4_hit_vl{L}_rr{T}\.wav", 2, 4),
    ("derbuka-2", "vcsl", VM + rf"Darbuka/Darbuka_2_hit_vl{L}_rr{T}\.wav", 2, 4),
    ("timbal-low", "vd", VD + rf"timbales/timb14_vl{L}_rr{T}\.wav", 4, 16),
    ("timbal-high", "vd", VD + rf"timbales/timb13_vl{L}_rr{T}\.wav", 5, 20),
    ("temple-block-low", "vd", VD + rf"woodblock/woodblock_lo_vl{L}_rr{T}\.wav", 6, 24),
    ("temple-block-high", "vd", VD + rf"woodblock/woodblock_hi_vl{L}_rr{T}\.wav", 6, 24),
    ("bongo-high", "vd", VD + rf"bongoh/BongoH_Hit1_v{L}_rr{T}_Overhead\.wav", 3, 24),
    ("bongo-low", "vd", VD + rf"bongol/BongoL_Hit1_v{L}_rr{T}_Overhead\.wav", 3, 24),
    ("agogo-high", "vd", VD + rf"agogo/Agogo_High_v{L}_rr{T}_Overhead\.wav", 3, 24),
    ("agogo-low", "vd", VD + rf"agogo/Agogo_Low_v{L}_rr{T}_Overhead\.wav", 2, 16),
    ("cowbell", "vd", VD + rf"cowbell/Cowbell1_Normal_v{L}_rr{T}_Overhead\.wav", 3, 21),
    ("claves", "vd", VD + rf"claves/Claves1_Hit_v{L}_rr{T}_Overhead\.wav", 3, 24),
    ("guiro-short", "vd", VD + rf"guiro/Guiro_Fast_rr{T}_Overhead\.wav", 1, 8),
    ("guiro-long", "vd", VD + rf"guiro/Guiro_Med_rr{T}_Overhead\.wav", 1, 8),
    ("large-shaker", "vd", VD + rf"shaker/LShaker_Shake1D_rr{T}_Overhead\.wav", 1, 7),
    ("tambourine", "vd", VD + rf"tambourine/Tamb1_Shake_rr{T}_Overhead\.wav", 1, 10),
    ("triangle-mute", "vd", VD + rf"triangle/Triangle1_HitM_(?:v1_)?rr{T}_Overhead\.wav", 1, 8),
    ("triangle-open", "vd", VD + rf"triangle/Triangle1_Hit_v{L}_rr{T}_Overhead\.wav", 2, 16),
    ("vibraslap", "vd", VD + rf"vibraslap/Vibraslap1_1_Hit_{L}_\d+_rr{T}_Overhead\.wav", 2, 16),
    ("sleigh-bells", "vd", VD + rf"sleighbells/Sleighbells_Hit_rr{T}_Overhead\.wav", 1, 8),
    ("bell-tree", "vd", VD + rf"belltree/BellTree_Stroke_rr{T}_Overhead\.wav", 1, 11),
    ("whistle-short", "vd", VD + rf"whistle/Overhead_BallWhistle_Short-{T}\.wav", 1, 6),
    ("whistle-long", "vd", VD + rf"whistle/Overhead_BallWhistle_Long-{T}\.wav", 1, 2),
    ("cuica-open", "vd", VD + rf"cuica/Long_p2_Main_vl1_rr{T}\.wav", 1, 7),
    ("cuica-mute", "vd", VD + rf"cuica/Long_p7_Main_vl1_rr{T}\.wav", 1, 5),
    ("cajon-high", "vcsl", VI + rf"Cajon/Cajon_hit1_{DYN}_rr{T}\.wav", 3, 6),
    ("cajon-low", "vcsl", VI + rf"Cajon/Cajon_hit3_{DYN}_rr{T}\.wav", 3, 6),
    ("frame-drum-low", "vcsl", VM + rf"Frame Drum/HDrumL_Hit_v{L}_rr{T}_Sum\.wav", 2, 4),
    ("frame-drum-low-mute", "vcsl", VM + rf"Frame Drum/HDrumL_HitMuted_v{L}_rr{T}_Sum\.wav", 2, 4),
    ("frame-drum-high", "vcsl", VM + rf"Frame Drum/HDrumS_Hit_v{L}_rr{T}_Sum\.wav", 2, 4),
    ("frame-drum-high-mute", "vcsl", VM + rf"Frame Drum/HDrumS_HitMuted_v{L}_rr{T}_Sum\.wav", 2, 4),
    ("slit-drum-low", "vcsl", VI + rf"Slit Drum/LogDrumLo_MedM_v{L}_rr1_Sum\.wav", 3, 3),
    ("slit-drum-high", "vcsl", VI + rf"Slit Drum/LogDrumHi_MedM_v{L}_rr1_Sum\.wav", 3, 3),
    ("clap", "vcsl", VI + rf"Claps/Clap_rr{T}\.wav", 1, 6),
    ("solo-clap", "vcsl", VI + rf"Claps/SoloClap_vl{L}\.wav", 4, 4),
    ("anvil", "vcsl", VI + rf"Anvil/Anvil_Hit1_v{L}_rr1_Mid\.wav", 3, 3),
    ("brake-drum", "vcsl", VI + rf"Brake Drum/BrakeDrum1_Hammer_v{L}_rr1_Mid\.wav", 3, 3),
    ("ratchet", "vcsl", VI + rf"Ratchet/Ratchet1_Crank_rr{T}_Mid\.wav", 1, 2),
    ("ratchet-roll", "vcsl", VI + r"Ratchet/Ratchet1_Fast_rr1_Mid\.wav", 1, 1),
    ("flexatone", "vcsl", VI + r"Flexatone/flexatone(?P<take>[12])\.wav", 1, 2),
    ("flexatone-slap", "vcsl", VI + rf"Flexatone/flexatone_slap{T}\.wav", 1, 2),
    ("slapstick", "vcsl", [VI + rf"Slapstick/slapstick_quiet_rr{T}\.wav", VI + rf"Slapstick/slapstick_rr{T}\.wav"], 2, 5),
    ("finger-cymbals", "vcsl", VI + r"Finger Cymbals/Fing_Cymb\.wav", 1, 1),
    ("mark-trees", "vcsl", VI + r"Mark Trees/Legacy/windchimes_(?P<take>asc1|desc1)\.wav", 1, 2),
    ("gong", "vcsl", VI + rf"Gong 1/gong_{DYN}\.wav", 4, 4),
    ("timpani-low", "vcsl", VM + rf"Timpani 2/Hit/Timpani1A_hit_v{L}_rr{T}_main\.wav", 3, 6),
    ("timpani-high", "vcsl", VM + rf"Timpani 2/Hit/Timpani5A_hit_v{L}_rr{T}_main\.wav", 3, 6),
    ("concert-bass-drum", "vcsl", VM + rf"Bass Drum 2/bassdrum_hit_{DYN}(?P<take>\d?)\.wav", 5, 8),
    ("concert-bass-drum-mute", "vcsl", VM + rf"Bass Drum 3 - Legacy/bdrum_muted_{DYN}_rr{T}\.wav", 6, 11),
    ("clash-cymbals", "vcsl", VI + rf"Clash Cymbals 1/cymbal_crash1_{DYN}{T}\.wav", 4, 8),
    ("clash-cymbals-choked", "vcsl", VI + rf"Clash Cymbals 1/cymbal_crash1_short{T}\.wav", 1, 2),
    ("suspended-cymbal-1", "vcsl", VI + rf"Suspended Cymbal 1/susCymb1_hit_{DYN}1\.wav", 4, 4),
    ("suspended-cymbal-2", "vcsl", VI + rf"Suspended Cymbal 2/susCymb2_hit_{DYN}1\.wav", 5, 5),
    ("concert-snare", "vcsl", VM + rf"Snare Drum, Modern 1/Snare2_HitSN_v{L}_rr{T}_Mid\.wav", 5, 10),
    ("field-snare", "vcsl", VM + rf"Snare Drum, Rope Tension/Low/RopeSnare_low_tsn_Main_vl{L}_rr{T}\.wav", 4, 8),
    ("tom-high", "vcsl", VM + rf"Tom 1/Stick/TomH_HitS_v{L}_rr{T}_Mid\.wav", 3, 6),
    ("tom-low", "vcsl", VM + rf"Tom 2/Stick/TomL_HitS_v{L}_rr{T}_Mid\.wav", 3, 6),
]

# Virtuosity Drums' kit: a take is the sum of these microphones at equal gain,
# the authors' basic kit (Programs/01-basic-kit.sfz); the close mics are mono.
KIT_MICS = ["kickmic", "snaremic", "oh"]
KIT_MAPS = "Programs/mappings/oh"
# A ladder (more than four velocity layers of one take) is cut into the
# levels' velocity bands 1-32, 33-64, 65-96, 97-127 by each layer's lowest
# velocity in the authors' map; four layers or fewer stay layers.
BAND_TOP = [32, 64, 96]

# (id, piece folder, articulation, takes per layer soft to loud).
BRIGLIADORO = [
    ("bass-drum", "kick", "kick_snoff", 4 * (4,)),
    ("snare-1", "snare", "snare_center", (10, 9, 9, 8)),
    ("snare-2", "snareoff", "snareoff_center", (3, 4, 3, 2)),
    ("closed-hat", "hh", "hh_closed", 4 * (4,)),
    ("rim", "snare", "snare_crossstick", (5, 4, 4, 3)),
    ("open-hat", "hh", "hh_open", 4 * (3,)),
    ("half-open-hat", "hh", "hh_half", 4 * (4,)),
    ("tom-low", "ltom", "ltom_center", (5, 4, 4, 3)),
    ("tom-high", "htom", "htom_center", (5, 4, 4, 3)),
    ("ride", "ride", "ride_ride", 3 * (4,)),
    ("crash", "crash", "crash_crash", 3 * (4,)),
    ("bass-drum-snares-on", "kick", "kick_snon", 4 * (4,)),
    ("tom-high-off-centre", "htom", "htom_offcenter", (5, 4, 4, 3)),
    ("tom-low-off-centre", "ltom", "ltom_offcenter", (3, 4, 3, 2)),
    ("tom-low-rimshot", "ltom", "ltom_rimshot", (3, 3, 2, 2)),
    ("tom-low-half-muted", "ltom", "ltom_halfopen", (5, 4, 4, 3)),
    ("tom-low-muted", "ltom", "ltom_muted", (5, 4, 4, 3)),
    ("tom-low-cross-stick", "ltom", "ltom_crossstick", (3, 3, 2, 2)),
    ("snare-1-off-centre", "snare", "snare_offcenter", (10, 9, 9, 8)),
    ("snare-1-rimshot", "snare", "snare_rimshot", (3, 4, 3, 2)),
    ("snare-1-stick-shot", "snare", "snare_stickshot1", (3, 2, 2, 1)),
    ("snare-1-stick-shot-2", "snare", "snare_stickshot2", (5, 4, 4, 3)),
    ("snare-1-half-muted", "snare", "snare_halfopen", (5, 4, 4, 3)),
    ("snare-1-muted", "snare", "snare_muted", (5, 4, 4, 3)),
    ("snare-1-flam", "snare", "snare_flam", (3, 4, 3, 2)),
    ("snare-1-buzz", "snare", "snare_buzz", (3, 4, 3, 2)),
    ("snare-2-off-centre", "snareoff", "snareoff_offcenter", (3, 4, 3, 2)),
    ("snare-2-cross-stick", "snareoff", "snareoff_crossstick", (3, 3, 2, 2)),
    ("snare-2-stick-shot", "snareoff", "snareoff_stickshot1", (3, 3, 2, 2)),
    ("snare-2-stick-shot-2", "snareoff", "snareoff_stickshot2", (3, 4, 3, 2)),
    ("snare-2-half-muted", "snareoff", "snareoff_halfopen", (3, 4, 3, 2)),
    ("snare-2-muted", "snareoff", "snareoff_muted", (3, 4, 3, 2)),
    ("snare-2-flam", "snareoff", "snareoff_flam", (3, 4, 3, 2)),
    ("snare-2-buzz", "snareoff", "snareoff_buzz", (3, 4, 3, 2)),
    ("pedal-hat", "hh", "hh_pedal", 3 * (4,)),
    ("three-quarter-hat", "hh", "hh_34", 4 * (4,)),
    ("splash-hat", "hh", "hh_splash", (4,)),
    ("ride-bell", "ride", "ride_bell", 3 * (3,)),
    ("flat-ride", "flatride", "flatride_ride", 3 * (4,)),
    ("crash-sizzle", "crash", "crash_sizzle", 3 * (4,)),
    ("flat-ride-crash", "flatride", "flatride_crash", 4 * (1,)),
]


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def natural(text):
    return [int(part) if part.isdigit() else part for part in re.split(r"(\d+)", text or "")]


def layer_rank(text):
    if text in DYNAMICS:
        return DYNAMICS.index(text)
    return int(text)


def fetch(lib, folders):
    url, commit = LIBS[lib]
    path = LIBRARIES / lib
    if not path.exists():
        run("git", "clone", "--quiet", "--filter=blob:none", "--no-checkout", url, str(path))
        run("git", "-C", str(path), "sparse-checkout", "set", "--cone")
    run("git", "-C", str(path), "sparse-checkout", "add", *sorted(folders))
    run("git", "-C", str(path), "checkout", "--quiet", "--detach", commit)
    licence = (path / "LICENSE").read_text()
    if not licence.startswith(CC0_HEADER):
        sys.exit(f"{lib}: LICENSE is not CC0-1.0")
    return path


def line_files(root, patterns):
    """The line's source files as layers soft to loud, each its takes in order."""
    layers = {}
    for index, pattern in enumerate(patterns):
        folder, name = pattern.rsplit("/", 1)
        regex = re.compile(name)
        for entry in os.listdir(root / folder):
            match = regex.fullmatch(entry)
            if match is None:
                continue
            groups = match.groupdict()
            rank = layer_rank(groups["layer"]) if "layer" in groups else index
            layers.setdefault(rank, []).append((natural(groups.get("take")), root / folder / entry))
    return [[path for _, path in sorted(takes)] for _, takes in sorted(layers.items())]


def marfisa_lines():
    """Each line as layers soft to loud, each its takes, a take its source files."""
    roots = {}
    for lib in LIBS:
        folders = {
            pattern.rsplit("/", 1)[0]
            for _, line_lib, patterns, _, _ in MARFISA
            if line_lib == lib
            for pattern in (patterns if isinstance(patterns, list) else [patterns])
        }
        if folders:
            roots[lib] = fetch(lib, folders)
    lines = []
    for line, lib, patterns, layer_count, take_count in MARFISA:
        patterns = patterns if isinstance(patterns, list) else [patterns]
        layers = line_files(roots[lib], patterns)
        found = (len(layers), sum(len(takes) for takes in layers))
        assert found == (layer_count, take_count), f"{line}: {found} layers and takes, expected {(layer_count, take_count)}"
        lines.append((line, [[[path] for path in takes] for takes in layers]))
    return lines


def kit_regions(root, articulation):
    """(velocity layer, round robin, lowest velocity, file name without the mic) of each region of the map."""
    regions = []
    for region in (root / KIT_MAPS / f"{articulation}_map.sfz").read_text().split("<region>")[1:]:
        opcodes = dict(re.findall(r"^(\w+)=(\S+)$", region, re.MULTILINE))
        name = opcodes["sample"].rsplit("/", 1)[1].removeprefix("oh_")
        match = re.fullmatch(rf"{articulation}(?:_vl(\d+))?(?:_rr(\d+))?\.flac", name)
        assert match is not None, f"{articulation}: unexpected sample {name}"
        layer, take = (int(group or 1) for group in match.groups())
        regions.append((layer, take, int(opcodes.get("lovel", 1)), name))
    return regions


def brigliadoro_lines():
    pieces = {piece for _, piece, _, _ in BRIGLIADORO}
    root = fetch("vd", {f"Samples/{mic}/{piece}" for mic in KIT_MICS for piece in pieces} | {KIT_MAPS})
    lines = []
    for line, piece, articulation, expected in BRIGLIADORO:
        regions = kit_regions(root, articulation)
        ladder = len({layer for layer, _, _, _ in regions}) > 4
        layers = {}
        for layer, take, lowest, name in sorted(regions):
            band = sum(lowest > top for top in BAND_TOP) if ladder else layer
            sources = [root / "Samples" / mic / piece / f"{mic}_{name}" for mic in KIT_MICS]
            layers.setdefault(band, []).append(sources)
        layers = [takes for _, takes in sorted(layers.items())]
        found = tuple(len(takes) for takes in layers)
        assert found == expected, f"{line}: takes per layer {found}, expected {expected}"
        lines.append((line, layers))
    return lines


def decode(path):
    probe = run(
        "ffprobe", "-v", "error", "-select_streams", "a:0",
        "-show_entries", "stream=sample_rate,channels", "-of", "csv=p=0", str(path),
        capture_output=True, text=True,
    ).stdout.split(",")
    rate, channels = int(probe[0]), int(probe[1])
    raw = run("ffmpeg", "-v", "error", "-i", str(path), "-f", "f64le", "-", capture_output=True).stdout
    frames = np.frombuffer(raw, dtype="<f8").reshape(-1, channels)
    if channels == 1:
        frames = np.repeat(frames, 2, axis=1)
    assert frames.shape[1] == 2, f"{path}: {channels} channels"
    return rate, frames


def decode_sum(paths):
    """The files summed at equal gain, a shorter one padded with silence."""
    decoded = [decode(path) for path in paths]
    rates = {rate for rate, _ in decoded}
    assert len(rates) == 1, f"{paths[0]}: rates {rates}"
    total = np.zeros((max(len(frames) for _, frames in decoded), 2))
    for _, frames in decoded:
        total[: len(frames)] += frames
    return rates.pop(), total


def window_power(frames, width):
    """Mean square of both channels over each window of `width` frames."""
    power = np.concatenate(([0.0], np.cumsum(np.mean(frames * frames, axis=1))))
    return (power[width:] - power[:-width]) / width


def cut(rate, frames):
    """From 0.5 ms before the first frame above peak -50 dB to 10 ms after the
    last 10 ms window above peak -70 dB RMS, the last 10 ms faded out."""
    peak = np.max(np.abs(frames))
    first = np.argmax(np.max(np.abs(frames), axis=1) > peak * 10 ** (-50 / 20))
    start = max(0, first - round(0.0005 * rate))
    width = round(0.010 * rate)
    loud = np.flatnonzero(window_power(frames, width) > (peak * 10 ** (-70 / 20)) ** 2)
    end = min(len(frames), loud[-1] + 2 * width)
    taken = frames[start:end].copy()
    fade = 0.5 * (1 + np.cos(np.pi * np.arange(1, width + 1) / width))
    taken[-width:] *= fade[:, None]
    return taken


def loudness(rate, frames):
    """The highest 50 ms RMS."""
    width = min(len(frames), round(0.050 * rate))
    return float(np.sqrt(np.max(window_power(frames, width))))


def encode(rate, frames, seed, path):
    """i16 normalised to the take's peak with TPDF dither, as FLAC; returns the scale."""
    scale = float(np.max(np.abs(frames))) / 32766
    rng = np.random.default_rng(seed)
    dither = rng.random(frames.shape) - rng.random(frames.shape)
    pcm = np.rint(frames / scale + dither).astype("<i2")
    run(
        "ffmpeg", "-v", "error", "-y", "-f", "s16le", "-ar", str(rate), "-ac", "2", "-i", "-",
        "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact",
        "-c:a", "flac", "-compression_level", "8", str(path),
        input=pcm.tobytes(),
    )
    return scale


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build(module, lines, known):
    """Writes the module's files; returns its toml section and the mismatches against `known`."""
    out = RESOURCES / module
    out.mkdir(parents=True, exist_ok=True)
    temp = out / ".building.flac"

    section = {"loudness": {}, "files": {}}
    errors = []
    total_frames = 0
    total_bytes = 0
    total_takes = 0
    for line, layers in lines:
        longest = 0.0
        section["loudness"][line] = []
        for layer, takes in enumerate(layers, 1):
            levels = []
            for take, sources in enumerate(takes, 1):
                name = f"{line}-{layer}-{take}.flac"
                rate, frames = decode_sum(sources)
                frames = cut(rate, frames)
                levels.append(loudness(rate, frames))
                seed = int.from_bytes(hashlib.sha256(f"{module}/{name}".encode()).digest()[:8], "little")
                scale = encode(rate, frames, seed, temp)
                digest = sha256(temp)
                section["files"][name] = {"sha256": digest, "scale": scale}
                expected = known.get("files", {}).get(name, {}).get("sha256")
                if (expected is not None) and (expected != digest):
                    errors.append(f"{name}: SHA-256 differs from resources.toml")
                elif (out / name).exists() and (sha256(out / name) == digest):
                    temp.unlink()
                else:
                    temp.replace(out / name)
                total_frames += len(frames)
                total_bytes += (out / name).stat().st_size if (out / name).exists() else 0
                longest = max(longest, len(frames) / rate)
            section["loudness"][line].append(float(f"{statistics.median(levels):.6g}"))
        take_count = sum(len(takes) for takes in layers)
        total_takes += take_count
        print(f"{line}: {len(layers)} layers, {take_count} takes, longest {longest:.2f} s")
    temp.unlink(missing_ok=True)
    print(
        f"{module}: {len(lines)} lines, {total_takes} takes, "
        f"{total_frames / 1e6:.1f} million stereo frames, {total_bytes / 1e6:.1f} MB of FLAC"
    )
    return section, errors


def toml_value(value):
    if isinstance(value, dict):
        return "{ " + ", ".join(f"{key} = {toml_value(item)}" for key, item in value.items()) + " }"
    if isinstance(value, list):
        return "[" + ", ".join(toml_value(item) for item in value) + "]"
    if isinstance(value, str):
        return f'"{value}"'
    return repr(value)


def write_toml(data):
    text = ["# Written by tools/drum-samples.py: per module, each line's loudness per layer (the median\n"
            "# over its takes of the highest 50 ms RMS) and each file's SHA-256 and i16 scale.\n"]
    for module, section in data.items():
        for table, entries in section.items():
            text.append(f"\n[{module}.{table}]\n")
            for key, value in entries.items():
                quoted = key if re.fullmatch(r"[A-Za-z0-9_-]+", key) else f'"{key}"'
                text.append(f"{quoted} = {toml_value(value)}\n")
    TOML.write_text("".join(text))


MODULES = {"marfisa": marfisa_lines, "brigliadoro": brigliadoro_lines}


def main():
    if (len(sys.argv) != 2) or (sys.argv[1] not in MODULES):
        sys.exit(f"usage: python3 -I tools/drum-samples.py {{{','.join(MODULES)}}}")
    module = sys.argv[1]
    data = tomllib.loads(TOML.read_text()) if TOML.exists() else {}
    known = data.get(module, {})
    section, errors = build(module, MODULES[module](), known)
    if known and (known != section):
        errors.append("loudness, scales or files differ from resources.toml")
    if errors:
        sys.exit("\n".join(errors) + f"\nto rebuild on purpose, delete [{module}.*] from resources.toml")
    if not known:
        data[module] = section
        write_toml(data)


if __name__ == "__main__":
    main()
