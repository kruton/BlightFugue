# Contributing to BlightFugue

BlightFugue is a fork of [Blightmud](https://github.com/Blightmud/Blightmud).
Use the `dev` branch as the base for pull requests. Send pull requests to
[this repository](https://github.com/kruton/BlightFugue).

## Worlds and sessions

One session owns a world manager. Each world keeps its connection,
scrollback and script context. See [the world guide](resources/help/worlds.md)
for the distinction between the foreground world and the world that
owns a callback.

### Committing
Before you commit please perform the following tasks:

- Considder if what you added is testable. If it is then write a test
- `cargo fmt`
- `cargo clippy`
- `cargo test`

### Naming and casing

#### Rust code:
- Functions: `snake_case`
- Structs: `UpperCamelCase`
- Constants: `SCREAMING_SNAKE_CASE`
- Modules: `snake_case`

#### Lua API code:
- Pseudoclasses: `UpperCamelCase`
- Methods: `snake_case`
- Functions: `snake_case`
- Modules: `snake_case`
- Constants: `SCREAMING_SNAKE_CASE`

### Debugging

Because BlightFugue is a rich terminal application it may not render well in your IDE's console, or run directly under `gdb` for traditional interactive debugging.

For more flexible debugging, run `blightfugue` with [`gdbserver`][gdbserver] and then connect to the running instance from a separate terminal using `gdb`, or from your IDE with proper configuration for remote debugging.

[gdbserver]: https://man7.org/linux/man-pages/man1/gdbserver.1.html

For example:
```bash
# Terminal A - BlightFugue
cargo build --features=tts && \
  gdbserver 127.0.0.1:2159 \
    ./target/debug/blightfugue -V
```

Running BlightFugue in verbose mode (`--verbose` or `-V`) writes a timestamped logfile at `./.run/data/logs/log.<YYYYMMDD>.<HH:MM:SS>.txt` (or, in a release build, at `$XDG_DATA_HOME/blightfugue/logs/`).

This command tails the output of the most recently created such logfile:

```bash
# Terminal B - BlightFugue debug log
tail -F "$(ls -t ./.run/data/logs/log.*.txt | head -n1)"
```

If you have several debug sessions running at once, target the specific file you want.

Then, in another terminal, run `gdb`:

```bash
# Terminal C - GDB
gdb ./target/debug/blightfugue
target remote 127.0.0.1:2159
continue
```

You're now free to return to Terminal A to use BlightFugue, observing debug logs in Terminal B and using Terminal C to set breakpoints, debug, etc.

Happy bug hunting!
