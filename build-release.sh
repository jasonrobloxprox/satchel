#!/bin/bash
# Builds the copy to give away. Rust normally writes this PC's user name into the program; the flags below keep it out.
X=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$(cygpath -w ~/.cargo)=cargo${X}--remap-path-prefix=$(cygpath -w ~/.rustup)=rustup${X}--remap-path-prefix=$(cygpath -w "$PWD")=satchel"
cargo build --release --locked
