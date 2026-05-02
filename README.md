# driveshell

[![CI](https://github.com/Hardrivetech/driveShell/actions/workflows/ci.yml/badge.svg)](https://github.com/Hardrivetech/driveShell/actions/workflows/ci.yml) [![Release](https://github.com/Hardrivetech/driveShell/actions/workflows/release.yml/badge.svg)](https://github.com/Hardrivetech/driveShell/actions/workflows/release.yml)

Minimal, fast, cross-platform customizable shell prototype written in Rust.

Build:

```bash
cargo build --release
```

Run:

```bash
cargo run --release
```

Configuration:

Place a `~/.driveshellrc` TOML file with optional `prompt` and `aliases`.

Quick start:

1. Initialize example config and plugins:

```bash
cargo run --release -- init
```

or inside the shell run:

```bash
init
```

2. Reload the configuration (shell also reloads plugins after `init`):

```
reload
```

Help:

- `help` shows built-in commands.
- `help --full <command>` attempts to show the OS manual for `<command>` (on Windows runs `help`, on Unix tries `man <command>` then `<command> --help`).

Plugins:

Plugins are simple executables placed in `~/.driveshell/plugins`. See `PLUGIN.md` for details.
