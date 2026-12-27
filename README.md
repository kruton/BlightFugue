![Rust](https://github.com/Blightmud/Blightmud/workflows/Test%20&%20Build/badge.svg)
![GitHub commits since latest release (by SemVer)](https://img.shields.io/github/commits-since/blightmud/blightmud/latest?sort=semver)
![GitHub issues by-label](https://img.shields.io/github/issues-raw/blightmud/blightmud/bug)
[![dependency status](https://deps.rs/repo/github/blightmud/blightmud/status.svg)](https://deps.rs/repo/github/blightmud/blightmud)
![Security audit](https://github.com/Blightmud/blightmud/workflows/Security%20audit/badge.svg)
[![Coverage Status](https://coveralls.io/repos/github/Blightmud/Blightmud/badge.svg?branch=dev)](https://coveralls.io/github/Blightmud/Blightmud?branch=dev)
[![Discord](https://img.shields.io/discord/712214526463836191?label=Discord)](https://discord.gg/qnxgUC5)

<p align="center">
  <img width="300" height="300" src="resources/images/logo.png">
</p>

# Blightmud  : A mud client for the terminal

Blightmud has been a passion project of mine for some time. A big user of the
old but great [tinyfugue](http://tinyfugue.sourceforge.net/) I always wanted to
create my own similar mud client. Even though I don't play much muds these
days.

## The name?

The client is written in rust. Some navigating throught the thesaurus brought
me to the word **blight** and here we are.

## Features

- Completely terminal based (mac and linux)
- Telnet:
  - TLS
  - GMCP
  - MSDP
  - MCCP2 (compress2)
  - NAWS
  - TTYPE
  - TELNET CHARSET
  - MSSP
- Lua scripting:
  - Output and sending
  - Aliases
  - Triggers
  - Timers
  - [Configurable status fields](resources/help/status.md) with styling and accessibility metadata
  - Persistent storage
  - Session storage
  - Keybindings
  - Audio playback (music/ambiance and sound effects)
  - Text-To-Speech
  - Mouse scrolling
  - Plugins
  - Sockets (TCP connecting and sending only)
  - Spellchecking
- Low resource and fast
- In client help and manuals
- Native Text-To-Speech functionality (optional compile)
- Text searching
- Tab completion
- Split view when scrolling
- Screen reader friendly mode
- Default [Ratatui screen](resources/help/widgets.md) with searchable lists, progress bars and experimental Linux AT-SPI support. Use `/set widget_mode off` for split mode.

## Demo

![screenshot](resources/images/demo.gif)

## Installation

- **Ubuntu/Debian**      : Deb packages can be found on the releases page
- **Archlinux/Manjaro**  : Packages are available on [AUR](https://aur.archlinux.org/packages/?O=0&K=blightmud)
- **NixOS/Nix**          : Packages are available in [NixPkgs](https://search.nixos.org/packages?channel=unstable&from=0&size=50&sort=relevance&type=packages&query=blightmud), or from our [Flake](flake.nix)
- **Mac/Homebrew**       : We have a homebrew tap `brew tap Blightmud/blightmud` (Apple Silicon / ARM64; if you're on Intel (x86_64) compiling is the best option)
- **Cargo**              : If you have rust installed just run `cargo install --git https://github.com/blightmud/blightmud blightmud` from your favourite terminal.
- **Other/Alternative**  : Download source and run `cargo install --path .` from the project root
- **Windows**            : No native windows support but Blightmud runs fine under WSL

## Usage

The following command line options are available when running Blightmud from a terminal:

| Option | Description |
|--------|-------------|
| `-c`, `--connect <HOST:PORT>` | Connect to a server on startup |
| `-t`, `--tls` | Use TLS when connecting (only applies with `--connect`) |
| `-n`, `--no-verify` | Don't verify the cert for the TLS connection |
| `-s`, `--script <PATH>` | Launch using the provided script instead of the defaults |
| `-T`, `--tts` | Use the TTS system (only in builds compiled with TTS) |
| `-w`, `--world <WORLD>` | Connect to a predefined world |
| `-r`, `--reader-mode` | Force screen reader friendly mode |
| `-V`, `--verbose` | Enable verbose logging |
| `--no-update-check` | Skip checking for new Blightmud versions at startup |
| `--codec <CODEC>` | Specify the codec to use for the MUD (eg. `UTF8`) |
| `-v`, `--version` | Print version information and exit |
| `-h`, `--help` | Print the help menu and exit |

The authoritative list for your build is always available by running `blightmud --help`, and the same reference is available in-client via `/help command_line`.

## Multiple worlds

Use `/world name` to connect or switch to a saved server. Use `/world -b name` to open
another in the background. Alt-W jumps to unread activity. See [worlds](resources/help/worlds.md)
or `/help worlds` for commands and Lua callback context.

After `cargo build`, run `python3 scripts/test-worlds.py` with tmux installed to check
switching, draft restoration, picker navigation, and output routing against two local servers.
The test uses a temporary profile via `BLIGHTMUD_DEBUG_DIR` in debug builds.

For the experimental Linux screen reader bridge, build with
`cargo build --features accessibility`, then enter
`/set accessibility on`. The optional `/usr/bin/python3 scripts/test-widgets-atspi.py`
smoke test uses tmux, PyGObject and a private AT-SPI bus to verify focus, progress
values and selection. See [widgets](resources/help/widgets.md) for Lua examples.

## Compiling

- Install rust
- Run `cargo build` to compile
- Run `cargo run` to run

The default build includes spellchecking and runs without ALSA. Build dependencies include OpenSSL, pkg-config and libclang.
- Ubuntu    `apt install pkg-config libssl-dev libclang-dev` (libopenssl-dev on older versions)
- Arch      `pacman -S pkgconf openssl clang`

### Compile with text-to-speech

- Install rust
- Run `cargo build --features text-to-speech` to compile
- Run `cargo run --features text-to-speech` to run

In order for this to build correctly you will need to install some additional
dev dependencies: **libclang** and **libspeechd**. Below are some installation
commands that might fit your system:

- Ubuntu    `apt install libclang-dev libspeechd-dev speech-dispatcher speech-dispatcher-espeak espeak`
- Arch      `pacman -S speech-dispatcher espeak`

### Compile without spellchecking

Some users may encounter issues building the spellcheck feature on MacOS ARM64 (M1/M2). To
build Blightmud without spellcheck and animations, use `--no-default-features`. E.g.:

- Install rust
- Run `cargo build --no-default-features` or `cargo build --no-default-features --features text-to-speech`
- Run `cargo run --no-default-features` or `cargo run --no-default-features --features text-to-speech` to run

### Compile with audio

Use `cargo build --features audio` or `cargo run --features audio` for sound playback.
On Linux, install the ALSA development package first (`libasound2-dev` on Ubuntu
or `alsa-lib` on Arch). Use `--features audio,text-to-speech` for both features.

### Nix

If you're using [Nix](https://nixos.org/) or NixOS you can try Blightmud
right away with:

- `nix run github:blightmud/blightmud`

For developers, once you've cloned this repo you can use the 
[Blightmud flake](flake.nix) directly, or with [direnv](https://direnv.net/), to
have a ready-to-go and self-contained build environment:

- Run `nix build` to build Blightmud without text to speech.
- Run `nix build .#blightmud-tts` to build Blightmud with text to speech.
- Run `nix develop` to enter a dev. env. with Rust nightly.
- Run `nix develop .#stable` to enter a dev. env. with the latest stable Rust.

## Support, questions and help

Join our [discord](https://discord.gg/qnxgUC5) post an [issue](https://github.com/Blightmud/Blightmud/issues/new/choose) or post a question in [discussions](https://github.com/Blightmud/Blightmud/discussions)

## Contributing

All contributions are welcome. Check out [contributing guidelines](CONTRIBUTING.md).

## Side notes

This is my first rust project that has actually grown a bit. Some things might
look silly but thanks to rust they should still be safe. Anywho. If you find
some antipattern where you have a better idea I'm more then happy to se the PR
and learn some more rustier ways.
