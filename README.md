# SSHim — SSH Improved

A tiny inline picker for `ssh`. You keep a list of servers in
`~/.sshimrc`; running `sshim` shows a 10-line keyboard-selectable list
right where your prompt was — no full-screen UI — and `Enter` hands
the session straight to `ssh`.

The list opens with your most recently used servers on top. Start
typing to filter by name or address. Pick one, and `sshim` execs
`ssh user@address` so signals, the TTY, and your shell history all
behave exactly as if you'd typed the ssh command yourself.

## Why

`~/.ssh/config` is fine, but `ssh <tab>` doesn't rank by recency,
doesn't filter as you type, and doesn't show you the address next to
the alias. `sshim` is a 400 KB binary that does those three things and
nothing else.

## Install

Requires a Rust toolchain (1.70+).

```sh
make install                     # builds and installs to ~/.local/bin
make install PREFIX=/usr/local   # system-wide (needs sudo)
make uninstall
```

If `~/.local/bin` isn't on your `PATH`, the installer will tell you.

## Configure

Create `~/.sshimrc`. One server per line, whitespace-separated:

```
# <name>   <address>             [user]
prod-web   web1.example.com      deploy
prod-db    10.0.1.5
bastion    bastion.example.com   ubuntu
staging    staging.example.com
```

- **name** — what you see in the picker; the canonical id used for history.
- **address** — IP, DNS name, or an alias defined in `~/.ssh/config`.
- **user** — optional. Defaults to `$USER` (then `$LOGNAME`). If neither
  is set, no `user@` prefix is sent and `ssh` falls back to its own
  defaults.

Lines starting with `#` and blank lines are ignored.

## Use

```sh
sshim
```

| Key            | Action                          |
| -------------- | ------------------------------- |
| type           | filter by name or address       |
| ↑ / ↓          | move selection                  |
| Enter          | connect via `ssh`               |
| Backspace      | delete one filter character     |
| Ctrl-U         | clear filter                    |
| Esc / Ctrl-C   | cancel                          |

On selection, the picker UI clears, `Connecting to <name>...` prints
on a fresh line, and the process is replaced by `ssh user@address`.

History is kept in `~/.sshim_history` (most recent first, capped at 50
entries). Stale entries (servers you've since removed from
`~/.sshimrc`) are filtered out automatically.

## How it stays small

- One dependency: [`crossterm`](https://crates.io/crates/crossterm)
  for cross-platform raw-mode terminal handling. Everything else is
  the Rust standard library.
- Release profile uses `opt-level = "z"`, LTO, single codegen unit,
  symbol stripping, and `panic = "abort"`. Result: ~420 KB stripped.
- The picker draws inline with ANSI escapes (no alternate screen),
  so your scrollback isn't disturbed.
- `exec`s `ssh` instead of spawning it, so there's no extra process,
  no signal proxying, and no TTY juggling.

## Build matrix

| Target        | How                                                |
| ------------- | -------------------------------------------------- |
| Linux (host)  | `cargo build --release` on Linux                   |
| macOS (host)  | `cargo build --release` on macOS                   |
| Cross-compile | easiest path is GitHub Actions with a job per OS   |

The code is Unix-only (uses `std::os::unix::process::CommandExt::exec`).
Windows is not supported.

## License

MIT.
