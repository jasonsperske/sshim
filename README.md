# SSHim — SSH Improved

A tiny inline picker for `ssh`. It reads the host aliases you already
keep in `~/.ssh/config`; running `sshim` shows a 10-line
keyboard-selectable list right where your prompt was — no full-screen
UI — and `Enter` hands the session straight to `ssh`.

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

There's nothing new to configure — `sshim` reads your existing
`~/.ssh/config` using the standard ssh format:

```
Host prod-web
    HostName web1.example.com
    User deploy

Host prod-db
    HostName 10.0.1.5

Host bastion
    HostName bastion.example.com
    User ubuntu
    Port 2222
```

- **alias** (`Host`) — what you see in the picker and the canonical id
  used for history. Multiple aliases on one `Host` line each become a
  separate entry.
- **address** (`HostName`) — shown next to the alias. Falls back to the
  alias itself when no `HostName` is given.
- **user** (`User`) — shown next to the address. Falls back to `$USER`
  (then `$LOGNAME`) for display only.

Selecting a host execs `ssh <alias>`, so the rest of that block's
options — `Port`, `IdentityFile`, `ProxyJump`, and so on — are applied
by `ssh` exactly as usual.

Wildcard and negated patterns (`Host *`, `Host *.internal`,
`Host !foo`) and `Match` blocks describe defaults rather than a single
connectable host, so they're skipped in the picker. Lines starting with
`#` and blank lines are ignored.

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
entries). Stale entries (aliases you've since removed from
`~/.ssh/config`) are filtered out automatically.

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
