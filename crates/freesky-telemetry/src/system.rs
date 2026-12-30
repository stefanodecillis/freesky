//! What the system says about FreeSky's own process and about those that work for it.
//!
//! FreeSky's own share is only half of what it costs. A loop in it once took half a processor, and half a
//! processor more in the window server, which then drew late and made the screen flicker.

use std::time::Duration;

use crate::value::{Attributes, Value};

/// What has been used since the process began, except for the memory.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Own {
    pub cpu: Duration,
    /// Bytes.
    pub memory: u64,
    /// How often it has woken the processor, or on Linux gone back to sleep, which is the same number.
    pub wakeups: u64,
    /// Joules, where the system counts them.
    pub energy: Option<f64>,
}

/// A part of the system that works for FreeSky, whatever its process is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Related {
    /// Draws the screen. On Wayland it also takes FreeSky's clicks and keys.
    WindowServer,
    AudioServer,
    /// Records the screen.
    ScreenCapture,
    /// Says what controls there are.
    Accessibility,
}

impl Related {
    pub const ALL: [Self; 4] = [Self::WindowServer, Self::AudioServer, Self::ScreenCapture, Self::Accessibility];

    pub fn name(self) -> &'static str {
        match self {
            Self::WindowServer => "window_server",
            Self::AudioServer => "audio_server",
            Self::ScreenCapture => "screen_capture",
            Self::Accessibility => "accessibility",
        }
    }

    /// By the name of the process, and by nothing else: every other process of the user is not our business,
    /// so it is not even counted.
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
    fn of(process: &str) -> Option<Self> {
        Some(match process {
            "WindowServer" => Self::WindowServer,
            "coreaudiod" => Self::AudioServer,
            "replayd" => Self::ScreenCapture,
            "universalaccessd" => Self::Accessibility,
            // Linux keeps fifteen characters of a name.
            "sway" | "Hyprland" | ".Hyprland-wrapp" | "gnome-shell" | "kwin_wayland" | "river" | "niri" | "labwc"
            | "wayfire" | "cosmic-comp" => Self::WindowServer,
            "pipewire" | "pipewire-pulse" | "wireplumber" | "pulseaudio" => Self::AudioServer,
            "xdg-desktop-por" => Self::ScreenCapture,
            "at-spi2-registr" | "at-spi-bus-laun" => Self::Accessibility,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Process {
    pub id: u32,
    pub is: Related,
    /// Since it began.
    pub cpu: Duration,
    /// Bytes.
    pub memory: u64,
}

/// Both may take some milliseconds.
pub(crate) trait System: Send + 'static {
    fn own(&mut self) -> Option<Own>;
    fn related(&mut self) -> Vec<Process>;
}

pub(crate) struct ThisComputer;

/// How much of a computer this is. Not exactly, or the few with 18 cores and 48 GB would stand out.
pub(crate) fn computer() -> Attributes {
    let mut about = vec![];
    if let Ok(cores) = std::thread::available_parallelism() {
        about.push(("computer_cores", Value::Count(about_as_many(cores.get() as u64, 64))));
    }
    if let Some(bytes) = memory() {
        let gigabytes = (bytes as f64 / (1u64 << 30) as f64).round() as u64;
        about.push(("computer_memory_gb", Value::Count(about_as_many(gigabytes, 128))));
    }
    #[cfg(target_os = "macos")]
    if let Some((generation, tier)) = macos::chip().as_deref().and_then(apple_chip) {
        about.push(("apple_chip", Value::Count(generation.into())));
        about.push(("apple_chip_tier", Value::Word(tier)));
    }
    about
}

/// The nearest power of two.
fn about_as_many(number: u64, most: u64) -> u64 {
    2u64.pow((number.max(1) as f64).log2().round() as u32).min(most)
}

/// "Apple M1 Pro". The number is read, so that the next generation is known on its first day.
#[cfg(any(target_os = "macos", test))]
fn apple_chip(name: &str) -> Option<(u8, &'static str)> {
    let mut words = name.strip_prefix("Apple M")?.split(' ');
    let generation = words.next()?.parse().ok()?;
    let tier = match words.next() {
        None => "base",
        Some("Pro") => "pro",
        Some("Max") => "max",
        Some("Ultra") => "ultra",
        Some(_) => "other",
    };
    Some((generation, tier))
}

#[cfg(target_os = "linux")]
use linux::memory;
#[cfg(target_os = "macos")]
use macos::memory;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn memory() -> Option<u64> {
    None
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;

    use super::*;

    /// Of what `/proc` counts in, whatever the kernel was built with.
    const TICKS: u64 = 100;

    /// Processor time and memory. The name before them may contain anything, also brackets and spaces.
    pub(super) fn times(stat: &str) -> Option<(Duration, u64)> {
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        let field = |n: usize| fields.get(n - 3)?.parse::<u64>().ok();
        let cpu = Duration::from_millis((field(14)? + field(15)?) * 1000 / TICKS);
        Some((cpu, field(24)? * rustix::param::page_size() as u64))
    }

    /// Of the computer, in bytes.
    pub(super) fn memory() -> Option<u64> {
        let all = fs::read_to_string("/proc/meminfo").ok()?;
        let kilobytes = all.lines().find_map(|line| line.strip_prefix("MemTotal:")?.trim().strip_suffix(" kB"))?;
        Some(kilobytes.parse::<u64>().ok()? * 1024)
    }

    /// Of one thread.
    fn wakeups(status: &str) -> u64 {
        let switches = |line: &str| line.strip_prefix("voluntary_ctxt_switches:")?.trim().parse::<u64>().ok();
        status.lines().find_map(switches).unwrap_or(0)
    }

    impl System for ThisComputer {
        fn own(&mut self) -> Option<Own> {
            let (cpu, memory) = times(&fs::read_to_string("/proc/self/stat").ok()?)?;
            let threads = fs::read_dir("/proc/self/task").ok()?.flatten();
            let statuses = threads.filter_map(|thread| fs::read_to_string(thread.path().join("status")).ok());
            Some(Own { cpu, memory, wakeups: statuses.map(|status| wakeups(&status)).sum(), energy: None })
        }

        fn related(&mut self) -> Vec<Process> {
            let Ok(all) = fs::read_dir("/proc") else { return vec![] };
            let known = |entry: fs::DirEntry| {
                let id = entry.file_name().to_str()?.parse().ok()?;
                let is = Related::of(fs::read_to_string(entry.path().join("comm")).ok()?.trim_end())?;
                let (cpu, memory) = times(&fs::read_to_string(entry.path().join("stat")).ok()?)?;
                Some(Process { id, is, cpu, memory })
            };
            all.flatten().filter_map(known).collect()
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        ffi::CStr,
        mem::{MaybeUninit, offset_of},
        process::Command,
        ptr,
    };

    use super::*;

    /// `RUSAGE_INFO_V6` and its struct, since macOS 13. `libc` knows them up to the fourth, with which it begins.
    const VERSION: libc::c_int = 6;
    #[repr(C)]
    struct Usage {
        v4: libc::rusage_info_v4,
        _flags_and_fast_cores: [u64; 5],
        /// Nanojoules. The `ri_billed_energy` before it is only what others have used for this process.
        energy: u64,
        _rest: [u64; 15],
    }
    const _: () = assert!(size_of::<Usage>() == 464 && offset_of!(Usage, energy) == 336);

    fn sysctl(name: &CStr, room: &mut [u8]) -> Option<usize> {
        let mut length = room.len();
        // SAFETY: it writes at most `length` bytes into the room, and then says how many it has written.
        let result =
            unsafe { libc::sysctlbyname(name.as_ptr(), room.as_mut_ptr().cast(), &mut length, ptr::null_mut(), 0) };
        (result == 0).then_some(length)
    }

    /// Of the computer, in bytes.
    pub(super) fn memory() -> Option<u64> {
        let mut bytes = [0; 8];
        (sysctl(c"hw.memsize", &mut bytes)? == bytes.len()).then(|| u64::from_ne_bytes(bytes))
    }

    pub(super) fn chip() -> Option<String> {
        let mut name = [0; 128];
        sysctl(c"machdep.cpu.brand_string", &mut name)?;
        Some(CStr::from_bytes_until_nul(&name).ok()?.to_str().ok()?.to_string())
    }

    fn time(time: libc::timeval) -> Duration {
        Duration::new(time.tv_sec.max(0) as u64, time.tv_usec.max(0) as u32 * 1000)
    }

    impl System for ThisComputer {
        fn own(&mut self) -> Option<Own> {
            let mut used = MaybeUninit::<libc::rusage>::zeroed();
            // SAFETY: it is given room for one `rusage`, which it fills.
            let used = unsafe {
                if libc::getrusage(libc::RUSAGE_SELF, used.as_mut_ptr()) != 0 {
                    return None;
                }
                used.assume_init()
            };
            let mut info = MaybeUninit::<Usage>::zeroed();
            // SAFETY: the version says which struct it is given room for. All of its fields may be zero.
            let info = unsafe {
                let id = libc::getpid();
                if libc::proc_pid_rusage(id, VERSION, info.as_mut_ptr().cast()) != 0 {
                    return None;
                }
                info.assume_init()
            };
            // The times in there are in another unit on Apple's processors, so they come from `getrusage`.
            Some(Own {
                cpu: time(used.ru_utime) + time(used.ru_stime),
                memory: info.v4.ri_phys_footprint,
                // `ri_pkg_idle_wkups` are those of them that woke the whole processor.
                wakeups: info.v4.ri_interrupt_wkups,
                energy: (info.energy > 0).then(|| info.energy as f64 / 1e9),
            })
        }

        /// `ps` may ask about the processes of the system, FreeSky itself may not.
        fn related(&mut self) -> Vec<Process> {
            let listed = Command::new("/bin/ps").args(["-Aceo", "pid=,time=,rss=,comm="]).env("LC_ALL", "C").output();
            let Ok(listed) = listed else { return vec![] };
            String::from_utf8_lossy(&listed.stdout).lines().filter_map(line_of_ps).collect()
        }
    }
}

/// `  391 142:07.31 98304 WindowServer`
#[cfg(any(target_os = "macos", test))]
fn line_of_ps(line: &str) -> Option<Process> {
    let mut fields = line.split_whitespace();
    let (id, time, kilobytes) = (fields.next()?, fields.next()?, fields.next()?);
    let is = Related::of(&fields.collect::<Vec<_>>().join(" "))?;
    let mut seconds = 0.0;
    for part in time.split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    let cpu = Duration::try_from_secs_f64(seconds).ok()?;
    Some(Process { id: id.parse().ok()?, is, cpu, memory: kilobytes.parse::<u64>().ok()? * 1024 })
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl System for ThisComputer {
    fn own(&mut self) -> Option<Own> {
        None
    }

    fn related(&mut self) -> Vec<Process> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_ps_is_understood_and_other_programs_are_passed_over() {
        let server = line_of_ps("  391 142:07.31  98304 WindowServer").unwrap();
        assert_eq!((server.id, server.is, server.memory), (391, Related::WindowServer, 98304 * 1024));
        assert_eq!(server.cpu.as_millis(), 142 * 60_000 + 7_310);
        assert_eq!(line_of_ps("99 1:02:03.50 1 coreaudiod").unwrap().cpu.as_millis(), 3_723_500);
        assert_eq!(line_of_ps("  400   0:00.10   1000 Anna's Banking"), None);
        assert_eq!(line_of_ps(""), None);
    }

    #[test]
    fn a_computer_is_only_known_by_its_class() {
        assert_eq!([1, 2, 6, 8, 10, 12, 18, 500].map(|cores| about_as_many(cores, 64)), [1, 2, 8, 8, 8, 16, 16, 64]);
        assert_eq!([0, 15, 16, 36, 48].map(|memory| about_as_many(memory, 128)), [1, 16, 16, 32, 64]);
        assert_eq!(apple_chip("Apple M1"), Some((1, "base")));
        assert_eq!(apple_chip("Apple M12 Max"), Some((12, "max")));
        assert_eq!(apple_chip("Apple M7 Nova"), Some((7, "other")));
        assert_eq!(apple_chip("Intel(R) Core(TM) i7-9750H CPU @ 2.60GHz"), None);
        let known: Vec<_> = computer().into_iter().map(|(name, _)| name).collect();
        assert!(known.starts_with(&["computer_cores", "computer_memory_gb"]), "{known:?}");
        assert_eq!(known.contains(&"apple_chip"), cfg!(all(target_os = "macos", target_arch = "aarch64")), "{known:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_can_be_called_anything() {
        let stat = "7 (a) b (c) S 1 1 1 0 -1 4194304 1 0 0 0 250 150 0 0 20 0 9 0 100 1000 25 18446744073709551615";
        let (cpu, memory) = linux::times(stat).unwrap();
        assert_eq!((cpu, memory), (Duration::from_secs(4), 25 * rustix::param::page_size() as u64));
    }

    fn work_for(time: Duration) {
        let begun = std::time::Instant::now();
        while begun.elapsed() < time {
            std::hint::black_box((0..1000).sum::<u64>());
        }
    }

    #[test]
    fn this_very_process_is_seen_at_work() {
        let mut system = ThisComputer;
        let before = system.own().expect("the system says something");
        assert!(before.memory > 1 << 20, "{before:?}");
        work_for(Duration::from_millis(300));
        let used = system.own().unwrap().cpu - before.cpu;
        assert!(used >= Duration::from_millis(100) && used < Duration::from_secs(60), "{used:?}");
    }

    /// macOS has several counters with such names, and some of them never move.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn work_takes_energy_and_sleep_ends_with_a_wakeup() {
        let mut system = ThisComputer;
        let before = system.own().unwrap();
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(1));
        }
        let woken = system.own().unwrap().wakeups - before.wakeups;
        assert!(woken >= 50, "{woken}");

        let asked = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "kern.hv_vmm_present"]).output();
        if asked.unwrap().stdout.starts_with(b"1") {
            return; // A virtual Mac need not know what it uses.
        }
        work_for(Duration::from_millis(300));
        let joules = system.own().unwrap().energy.expect("it is counted") - before.energy.unwrap_or(0.0);
        assert!((0.01..100.0).contains(&joules), "{joules}");
    }
}
