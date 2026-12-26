//! Reads the machine's state from /proc, /sys and NVML.
//!
//! Everything that is missing on a machine becomes `None` or an empty list, never a made-up value.

use std::{
    collections::{HashMap, HashSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Instant,
};

use nvml_wrapper::{
    Nvml,
    enum_wrappers::device::{Clock, TemperatureSensor},
};

#[derive(Clone, Default)]
pub struct Snapshot {
    pub host: Host,
    pub cpu: Cpu,
    pub gpu: Option<Gpu>,
    pub mem: Mem,
    /// Established TCP connections.
    pub connections: usize,
    pub interfaces: Vec<Interface>,
    pub storage: Storage,
    pub processes: Vec<Process>,
}

#[derive(Clone, Default)]
pub struct Host {
    pub name: String,
    pub board: String,
    pub kernel: String,
    pub uptime: u64,
    /// The motherboard's own sensor.
    pub temp: Option<f64>,
}

#[derive(Clone, Default)]
pub struct Cpu {
    pub model: String,
    pub cores: usize,
    pub l3_bytes: u64,
    /// Percent, all threads together.
    pub load: f64,
    pub threads: Vec<Thread>,
    pub temp: Option<f64>,
    pub load_avg: [f64; 3],
}

#[derive(Clone, Default)]
pub struct Thread {
    pub load: f64,
    pub mhz: Option<f64>,
}

#[derive(Clone, Default)]
pub struct Gpu {
    pub model: String,
    pub driver: String,
    pub load: Option<f64>,
    pub temp: Option<f64>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub watts: Option<f64>,
    pub fan: Option<u32>,
    pub mhz: Option<u32>,
}

#[derive(Clone, Default)]
pub struct Mem {
    pub total: u64,
    pub available: u64,
    pub cached: u64,
    pub swap_total: u64,
    pub swap_free: u64,
    /// The warmest module. Many have no sensor.
    pub temp: Option<f64>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    #[default]
    Wired,
    Wireless,
    Virtual,
}

#[derive(Clone, Default)]
pub struct Interface {
    pub name: String,
    pub kind: Kind,
    pub up: bool,
    /// 0 for the default route in use, 1 and up for those in reserve.
    pub route: Option<usize>,
    pub mbit: Option<u64>,
    pub rx: f64,
    pub tx: f64,
    pub rx_total: u64,
    pub tx_total: u64,
}

impl Interface {
    /// Connected ones first, and among them those that lead out.
    fn order(&self) -> (bool, usize, Kind, &str) {
        let route = self.route.unwrap_or(usize::MAX);
        (!self.up, route, self.kind, &self.name)
    }
}

#[derive(Clone, Default)]
pub struct Storage {
    pub model: String,
    pub size: u64,
    pub temp: Option<f64>,
    pub read: f64,
    pub write: f64,
    pub filesystems: Vec<Filesystem>,
    /// All drives, by name.
    pub drives: Vec<Drive>,
}

/// A physical drive, whether it is in use or not.
#[derive(Clone, Default)]
pub struct Drive {
    pub name: String,
    pub temp: Option<f64>,
}

#[derive(Clone, Default)]
pub struct Filesystem {
    pub mount: String,
    pub used: u64,
    /// Used plus available to ordinary users, the same basis as `df`.
    pub total: u64,
}

#[derive(Clone, Default)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    pub user: String,
    /// Percent of the whole processor, the same scale as `Cpu::load`.
    pub load: f64,
    /// Resident memory in bytes, including what is shared with other processes.
    pub mem: u64,
    /// Seconds since the process started.
    pub age: f64,
}

/// More than any chip of the `nct6775` driver has.
const MAX_BOARD_INPUTS: usize = 32;

/// One line of /proc/PID/stat. Times are in clock ticks.
#[derive(Debug, PartialEq)]
struct ProcStat {
    name: String,
    cpu: u64,
    started: u64,
    pages: u64,
}

/// Counters from the previous reading. Rates are the difference divided by the time passed.
struct Counters {
    at: Instant,
    cpu: Vec<CpuTimes>,
    net: HashMap<String, (u64, u64)>,
    disk: (u64, u64),
    /// Processor time per process. The start time tells a reused process number apart.
    processes: HashMap<(u32, u64), u64>,
}

