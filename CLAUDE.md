# retro-space-tui

A system monitor for Linux in one Rust binary, drawn with ratatui to look like a 1970s
science fiction terminal. What the program does for its user (panels, keys, terminal sizes,
installation) is described in [README.md](README.md) and not repeated here.

## Commands

```sh
cargo test
cargo clippy --all-targets
cargo fmt --check
cargo run --release     # needs a real terminal, stop with q
```

All three checks should be clean before a commit.

## How it fits together

Threads collect and send `Message`s over one `mpsc` channel. The main loop in `main.rs`
hands them to `App::handle`, draws a frame from `&App` and waits for a key.

| Thread | Source | Sends | Every |
|---|---|---|---|
| `Collector` in `collect.rs` | `/proc`, `/sys`, NVML | `Sample(Snapshot)` | 1 s |
| `connections::watch` | `/proc/net/tcp*`, `ss` | `Connections` | 2 s |
| `journal::follow` | `journalctl --follow` | `OldWarning`, `Log`, `LogEnded` | as lines arrive |
| `journal::watch_services` | `systemctl` | `Failed` | 10 s |

- `app.rs`: all state between frames: history, alarms and their limits, focus, sorting, and
  the timing of everything that moves.
- `args.rs`: the command line, `--view` and `--color`.
- `ui/mod.rs`: `render`, header, footer, and the tests that draw whole screens.
- `ui/layout.rs`: which panels fit and where.
- `ui/panels.rs`: contents of each panel, and `compact` for small windows. The radar is in
  `ui/radar.rs`, the processor's traces and their marks in `ui/seismograph.rs`.
- `ui/widgets.rs`: drawing primitives. `ui/theme.rs`: all colors.

## Rules

- **Only real readings.** What a machine lacks is `None` or an empty list, and is shown as
  missing. Never a made-up or placeholder value.
- **Runs without root and sends nothing on the network.** That includes the radar, whose
  response times are the kernel's own.
- **Never block the main thread.** File reads, NVML and other programs belong in the
  collecting threads.
- **No size may panic.** Draw with the helpers in `widgets.rs`, which clip, and use
  `saturating_sub` for `u16` widths. Panels that do not fit are left out, not squeezed.
- **Motion obeys `b`.** Use `App::blink`, `flicker`, `sweep` and `typed`, which stand still
  when `app.blinking` is false. Do not read the clock for animation elsewhere.
- **Colors come from `theme.rs`**. Draw in the green scheme, `tint` then changes the finished
  screen to blue or amber. In green: green for normal, white for live values, yellow for
  caution, red for warning.
- Text on the screen is English in capitals, except names and log messages from the machine.
- Must work on machines unlike this one: no NVIDIA card, virtual machines, routers with many
  interfaces, no access to the journal.

## Adding things

A reading: field in `Snapshot`, a parser that takes `&str` so that it can be tested without
the machine, then the panel. For a graph also a series in `History`, filled in `App::update`.
For an alarm also a limit and a `check` in `alarms` in `app.rs`.

A panel: the compiler points out most places after a new variant in `Panel`, but not these:

- `Panel::ALL`, in the same order as the enum, since the number key is the position.
- The columns in `layout::arrange`, and the panel counts in the layout tests.
- `total` in `ui::render`. Graphics and Interfaces share a place, hence the `- 2`.
- A `no_size_panics_*` test in `ui/mod.rs`.
- `HELP` in `main.rs` and the tables in the README.
- The name in `Panel::name` must also be in `HELP`, which a test checks.
- `Panel::key`. Keys 1 to 9 are all taken, so a new panel needs a letter, as `T`. The letters
  in `on_key` in `main.rs` are matched first.

## Easy to get wrong

- Process load is the share of the whole processor, not of one thread as in `top`.
- `/proc/PID/stat` must be split at the last `)`, since names can contain parentheses.
- Rates are differences between two readings. Something that just appeared has rate 0.
- `connections::Tracker` looks up programs only when there is a new socket, because going
  through all open files is slow.
- The graph holds two samples per character cell (braille), one sample per second.

## Style

- Code, comments, README and commit messages are in plain English.
- Comments say why or give a unit, in full sentences. Constants get a name and a `///` line.
- Tests are named as statements, such as `a_steady_value_is_a_thin_line`, and sit at the end
  of the file they test.
- Commit subjects are imperative without a prefix: "Add panel with all network interfaces".
- Update the README in the same commit when keys, panels, limits or requirements change.
