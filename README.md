# retro-space-tui

Cool looking tui application for system monitoring

A system monitor for Linux that looks like a computer terminal in a 1970s science
fiction film. Everything on the screen is a real reading from the machine.

## Install

Runs on 64-bit Linux with systemd. Everything below also works over SSH.

### Build from source

You need a C linker and Rust 1.88 or later. Distributions often have an older Rust,
so [rustup](https://rustup.rs) is the safe choice.

On Debian and Ubuntu:

```sh
sudo apt install build-essential curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
```

On Arch Linux:

```sh
sudo pacman -S --needed base-devel rust
```

Then install the program. It ends up in `~/.cargo/bin`:

```sh
cargo install --locked --git https://github.com/martinahlqvist/retro-space-tui
~/.cargo/bin/retro-space-tui
```

Run the same `cargo install` command again to update.

### Copy to a server without Rust

Build on one machine and copy the finished program to the other. Both need the same
processor architecture, and the server needs a glibc that is not much older than the
one on the building machine (`ldd --version` shows it).

```sh
git clone https://github.com/martinahlqvist/retro-space-tui
cd retro-space-tui
cargo build --release --locked
scp target/release/retro-space-tui server:
ssh -t server ./retro-space-tui
```

A line about a missing *weak version* of `GLIBC` is harmless, Debian 12 prints one. If
the program does not start, build from source on the server instead.

### Optional

| For | You need |
|---|---|
| the whole system log | `sudo usermod -aG systemd-journal $USER`, then log in again |
| response times on the radar | `ss`, from the package `iproute2` |
| the graphics panel | an NVIDIA card with NVIDIA's own driver |

Without an NVIDIA card the graphics panel makes way for the panel with all interfaces.
Other readings that a machine does not have are shown as missing, for example the
temperature in most virtual machines.

The terminal you sit at needs 24-bit color and a font with braille characters. Nothing
needs root. If the colors look wrong in tmux, add this to `~/.tmux.conf`:

```
set -as terminal-features ",*:RGB"
```

### Uninstall

`cargo uninstall retro-space-tui`, or delete the copied file. The program saves no
files of its own.

### Run from a checkout

```sh
cargo run --release
cargo test
```

## Panels

| Key | Panel | Readings |
|---|---|---|
| `1` | Processor | load of each thread over time, total load, temperature |
| `2` | Graphics processor | load, memory, temperature, power, fan (NVIDIA only) |
| `3` | Main memory | memory, swap, file cache |
| `4` | Network interface | traffic, link speed, open TCP connections |
| `5` | Internal storage | space on local file systems; reads, writes and temperature of the drive that holds `/` |
| `6` | Processes | name, user, memory and load per process |
| `7` | System log | the systemd journal since boot, and failed services |
| `8` | Connections | radar of the machines you have open TCP connections to |
| `9` | All interfaces | state, link speed and traffic of every network interface |
| `t` | Temperatures | processor, graphics processor, motherboard, memory and drives |

The key shows that panel in full, without the line with clock and uptime at the top. `0`
or `Esc` goes back, `b` turns blinking and other motion on or off and `q` quits. `c`
changes color: green, blue or amber.

The panel and the color can also be chosen from the start, for example to have different
panels in different terminal windows:

```sh
retro-space-tui --view processor --color blue
retro-space-tui --view t --color amber
```

`--view` takes the key of the panel or its name, which `--help` lists.

The processor panel works like a seismograph. Each thread has a trace that moves to the
left, with one mark per second:

| Load | Mark |
|---|---|
| under 1 % | nothing |
| up to 20 % | `.` |
| up to 40 % | `-` |
| up to 60 % | `=` |
| up to 80 % | `I` |
| above 80 % | `▯` |

If the threads do not fit they are put in two columns, or neighbours are merged and show
the highest load among them, such as `C00-01`. In the smallest spaces there is one trace
for the whole processor. The panel in full also shows cores, cache, clock and load average.

The temperatures are below the processor panel if there is height to spare, and can
always be opened with `t`, which also shows bars from 0 to 100 °C. The bars are green up
to 50, yellow up to 70, orange up to 80 and then red. The alarms have limits of their
own. `VGA` is the graphics processor and `MB` the motherboard. All fixed drives are shown.
Drives that do not fit side by side share a box with the highest value. `--` means that
there is no sensor. `MB` needs the kernel module `nct6775` and a board with such a chip.
`RAM` is shown only if the memory modules have a sensor, which many lack. It needs the
kernel module `jc42` (DDR4) or `spd5118` (DDR5). SATA drives need `drivetemp`. Load the
modules before the program starts.

`s` sorts the processes by load or by memory. Load is the share of the whole
processor, so the list adds up to the load in panel 1. `top` instead counts one
thread as 100 %. A process that just started has a blinking lamp.

`l` limits the log to warnings (`!`) and errors (`!!`). They are only marked, since
harmless errors are common. New lines are typed out one at a time. If there are too
many to keep up with, or if motion is off, they are shown at once. A failed service on the other hand sets the status to
`CAUTION`. The audit log (`auditd`) is left out. Without access to the system journal you only
see your own messages, see [Optional](#optional).

On the radar the distance from the middle is the response time, with rings at 1, 10,
100 and 1000 ms. The direction has no meaning but is always the same for the same
address. Each machine keeps its letter while connected, and a new one blinks for ten
seconds. The program sends nothing: the kernel measures the response time itself, and
it is read with `ss` from iproute2. If that is not possible the machines are placed
outside the rings. That happens after a kernel upgrade, until the next restart.

Panel 9 takes the place of the graphics panel on machines without an NVIDIA card, such as
a router. On others it is opened with its key. `DEFAULT` is the interface that the
default route uses now and `RESERVE` one with a default route of higher metric.
Interfaces that containers use (`veth`) are counted in their bridge and not listed.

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