#[derive(Clone, Copy, Default)]
struct CpuTimes {
    total: u64,
    idle: u64,
}

pub struct Collector {
    nvml: Option<Nvml>,
    host: Host,
    cpu: Cpu,
    cpu_temp: Option<PathBuf>,
    board_temp: Option<PathBuf>,
    mem_temps: Vec<PathBuf>,
    disk: Option<Disk>,
    /// Name and sensor of every drive.
    drives: Vec<(String, Option<PathBuf>)>,
    users: HashMap<u32, String>,
    last: Counters,
}

struct Disk {
    name: String,
    model: String,
    size: u64,
    temp: Option<PathBuf>,
}

impl Snapshot {
    /// The interface of the default route in use.
    pub fn net(&self) -> Option<&Interface> {
        self.interfaces.iter().find(|i| i.route == Some(0))
    }
}

impl Collector {
    pub fn new() -> Self {
        let cpuinfo = read("/proc/cpuinfo");
        let disk = find_disk();
        Self {
            nvml: Nvml::builder()
                .lib_path("libnvidia-ml.so.1".as_ref())
                .init()
                .ok(),
            host: Host {
                name: read("/proc/sys/kernel/hostname"),
                board: read("/sys/class/dmi/id/board_name"),
                kernel: read("/proc/sys/kernel/osrelease"),
                uptime: 0,
                temp: None,
            },
            cpu: Cpu {
                model: cpu_model(&cpuinfo),
                cores: cpu_cores(&cpuinfo),
                l3_bytes: l3_bytes(),
                ..Cpu::default()
            },
            cpu_temp: hwmon_temps(&["k10temp", "coretemp", "zenpower"])
                .into_iter()
                .next(),
            board_temp: board_temp(Path::new("/sys/class/hwmon")),
            mem_temps: hwmon_temps(&["jc42", "spd5118"]),
            last: Counters {
                at: Instant::now(),
                cpu: cpu_times(&read("/proc/stat")),
                net: net_counters(),
                disk: disk_counters(&read("/proc/diskstats"), disk.as_ref()),
                processes: process_times(&read_processes()),
            },
            users: parse_users(&read("/etc/passwd")),
            disk,
            drives: find_drives(Path::new("/sys/block")),
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        let processes = read_processes();
        let now = Counters {
            at: Instant::now(),
            cpu: cpu_times(&read("/proc/stat")),
            net: net_counters(),
            disk: disk_counters(&read("/proc/diskstats"), self.disk.as_ref()),
            processes: process_times(&processes),
        };
        let secs = (now.at - self.last.at).as_secs_f64().max(0.001);
        let snapshot = Snapshot {
            host: Host {
                uptime: first_numbers(&read("/proc/uptime"))
                    .first()
                    .map_or(0, |s| *s as u64),
                temp: self
                    .board_temp
                    .as_ref()
                    .and_then(number)
                    .and_then(board_degrees),
                ..self.host.clone()
            },
            cpu: self.cpu(&now),
            gpu: self.gpu(),
            mem: Mem {
                temp: self
                    .mem_temps
                    .iter()
                    .filter_map(number)
                    .map(|t| t / 1000.0)
                    .max_by(f64::total_cmp),
                ..parse_mem(&read("/proc/meminfo"))
            },
            connections: established(&read("/proc/net/tcp")) + established(&read("/proc/net/tcp6")),
            interfaces: self.interfaces(&now, secs),
            storage: self.storage(&now, secs),
            processes: self.processes(processes, &now),
        };
        self.last = now;
        snapshot
    }

    fn cpu(&self, now: &Counters) -> Cpu {
        let mut loads = now
            .cpu
            .iter()
            .enumerate()
            .map(|(i, t)| load(self.last.cpu.get(i), t));
        let total = loads.next().unwrap_or(0.0);
        let avg = first_numbers(&read("/proc/loadavg"));
        Cpu {
            load: total,
            threads: loads
                .enumerate()
                .map(|(i, load)| Thread {
                    load,
                    mhz: number(format!(
                        "/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq"
                    ))
                    .map(|khz| khz / 1000.0),
                })
                .collect(),
            temp: self.cpu_temp.as_ref().and_then(number).map(|t| t / 1000.0),
            load_avg: std::array::from_fn(|i| avg.get(i).copied().unwrap_or(0.0)),
            ..self.cpu.clone()
        }
    }

    fn processes(&self, list: Vec<(u32, u32, ProcStat)>, now: &Counters) -> Vec<Process> {
        let total = |c: &Counters| c.cpu.first().map_or(0, |t| t.total);
        let elapsed = total(now).saturating_sub(total(&self.last)).max(1) as f64;
        let uptime = first_numbers(&read("/proc/uptime"))
            .first()
            .copied()
            .unwrap_or(0.0);
        let ticks = rustix::param::clock_ticks_per_second() as f64;
        list.into_iter()
            .map(|(pid, uid, stat)| {
                // A process not seen before has used all its time since the last reading.
                let before = self.last.processes.get(&(pid, stat.started)).unwrap_or(&0);
                Process {
                    pid,
                    load: stat.cpu.saturating_sub(*before) as f64 / elapsed * 100.0,
                    mem: stat.pages * rustix::param::page_size() as u64,
                    age: (uptime - stat.started as f64 / ticks).max(0.0),
                    user: self
                        .users
                        .get(&uid)
                        .cloned()
                        .unwrap_or_else(|| uid.to_string()),
                    name: stat.name,
                }
            })
            .collect()
    }

    fn gpu(&self) -> Option<Gpu> {
        let nvml = self.nvml.as_ref()?;
        let gpu = nvml.device_by_index(0).ok()?;
        let mem = gpu.memory_info().ok();
        Some(Gpu {
            model: gpu.name().unwrap_or_default(),
            driver: nvml.sys_driver_version().unwrap_or_default(),
            load: gpu.utilization_rates().ok().map(|u| f64::from(u.gpu)),
            temp: gpu.temperature(TemperatureSensor::Gpu).ok().map(f64::from),
            mem_used: mem.as_ref().map_or(0, |m| m.used),
            mem_total: mem.as_ref().map_or(0, |m| m.total),
            watts: gpu.power_usage().ok().map(|mw| f64::from(mw) / 1000.0),
            fan: gpu.fan_speed(0).ok(),
            mhz: gpu.clock_info(Clock::Graphics).ok(),
        })
    }

    fn interfaces(&self, now: &Counters, secs: f64) -> Vec<Interface> {
        let default = default_interfaces(&read("/proc/net/route"));
        let mut list: Vec<Interface> = now
            .net
            .iter()
            .map(|(name, &(rx_total, tx_total))| {
                let dir = Path::new("/sys/class/net").join(name);
                // An interface that just appeared has no rate yet.
                let last = self.last.net.get(name).copied();
                let (rx, tx) = last.unwrap_or((rx_total, tx_total));
                Interface {
                    kind: if dir.join("wireless").exists() {
                        Kind::Wireless
                    } else if dir.join("device").exists() {
                        Kind::Wired
                    } else {
                        Kind::Virtual
                    },
                    up: is_up(&read(dir.join("operstate")), &read(dir.join("carrier"))),
                    route: default.iter().position(|d| d == name),
                    mbit: number(dir.join("speed"))
                        .filter(|s| *s > 0.0)
                        .map(|s| s as u64),
                    rx: rx_total.saturating_sub(rx) as f64 / secs,
                    tx: tx_total.saturating_sub(tx) as f64 / secs,
                    rx_total,
                    tx_total,
                    name: name.clone(),
                }
            })
            .collect();
        list.sort_by(|a, b| a.order().cmp(&b.order()));
        list
    }

    fn storage(&self, now: &Counters, secs: f64) -> Storage {
        let filesystems = local_mounts(&read("/proc/self/mounts"))
            .into_iter()
            .filter_map(|mount| {
                let s = rustix::fs::statvfs(&mount).ok()?;
                let used = (s.f_blocks - s.f_bfree) * s.f_frsize;
                Some(Filesystem {
                    mount,
                    used,
                    total: used + s.f_bavail * s.f_frsize,
                })
            })
            .collect();
        let rate = |now: u64, last: u64| now.saturating_sub(last) as f64 / secs;
        let disk = self.disk.as_ref();
        Storage {
            model: disk.map(|d| d.model.clone()).unwrap_or_default(),
            size: disk.map_or(0, |d| d.size),
            temp: disk
                .and_then(|d| d.temp.as_ref())
                .and_then(number)
                .map(|t| t / 1000.0),
            read: rate(now.disk.0, self.last.disk.0),
            write: rate(now.disk.1, self.last.disk.1),
            filesystems,
            drives: self
                .drives
                .iter()
                .map(|(name, sensor)| Drive {
                    name: name.clone(),
                    temp: sensor.as_ref().and_then(number).map(|t| t / 1000.0),
                })
                .collect(),
        }
    }
}

/// The file's trimmed content, or an empty string.
fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

fn number(path: impl AsRef<Path>) -> Option<f64> {
    read(path).parse().ok()
}

fn first_numbers(text: &str) -> Vec<f64> {
    text.split_whitespace()
        .map_while(|w| w.parse().ok())
        .collect()
}

fn cpuinfo_field<'a>(info: &'a str, key: &str) -> Option<&'a str> {
    info.lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim())
}

