#!/bin/sh
set -eu
cd "$(dirname "$0")"
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
tools/oracle.py all --check
tools/gen_tables.py --check
voicings=$(cargo run --quiet --example realize_dump)
printf '%s\n' "$voicings" | tools/oracle.py realize-check
musicxml=$(mktemp -d)
trap 'rm -r "$musicxml"' EXIT
cargo run --quiet --example musicxml_dump -- "$musicxml"
tools/oracle.py musicxml-check "$musicxml"
