# Satchel

A light Windows front end for WinGet, Scoop and Chocolatey. Rust and egui, drawn on the processor (no graphics driver, no web view), one exe, no runtime.
Targets 64-bit Windows 10 1809 or newer.

## Download
Get `Satchel.zip` from the [Releases page](https://github.com/jasonrobloxprox/satchel/releases/latest), unzip it and open `Satchel.exe`. There is nothing to install.
It isn't signed, so Windows may show a "Windows protected your PC" notice the first time.

Satchel is unofficial: it isn't made or endorsed by Microsoft, Scoop or Chocolatey.

## Build
`cargo build --release` with Rust's `x86_64-pc-windows-gnu` toolchain. No other tools are needed: `build.rs` draws the icon
and writes the resources, and `vendor/windows-link` uses the import libraries that ship with Rust.
`build-release.sh` (Git Bash) makes the copy to give away, without this PC's user name inside.
Windows' 260-character path limit applies, so set `CARGO_TARGET_DIR` to a short folder if the project path is long.

## Layout
Behaviour:
- `src/engine.rs` the job queue, lookups, saved list, and what may be done when
- `src/parse.rs` reads tables by column position and never by English words
- `src/proc.rs` runs commands without a shell; WinGet stays outside job objects (the comment there says why), and gets a hidden console for installs, because it only reports progress to a terminal
- `src/progress.rs` which step a job is on and how far, from what the package manager prints
- `src/managers.rs` commands, exit codes and plain-language errors
- `src/elevate.rs` short-lived administrator helper for Chocolatey

Window:
- `src/app.rs` the screens; asks the engine, decides nothing about packages itself
- `src/theme.rs` every colour, size and shared control
- `src/window.rs` the window: draws only when something changes
- `src/raster.rs` turns egui's shapes into pixels
- `src/clip.rs` copy and paste

## Test
- `cargo test`: parsing, process handling, and the screens (clicks and keys, without opening a window)
- `JOB="winget|install|Some.App" cargo test --test progress -- --ignored --nocapture`: runs a real job, which changes the PC, and prints its progress
- `SHOTS=<folder> cargo test pictures`: saves a picture of every screen at three sizes, light and dark
- `cargo test --test overlap -- --ignored --test-threads=1`: real WinGet, read-only
- `SATCHEL_EXE=<path> cargo test --test elevated -- --ignored`: Chocolatey helper, asks for a package that doesn't exist
- `examples/fake_winget.rs`: stand-in for `winget.exe` to try long lists, failures and hangs safely

## Licence
MIT, see `LICENSE`. The icons are under their own ISC licence.

## Credits
Icons by Lucide (`assets/fonts/Lucide-LICENSE.txt`). Built on egui, winit and AccessKit.