/// "AMD Ryzen 7 3700X 8-Core Processor" becomes "AMD Ryzen 7 3700X".
fn cpu_model(info: &str) -> String {
    let name = cpuinfo_field(info, "model name").unwrap_or("UNKNOWN");
    let name = name.split(" @ ").next().unwrap_or(name);
    name.split_whitespace()
        .take_while(|w| !w.ends_with("-Core"))
        .filter(|w| !matches!(*w, "CPU" | "Processor"))
        .collect::<Vec<_>>()
        .join(" ")
        .replace("(R)", "")
        .replace("(TM)", "")
}

fn cpu_cores(info: &str) -> usize {
    cpuinfo_field(info, "cpu cores")
        .and_then(|c| c.parse().ok())
        .unwrap_or(0)
}

/// Sum of all L3 caches. A Ryzen has one per core complex, each shared by several threads.
fn l3_bytes() -> u64 {
    let Ok(cpus) = fs::read_dir("/sys/devices/system/cpu") else {
        return 0;
    };
    let mut seen = HashSet::new();
    let mut sum = 0;
    for cpu in cpus.flatten() {
        let cache = cpu.path().join("cache/index3");
        let shared = read(cache.join("shared_cpu_list"));
        if !shared.is_empty() && seen.insert(shared) {
            let size = read(cache.join("size"));
            sum += size.trim_end_matches('K').parse::<u64>().unwrap_or(0) * 1024;
        }
    }
    sum
}

