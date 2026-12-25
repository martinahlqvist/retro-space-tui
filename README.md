# retro-space-tui

Cool looking tui application for system monitoring

A system monitor for Linux that looks like a computer terminal in a 1970s science
fiction film. Everything on the screen is a real reading from the machine.

## Run

```sh
cargo run --release
```

Install to `~/.cargo/bin` with `cargo install --path .`

## Panels

| Key | Panel | Readings |
|---|---|---|
| `1` | Processor | load, temperature, load and clock per thread |
| `2` | Graphics processor | load, memory, temperature, power, fan (NVIDIA only) |
| `3` | Main memory | memory, swap, file cache |
| `4` | Network interface | traffic, link speed, open TCP connections |
| `5` | Internal storage | space on local file systems, reads, writes, temperature |
| `6` | Processes | name, user, memory and load per process |
| `7` | System log | the systemd journal since boot, and failed services |
| `8` | Connections | radar of the machines you have open TCP connections to |

A number key shows that panel in full. `0` or `Esc` goes back, `b` turns blinking
on or off and `q` quits.

`s` sorts the processes by load or by memory. Load is the share of the whole
processor, so the list adds up to the load in panel 1. `top` instead counts one
thread as 100 %. A process that just started has a blinking lamp.

`l` limits the log to warnings (`!`) and errors (`!!`). They are only marked, since
harmless errors are common. A failed service on the other hand sets the status to
`CAUTION`. Without membership in the group `systemd-journal`, `adm` or `wheel` you
only see your own messages.

On the radar the distance from the middle is the response time, with rings at 1, 10,
100 and 1000 ms. The direction has no meaning but is always the same for the same
address. Each machine keeps its letter while connected, and a new one blinks for ten
seconds. The program sends nothing: the kernel measures the response time itself, and
it is read with `ss` from iproute2. If that is not possible the machines are placed
outside the rings. That happens after a kernel upgrade, until the next restart.

The status at the bottom left is `NORMAL`, `CAUTION` or `WARNING`. The limits are
constants in `src/app.rs`.

## Terminal size

| Size | Shows |
|---|---|
| under 60×20 | gauges only, no frames |
| from 60 columns | one column of panels |
| from 100 columns | two columns |
| from 150 columns | three columns |

Panels that do not fit in height are left out and counted at the bottom of the
screen. They can still be opened with their number key.

Needs a terminal with 24-bit color and a font with braille characters. No root.
