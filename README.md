# BlightFugue

BlightFugue is a fork of [Blightmud](https://github.com/Blightmud/Blightmud),
the Rust terminal MUD client created by Linus Probert and its contributors.
It takes inspiration from [TinyFugue](https://tinyfugue.sourceforge.net/)
for playing and programming across multiple MUDs and MOOs in one terminal.

- Keep [multiple worlds](resources/help/worlds.md) connected with separate
  drafts, histories, scripts and logs. Arrange them in nested panes.
- Press Ctrl-R to search commands, Alt-R to search output and Alt-A to
  see unread activity across worlds.
- Edit multiline commands and MOO code, including MCP SimpleEdit documents.
- Customize [status fields](resources/help/status.md), key bindings and
  [dialogs](resources/help/widgets.md) in Lua.
- Type `/help` to search the built-in manual and plugin documentation.

## Installation

From a checkout of this repository, install the client with Rust and Cargo.

```sh
cargo install --locked --path .
blightfugue
```

See [Compiling](#compiling) for dependencies, optional features and Nix.
The default build works without ALSA. Linux and macOS are supported.
On Windows, use WSL.

## Moving from Blightmud

Release builds use `~/.config/blightfugue` for settings and scripts and
`~/.local/share/blightfugue` for data, plugins and logs. To carry over an
existing profile, close both clients and copy the two Blightmud directories
once before starting BlightFugue. These commands skip existing destinations.

```sh
test -e ~/.config/blightfugue || cp -a ~/.config/blightmud ~/.config/blightfugue
test -e ~/.local/share/blightfugue || cp -a ~/.local/share/blightmud ~/.local/share/blightfugue
```

The Lua module is still named `blight`. Review hardcoded paths in your
scripts and see [migration notes](resources/help/changes.md) for API changes.
Debug builds use `.run/` in the checkout by default.

## Usage

The following command line options are available when running BlightFugue from a terminal:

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
| `--no-update-check` | Skip checking for new BlightFugue versions at startup |
| `--codec <CODEC>` | Specify the codec to use for the MUD (eg. `UTF8`) |
| `-v`, `--version` | Print version information and exit |
| `-h`, `--help` | Print the help menu and exit |

The authoritative list for your build is always available by running `blightfugue --help`, and the same reference is available in-client via `/help command_line`.

## Multiple worlds

Use `/world name` to connect or switch to a saved server. Use `/world -b name` to open
another in the background. Alt-W jumps to unread activity. See [worlds](resources/help/worlds.md)
or `/help worlds` for commands and Lua callback context.

After `cargo build`, run `python3 scripts/test-worlds.py` with tmux installed to check
switching, draft restoration, picker navigation, and output routing against two local servers.
The test uses a temporary profile via `BLIGHTFUGUE_DEBUG_DIR` in debug builds.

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
build BlightFugue without spellcheck and animations, use `--no-default-features`. E.g.:

- Install rust
- Run `cargo build --no-default-features` or `cargo build --no-default-features --features text-to-speech`
- Run `cargo run --no-default-features` or `cargo run --no-default-features --features text-to-speech` to run

### Compile with audio

Use `cargo build --features audio` or `cargo run --features audio` for sound playback.
On Linux, install the ALSA development package first (`libasound2-dev` on Ubuntu
or `alsa-lib` on Arch). Use `--features audio,text-to-speech` for both features.

### Nix

From the checkout run `nix run .`, `nix build` or `nix build .#blightfugue-tts`.
Use `nix develop` for nightly Rust or `nix develop .#stable` for stable Rust.

## Contributing

See the [contributing guidelines](CONTRIBUTING.md). Submit changes to
[BlightFugue](https://github.com/kruton/BlightFugue) on the `dev` branch.

BlightFugue retains Blightmud's [GPL license](LICENSE).