/// First line is the whole processor, then one per thread.
fn cpu_times(stat: &str) -> Vec<CpuTimes> {
    stat.lines()
        .take_while(|l| l.starts_with("cpu"))
        .map(|l| {
            // user nice system idle iowait irq softirq steal; guest time is already part of user.
            let v: Vec<u64> = l
                .split_whitespace()
                .skip(1)
                .take(8)
                .filter_map(|n| n.parse().ok())
                .collect();
            CpuTimes {
                total: v.iter().sum(),
                idle: v.iter().skip(3).take(2).sum(),
            }
        })
        .collect()
}

fn load(last: Option<&CpuTimes>, now: &CpuTimes) -> f64 {
    let Some(last) = last else { return 0.0 };
    let total = now.total.saturating_sub(last.total);
    let idle = now.idle.saturating_sub(last.idle);
    if total == 0 {
        return 0.0;
    }
    (total.saturating_sub(idle)) as f64 / total as f64 * 100.0
}

/// Number, owner and state of every process. Those that end meanwhile are skipped.
fn read_processes() -> Vec<(u32, u32, ProcStat)> {
    let Ok(dir) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| {
            let pid = e.file_name().to_str()?.parse().ok()?;
            let uid = e.metadata().ok()?.uid();
            // Names need not be valid UTF-8.
            let stat = fs::read(e.path().join("stat")).ok()?;
            let mut stat = parse_proc_stat(&String::from_utf8_lossy(&stat))?;
            // The kernel cuts names at 15 bytes, the command line may have the rest.
            if stat.name.len() == 15 {
                let line = fs::read(e.path().join("cmdline")).unwrap_or_default();
                if let Some(name) = full_name(&stat.name, &String::from_utf8_lossy(&line)) {
                    stat.name = name;
                }
            }
            Some((pid, uid, stat))
        })
        .collect()
}

fn process_times(list: &[(u32, u32, ProcStat)]) -> HashMap<(u32, u64), u64> {
    list.iter()
        .map(|(pid, _, s)| ((*pid, s.started), s.cpu))
        .collect()
}

fn parse_proc_stat(stat: &str) -> Option<ProcStat> {
    // The name is in parentheses and may itself contain spaces and parentheses.
    let (head, tail) = stat.rsplit_once(')')?;
    let (_, name) = head.split_once('(')?;
    // Counted from the state, which is field 3 in proc(5).
    let fields: Vec<&str> = tail.split_whitespace().collect();
    let field = |n: usize| fields.get(n - 3)?.parse::<u64>().ok();
    Some(ProcStat {
        name: name.to_owned(),
        cpu: field(14)? + field(15)?,
        started: field(22)?,
        pages: field(24)?,
    })
}

/// The program's name from its command line, if that is a longer form of `short`.
fn full_name(short: &str, cmdline: &str) -> Option<String> {
    let program = cmdline.split(['\0', ' ']).next()?;
    let name = program.rsplit('/').next()?;
    name.starts_with(short).then(|| name.to_owned())
}

fn parse_users(passwd: &str) -> HashMap<u32, String> {
    passwd
        .lines()
        .filter_map(|l| {
            let mut f = l.split(':');
            let name = f.next()?;
            Some((f.nth(1)?.parse().ok()?, name.to_owned()))
        })
        .collect()
}

/// The first temperature of each sensor chip with one of the given names.
fn hwmon_temps(names: &[&str]) -> Vec<PathBuf> {
    fs::read_dir("/sys/class/hwmon")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| names.contains(&read(e.path().join("name")).as_str()))
        .map(|e| e.path().join("temp1_input"))
        .filter(|temp| temp.exists())
        .collect()
}

/// The input that the chips of the `nct6775` driver call SYSTIN, the system temperature.
/// The other inputs are often not connected to anything.
fn board_temp(class: &Path) -> Option<PathBuf> {
    fs::read_dir(class)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|chip| read(chip.join("name")).starts_with("nct6"))
        .flat_map(|chip| (1..=MAX_BOARD_INPUTS).map(move |i| (chip.clone(), i)))
        .find(|(chip, i)| read(chip.join(format!("temp{i}_label"))) == "SYSTIN")
        .map(|(chip, i)| chip.join(format!("temp{i}_input")))
}

/// From thousandths of a degree. An input without a sensor reads as an extreme value.
fn board_degrees(value: f64) -> Option<f64> {
    let degrees = value / 1000.0;
    (degrees > 0.0 && degrees < 120.0).then_some(degrees)
}

fn parse_mem(info: &str) -> Mem {
    let get = |key: &str| {
        cpuinfo_field(info, key)
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };
    Mem {
        total: get("MemTotal"),
        available: get("MemAvailable"),
        cached: get("Cached") + get("Buffers"),
        swap_total: get("SwapTotal"),
        swap_free: get("SwapFree"),
        temp: None,
    }
}

/// The interfaces with a default route, the one in use (lowest metric) first.
fn default_interfaces(route: &str) -> Vec<String> {
    let mut found: Vec<(u32, String)> = route
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.get(1) == Some(&"00000000") && f.get(7) == Some(&"00000000"))
                .then(|| Some((f.get(6)?.parse::<u32>().ok()?, f[0].to_owned())))?
        })
        .collect();
    found.sort();
    let mut seen = HashSet::new();
    found.retain(|(_, name)| seen.insert(name.clone()));
    found.into_iter().map(|(_, name)| name).collect()
}

/// Received and sent bytes per interface, without loopback. The container ends of virtual
/// cables (veth) are left out as well, their traffic is already part of their bridge.
fn net_counters() -> HashMap<String, (u64, u64)> {
    let entries = fs::read_dir("/sys/class/net")
        .into_iter()
        .flatten()
        .flatten();
    entries
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if name == "lo" || name.starts_with("veth") {
                return None;
            }
            let get = |file| read(e.path().join("statistics").join(file)).parse().ok();
            Some((name, (get("rx_bytes")?, get("tx_bytes")?)))
        })
        .collect()
}

/// Tunnels do not report a state, only whether they are connected.
fn is_up(operstate: &str, carrier: &str) -> bool {
    operstate == "up" || (operstate == "unknown" && carrier == "1")
}

fn established(tcp: &str) -> usize {
    tcp.lines()
        .skip(1)
        .filter(|l| l.split_whitespace().nth(3) == Some("01"))
        .count()
}

/// The drive that holds `/`, or the first physical one if that is not known.
fn find_disk() -> Option<Disk> {
    let name = root_device(&read("/proc/mounts"))
        .and_then(|device| drive_of(Path::new("/sys/class/block"), &device))
        .or_else(first_drive)?;
    let dir = Path::new("/sys/block").join(&name);
    let temp = drive_temp(&dir);
    Some(Disk {
        model: read(dir.join("device/model")),
        size: number(dir.join("size")).unwrap_or(0.0) as u64 * 512,
        temp,
        name,
    })
}

/// Every fixed drive in /sys/block. Those without a `device` are volumes, not hardware.
fn find_drives(block: &Path) -> Vec<(String, Option<PathBuf>)> {
    let mut drives: Vec<_> = fs::read_dir(block)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|dir| dir.join("device").exists() && read(dir.join("removable")) != "1")
        .filter_map(|dir| Some((dir.file_name()?.to_str()?.to_owned(), drive_temp(&dir))))
        .collect();
    drives.sort();
    drives
}

/// NVMe drives have `device/hwmon0`, SATA drives with `drivetemp` have `device/hwmon/hwmon0`.
fn drive_temp(drive: &Path) -> Option<PathBuf> {
    let device = drive.join("device");
    [device.join("hwmon"), device]
        .iter()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten())
        .filter(|e| e.file_name().to_string_lossy().starts_with("hwmon"))
        .map(|e| e.path().join("temp1_input"))
        .find(|p| p.exists())
}

/// The kernel's name of the device mounted on `/`, such as `sda2` or `dm-0`.
fn root_device(mounts: &str) -> Option<String> {
    let device = mounts.lines().rev().find_map(|l| {
        let mut f = l.split_whitespace();
        let (device, mount) = (f.next()?, f.next()?);
        (mount == "/" && device.starts_with("/dev/")).then_some(device)
    })?;
    // Encrypted and logical volumes are links in /dev/mapper.
    let path = fs::canonicalize(device).unwrap_or_else(|_| device.into());
    Some(path.file_name()?.to_str()?.to_owned())
}

/// The physical drive below a partition, or below an encrypted or logical volume.
/// A volume on several drives gives the first of them.
fn drive_of(class: &Path, device: &str) -> Option<String> {
    let dir = fs::canonicalize(class.join(device)).ok()?;
    if dir.join("partition").exists() {
        return drive_of(class, dir.parent()?.file_name()?.to_str()?);
    }
    if dir.join("device").exists() {
        return Some(device.to_owned());
    }
    let mut below: Vec<String> = fs::read_dir(dir.join("slaves"))
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    below.sort();
    drive_of(class, below.first()?)
}

/// Drives without a device entry are virtual (loop, zram, dm).
fn first_drive() -> Option<String> {
    let mut names: Vec<String> = fs::read_dir("/sys/block")
        .ok()?
        .flatten()
        .filter(|e| e.path().join("device").exists() && read(e.path().join("removable")) != "1")
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names.into_iter().next()
}

/// Bytes read and written. The kernel always counts sectors of 512 bytes.
fn disk_counters(stats: &str, disk: Option<&Disk>) -> (u64, u64) {
    let Some(disk) = disk else { return (0, 0) };
    stats
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .find(|f| f.get(2) == Some(&disk.name.as_str()))
        .map_or((0, 0), |f| {
            let sectors = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            (sectors(5) * 512, sectors(9) * 512)
        })
}

/// Mount points backed by a local block device, one per device.
/// Network mounts are left out: asking an unreachable server for its size can hang.
fn local_mounts(mounts: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    mounts
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (device, mount, kind) = (f.next()?, f.next()?, f.next()?);
            (device.starts_with("/dev/")
                && !kind.starts_with("fuse")
                && !device.starts_with("/dev/loop")
                && seen.insert(device))
            .then(|| mount.replace("\\040", " "))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_names_are_shortened() {
        let amd = "model name\t: AMD Ryzen 7 3700X 8-Core Processor\ncpu cores\t: 8";
        assert_eq!(cpu_model(amd), "AMD Ryzen 7 3700X");
        assert_eq!(cpu_cores(amd), 8);
        let intel = "model name : Intel(R) Core(TM) i7-8550U CPU @ 1.80GHz";
        assert_eq!(cpu_model(intel), "Intel Core i7-8550U");
    }

    #[test]
    fn load_is_the_busy_share_of_the_interval() {
        let a = cpu_times("cpu 100 0 100 700 100 0 0 0 50 0\nintr 1");
        let b = cpu_times("cpu 150 0 125 750 125 0 0 0 90 0\nintr 1");
        assert_eq!(a.len(), 1);
        assert_eq!(load(a.first(), &b[0]), 50.0);
        assert_eq!(load(Some(&b[0]), &b[0]), 0.0);
    }

    #[test]
    fn lowest_metric_wins_the_default_route() {
        let route = "Iface Destination Gateway Flags RefCnt Use Metric Mask MTU Window IRTT\n\
            wlan0 00000000 0156A8C0 0003 0 0 600 00000000 0 0 0\n\
            eth0 00000000 0109000A 0003 0 0 100 00000000 0 0 0\n\
            eth0 0009000A 00000000 0001 0 0 100 00FFFFFF 0 0 0";
        assert_eq!(default_interfaces(route), ["eth0", "wlan0"]);
        assert!(default_interfaces("").is_empty());
    }

    #[test]
    fn interfaces_are_ordered_by_use() {
        let make = |name: &str, up, route, kind| Interface {
            name: name.into(),
            up,
            route,
            kind,
            ..Interface::default()
        };
        let mut list = [
            make("docker0", true, None, Kind::Virtual),
            make("eth2", false, None, Kind::Wired),
            make("lte", true, Some(1), Kind::Wired),
            make("lan", true, None, Kind::Wired),
            make("wan", true, Some(0), Kind::Wired),
        ];
        list.sort_by(|a, b| a.order().cmp(&b.order()));
        let names = list.map(|i| i.name);
        assert_eq!(names, ["wan", "lte", "lan", "docker0", "eth2"]);
    }

    #[test]
    fn tunnels_without_a_state_count_as_up() {
        assert!(is_up("up", "1") && is_up("unknown", "1"));
        assert!(!is_up("down", "0") && !is_up("unknown", ""));
    }

    #[test]
    fn network_and_virtual_mounts_are_left_out() {
        let mounts = "/dev/nvme0n1p4 / ext4 rw 0 0\n\
            //10.0.0.2/Media /mnt/media cifs rw 0 0\n\
            tmpfs /tmp tmpfs rw 0 0\n\
            /dev/nvme0n1p4 /var/lib/docker ext4 rw 0 0\n\
            /dev/sda1 /mnt/My\\040Disk ext4 rw 0 0";
        assert_eq!(local_mounts(mounts), ["/", "/mnt/My Disk"]);
    }

    #[test]
    fn process_names_may_contain_anything() {
        let stat = "42 (a) b (c) S 1 2 3 4 5 6 7 8 9 10 100 20 0 0 20 0 7 0 5000 999 64 0";
        assert_eq!(
            parse_proc_stat(stat),
            Some(ProcStat {
                name: "a) b (c".into(),
                cpu: 120,
                started: 5000,
                pages: 64,
            })
        );
        assert_eq!(parse_proc_stat("42 (cut"), None);
    }

    #[test]
    fn cut_process_names_are_completed() {
        let line = "/usr/lib/xdg-desktop-portal-hyprland\0--verbose\0";
        assert_eq!(
            full_name("xdg-desktop-por", line).as_deref(),
            Some("xdg-desktop-portal-hyprland")
        );
        assert_eq!(
            full_name("Isolated Web Co", "/usr/lib/firefox/firefox\0"),
            None
        );
    }

    #[test]
    fn users_are_found_by_number() {
        let users = parse_users("root:x:0:0::/root:/bin/bash\nada:x:1000:1000::/home/ada:/bin/sh");
        assert_eq!(users[&1000], "ada");
    }

    #[test]
    fn the_root_device_is_read_from_the_mounts() {
        let mounts = "/dev/test1 /boot vfat rw 0 0\n/dev/test2 / ext4 rw 0 0\n\
            tmpfs /tmp tmpfs rw 0 0";
        assert_eq!(root_device(mounts).as_deref(), Some("test2"));
        assert_eq!(root_device("overlay / overlay rw 0 0"), None);
    }

    #[test]
    fn the_drive_below_a_volume_is_found() {
        let class = std::env::temp_dir().join(format!("retro-space-tui-{}", std::process::id()));
        for dir in [
            "mmcblk0/device",
            "sda/device",
            "sda/sda2",
            "dm-0/slaves/sda2",
        ] {
            fs::create_dir_all(class.join(dir)).unwrap();
        }
        fs::write(class.join("sda/sda2/partition"), "2").unwrap();
        std::os::unix::fs::symlink("sda/sda2", class.join("sda2")).unwrap();
        let found = ["sda", "sda2", "dm-0", "gone"].map(|d| drive_of(&class, d));
        fs::remove_dir_all(&class).unwrap();
        let sda = Some("sda".to_owned());
        assert_eq!(found, [sda.clone(), sda.clone(), sda, None]);
    }

    #[test]
    fn disk_sectors_become_bytes() {
        let disk = Disk {
            name: "sda".into(),
            model: String::new(),
            size: 0,
            temp: None,
        };
        let stats = "8 0 sda 10 0 2 0 5 0 4 0 0 0 0\n8 1 sda1 1 0 1 0 1 0 1 0 0 0 0";
        assert_eq!(disk_counters(stats, Some(&disk)), (1024, 2048));
    }

    #[test]
    fn the_board_sensor_is_found_by_its_label() {
        let class =
            std::env::temp_dir().join(format!("retro-space-tui-board-{}", std::process::id()));
        for (path, text) in [
            ("hwmon0/name", "k10temp"),
            ("hwmon0/temp1_label", "Tctl"),
            ("hwmon1/name", "nct6798"),
            ("hwmon1/temp1_label", "CPUTIN"),
            ("hwmon1/temp2_label", "SYSTIN"),
        ] {
            let path = class.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let found = board_temp(&class);
        fs::remove_dir_all(&class).unwrap();
        assert_eq!(found, Some(class.join("hwmon1/temp2_input")));
    }

    #[test]
    fn an_unconnected_board_sensor_is_missing() {
        assert_eq!(board_degrees(34_000.0), Some(34.0));
        assert_eq!(board_degrees(127_000.0), None);
        assert_eq!(board_degrees(-62_000.0), None);
    }

    #[test]
    fn all_fixed_drives_are_found_with_their_sensors() {
        let block =
            std::env::temp_dir().join(format!("retro-space-tui-drives-{}", std::process::id()));
        for (path, text) in [
            ("nvme0n1/device/hwmon0/temp1_input", "31850"),
            ("sda/device/hwmon/hwmon3/temp1_input", "28000"),
            ("sdb/device/model", "NO SENSOR"),
            ("sdc/device/model", "USB STICK"),
            ("sdc/removable", "1"),
            ("dm-0/size", "1"),
        ] {
            let path = block.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let drives = find_drives(&block);
        fs::remove_dir_all(&block).unwrap();
        let found: Vec<_> = drives
            .iter()
            .map(|(name, sensor)| (name.as_str(), sensor.is_some()))
            .collect();
        assert_eq!(found, [("nvme0n1", true), ("sda", true), ("sdb", false)]);
    }
}
