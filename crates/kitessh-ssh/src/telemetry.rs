use crate::session::ManagedSession;
use chrono::Utc;
use kitessh_domain::{DiskUsage, DomainError, NetInterfaceRate, ProcessInfo, TelemetrySnapshot};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

const SECTION_DELIM: &str = "__KS_SEC__";

/// Single POSIX-compatible probe command requiring zero remote agents, Python, or jq.
pub const TELEMETRY_PROBE_CMD: &str = r#"LC_ALL=C sh -c 'head -n 1 /proc/stat; printf "\n__KS_SEC__\n"; head -n 20 /proc/meminfo; printf "\n__KS_SEC__\n"; cat /proc/loadavg; printf "\n__KS_SEC__\n"; cat /proc/uptime; printf "\n__KS_SEC__\n"; cat /proc/net/dev; printf "\n__KS_SEC__\n"; df -Pk 2>/dev/null || df -k; printf "\n__KS_SEC__\n"; (ps -eo pid,comm,%cpu,%mem --sort=-%cpu 2>/dev/null || ps -o pid,comm 2>/dev/null || ps 2>/dev/null) | head -n 11'"#;

#[derive(Debug, Clone, Copy, Default)]
pub struct CpuRawSample {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuRawSample {
    fn total(self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system)
            .saturating_add(self.idle)
            .saturating_add(self.iowait)
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
            .saturating_add(self.steal)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NetRawSample {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Carried across consecutive ticks to compute exact CPU% and NIC throughput deltas.
#[derive(Debug, Clone)]
pub struct TelemetryPrevState {
    pub timestamp_ms: i64,
    pub cpu: CpuRawSample,
    pub net: HashMap<String, NetRawSample>,
}

/// Executes one agentless telemetry tick over a multiplexed SSH session.
pub async fn collect_telemetry_once(
    session: &ManagedSession,
    prev: Option<&TelemetryPrevState>,
) -> Result<(TelemetrySnapshot, TelemetryPrevState), DomainError> {
    let out = session
        .exec_command(TELEMETRY_PROBE_CMD, Duration::from_secs(6))
        .await?;
    if out.stdout.trim().is_empty() {
        return Err(DomainError::SshChannel(format!(
            "empty telemetry output (stderr: {})",
            out.stderr.trim()
        )));
    }
    let now_ms = Utc::now().timestamp_millis();
    parse_telemetry_raw(&out.stdout, now_ms, prev)
}

/// Deterministic, I/O-free parser converting raw Linux `/proc` + `df` + `ps` probe output into typed metrics.
pub fn parse_telemetry_raw(
    raw: &str,
    timestamp_ms: i64,
    prev: Option<&TelemetryPrevState>,
) -> Result<(TelemetrySnapshot, TelemetryPrevState), DomainError> {
    let sections: Vec<&str> = raw.split(SECTION_DELIM).map(str::trim).collect();
    if sections.len() < 7 {
        return Err(DomainError::Validation(format!(
            "expected 7 telemetry sections, got {}",
            sections.len()
        )));
    }

    let cpu_raw = parse_proc_stat(sections[0])?;
    let (mem_total_kb, mem_used_kb, mem_available_kb, swap_total_kb, swap_used_kb) =
        parse_proc_meminfo(sections[1])?;
    let load_avg = parse_proc_loadavg(sections[2]);
    let uptime_secs = parse_proc_uptime(sections[3]);
    let net_raw = parse_proc_net_dev(sections[4]);
    let disks = parse_df(sections[5]);
    let top_processes = parse_ps(sections[6]);

    let (cpu_percent, cpu_user, cpu_system, cpu_iowait) = compute_cpu_percentages(cpu_raw, prev);
    let net_interfaces = compute_net_rates(&net_raw, timestamp_ms, prev);

    let snapshot = TelemetrySnapshot {
        timestamp_ms,
        cpu_percent,
        cpu_user,
        cpu_system,
        cpu_iowait,
        mem_total_kb,
        mem_used_kb,
        mem_available_kb,
        swap_total_kb,
        swap_used_kb,
        load_avg,
        uptime_secs,
        net_interfaces,
        disks,
        top_processes,
    };

    let next_state = TelemetryPrevState {
        timestamp_ms,
        cpu: cpu_raw,
        net: net_raw,
    };

    Ok((snapshot, next_state))
}

fn parse_proc_stat(section: &str) -> Result<CpuRawSample, DomainError> {
    let line = section
        .lines()
        .find(|l| l.trim_start().starts_with("cpu "))
        .ok_or_else(|| {
            DomainError::Validation("missing aggregate cpu line in /proc/stat".into())
        })?;
    let mut parts = line.split_whitespace();
    let _label = parts.next();
    let vals: Vec<u64> = parts.map(|p| p.parse::<u64>().unwrap_or(0)).collect();
    if vals.len() < 4 {
        return Err(DomainError::Validation(
            "malformed /proc/stat cpu counters".into(),
        ));
    }
    Ok(CpuRawSample {
        user: vals[0],
        nice: vals[1],
        system: vals[2],
        idle: vals[3],
        iowait: vals.get(4).copied().unwrap_or(0),
        irq: vals.get(5).copied().unwrap_or(0),
        softirq: vals.get(6).copied().unwrap_or(0),
        steal: vals.get(7).copied().unwrap_or(0),
    })
}

fn compute_cpu_percentages(
    curr: CpuRawSample,
    prev: Option<&TelemetryPrevState>,
) -> (f64, f64, f64, f64) {
    let Some(prev) = prev else {
        return (0.0, 0.0, 0.0, 0.0);
    };
    let dt = curr.total().saturating_sub(prev.cpu.total());
    if dt == 0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let dt_f = dt as f64;
    let d_user =
        (curr.user.saturating_sub(prev.cpu.user) + curr.nice.saturating_sub(prev.cpu.nice)) as f64;
    let d_sys = (curr.system.saturating_sub(prev.cpu.system)
        + curr.irq.saturating_sub(prev.cpu.irq)
        + curr.softirq.saturating_sub(prev.cpu.softirq)) as f64;
    let d_iowait = curr.iowait.saturating_sub(prev.cpu.iowait) as f64;
    let d_idle = (curr.idle.saturating_sub(prev.cpu.idle)
        + curr.iowait.saturating_sub(prev.cpu.iowait)) as f64;

    let total_busy = ((dt_f - d_idle).max(0.0) / dt_f) * 100.0;
    let user_pct = (d_user / dt_f) * 100.0;
    let sys_pct = (d_sys / dt_f) * 100.0;
    let iowait_pct = (d_iowait / dt_f) * 100.0;
    (
        round1(total_busy.clamp(0.0, 100.0)),
        round1(user_pct.clamp(0.0, 100.0)),
        round1(sys_pct.clamp(0.0, 100.0)),
        round1(iowait_pct.clamp(0.0, 100.0)),
    )
}

fn parse_proc_meminfo(section: &str) -> Result<(u64, u64, u64, u64, u64), DomainError> {
    let mut kv: HashMap<&str, u64> = HashMap::new();
    for line in section.lines() {
        if let Some((key, rest)) = line.split_once(':')
            && let Some(val_str) = rest.split_whitespace().next()
            && let Ok(val) = val_str.parse::<u64>()
        {
            kv.insert(key.trim(), val);
        }
    }
    let total = *kv
        .get("MemTotal")
        .ok_or_else(|| DomainError::Validation("missing MemTotal in /proc/meminfo".into()))?;
    let available = kv.get("MemAvailable").copied().unwrap_or_else(|| {
        kv.get("MemFree").copied().unwrap_or(0)
            + kv.get("Buffers").copied().unwrap_or(0)
            + kv.get("Cached").copied().unwrap_or(0)
    });
    let used = total.saturating_sub(available);
    let swap_total = kv.get("SwapTotal").copied().unwrap_or(0);
    let swap_free = kv.get("SwapFree").copied().unwrap_or(0);
    let swap_used = swap_total.saturating_sub(swap_free);
    Ok((total, used, available, swap_total, swap_used))
}

fn parse_proc_loadavg(section: &str) -> [f64; 3] {
    let mut nums = section
        .split_whitespace()
        .take(3)
        .map(|s| s.parse::<f64>().unwrap_or(0.0));
    [
        nums.next().unwrap_or(0.0),
        nums.next().unwrap_or(0.0),
        nums.next().unwrap_or(0.0),
    ]
}

fn parse_proc_uptime(section: &str) -> f64 {
    section
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0)
}

fn parse_proc_net_dev(section: &str) -> HashMap<String, NetRawSample> {
    let mut map = HashMap::new();
    for line in section.lines() {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let iface_name = iface.trim();
        if iface_name.is_empty() || iface_name == "lo" {
            continue;
        }
        let cols: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if cols.len() >= 9 {
            map.insert(
                iface_name.to_string(),
                NetRawSample {
                    rx_bytes: cols[0],
                    tx_bytes: cols[8],
                },
            );
        }
    }
    map
}

fn compute_net_rates(
    curr: &HashMap<String, NetRawSample>,
    timestamp_ms: i64,
    prev: Option<&TelemetryPrevState>,
) -> Vec<NetInterfaceRate> {
    let dt_secs = prev
        .map(|p| ((timestamp_ms - p.timestamp_ms) as f64) / 1000.0)
        .filter(|dt| *dt > 0.05);

    let mut names: Vec<&String> = curr.keys().collect();
    names.sort();

    names
        .into_iter()
        .map(|name| {
            let sample = curr[name];
            let (rx_rate, tx_rate) = match (dt_secs, prev.and_then(|p| p.net.get(name))) {
                (Some(dt), Some(old)) => (
                    (sample.rx_bytes.saturating_sub(old.rx_bytes) as f64) / dt,
                    (sample.tx_bytes.saturating_sub(old.tx_bytes) as f64) / dt,
                ),
                _ => (0.0, 0.0),
            };
            NetInterfaceRate {
                name: name.clone(),
                rx_bytes_per_sec: round1(rx_rate),
                tx_bytes_per_sec: round1(tx_rate),
                rx_total_bytes: sample.rx_bytes,
                tx_total_bytes: sample.tx_bytes,
            }
        })
        .collect()
}

fn parse_df(section: &str) -> Vec<DiskUsage> {
    let mut seen_mounts = HashSet::new();
    let mut disks = Vec::new();
    for line in section.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 {
            continue;
        }
        let fs = cols[0];
        let mount = cols[5];
        // Skip ephemeral virtual filesystems and container /etc/* bind-mounts except root mount
        if mount != "/"
            && (fs == "tmpfs"
                || fs == "devtmpfs"
                || fs == "shm"
                || fs == "udev"
                || fs.starts_with("cgroup")
                || mount.starts_with("/proc")
                || mount.starts_with("/sys")
                || mount.starts_with("/dev")
                || mount == "/etc/hosts"
                || mount == "/etc/hostname"
                || mount == "/etc/resolv.conf")
        {
            continue;
        }
        if !seen_mounts.insert(mount.to_string()) {
            continue;
        }
        let total_kb = cols[1].parse::<u64>().unwrap_or(0);
        let used_kb = cols[2].parse::<u64>().unwrap_or(0);
        let available_kb = cols[3].parse::<u64>().unwrap_or(0);
        let use_percent = cols[4]
            .trim_end_matches('%')
            .parse::<f64>()
            .unwrap_or_else(|_| {
                if total_kb > 0 {
                    (used_kb as f64 / total_kb as f64) * 100.0
                } else {
                    0.0
                }
            });
        disks.push(DiskUsage {
            filesystem: fs.to_string(),
            mount_point: mount.to_string(),
            total_kb,
            used_kb,
            available_kb,
            use_percent: round1(use_percent),
        });
    }
    disks
}

fn parse_ps(section: &str) -> Vec<ProcessInfo> {
    let mut out = Vec::new();
    for line in section.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 2 {
            continue;
        }
        let Ok(pid) = cols[0].parse::<u32>() else {
            continue;
        };
        let command = cols[1].to_string();
        let cpu_percent = cols
            .get(2)
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let mem_percent = cols
            .get(3)
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        out.push(ProcessInfo {
            pid,
            command,
            cpu_percent,
            mem_percent,
        });
    }
    out
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    const UBUNTU_TICK_1: &str = r#"cpu  1000 100 300 8000 200 0 50 0 0 0
__KS_SEC__
MemTotal:       16384000 kB
MemFree:         4000000 kB
MemAvailable:    8192000 kB
Buffers:          500000 kB
Cached:          3500000 kB
SwapTotal:       2097152 kB
SwapFree:        1048576 kB
__KS_SEC__
0.42 0.35 0.28 2/312 12345
__KS_SEC__
86400.50 172000.00
__KS_SEC__
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000000   1000    0    0    0     0          0         0  1000000   1000    0    0    0     0       0          0
  eth0: 5000000   5000    0    0    0     0          0         0  2000000   2500    0    0    0     0       0          0
__KS_SEC__
Filesystem     1024-blocks      Used Available Capacity Mounted on
/dev/vda1        100000000  40000000  60000000      40% /
tmpfs              8000000       100   7999900       1% /run
/dev/vdb1        200000000 150000000  50000000      75% /data
__KS_SEC__
  PID COMMAND         %CPU %MEM
 1024 nginx           12.5  1.8
 2048 postgres         8.2  6.4
"#;

    const UBUNTU_TICK_2: &str = r#"cpu  1300 100 400 8500 250 0 50 0 0 0
__KS_SEC__
MemTotal:       16384000 kB
MemFree:         3900000 kB
MemAvailable:    8000000 kB
SwapTotal:       2097152 kB
SwapFree:        1048576 kB
__KS_SEC__
0.60 0.40 0.30 3/315 12399
__KS_SEC__
86402.50 172001.00
__KS_SEC__
Inter-|   Receive | Transmit
 face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed
    lo: 1000000 1000 0 0 0 0 0 0 1000000 1000 0 0 0 0 0 0
  eth0: 5200000 5200 0 0 0 0 0 0 2100000 2600 0 0 0 0 0 0
__KS_SEC__
Filesystem 1024-blocks Used Available Capacity Mounted on
/dev/vda1 100000000 40000000 60000000 40% /
__KS_SEC__
  PID COMMAND %CPU %MEM
 1024 nginx 15.0 1.8
"#;

    const ALPINE_BUSYBOX_FIXTURE: &str = r#"cpu  500 0 200 9000 0 0 0 0 0 0
__KS_SEC__
MemTotal:        4096000 kB
MemFree:         1000000 kB
Buffers:          200000 kB
Cached:           800000 kB
SwapTotal:             0 kB
SwapFree:              0 kB
__KS_SEC__
0.10 0.08 0.05 1/45 99
__KS_SEC__
1234.00 2400.00
__KS_SEC__
Inter-| Receive | Transmit
 face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed
  eth0: 1024 10 0 0 0 0 0 0 2048 20 0 0 0 0 0 0
__KS_SEC__
Filesystem           1K-blocks      Used Available Use% Mounted on
overlay               61255492   4123456  53987654   7% /
shm                      65536         0     65536   0% /dev/shm
__KS_SEC__
PID   COMMAND
    1 sshd
   15 sh
"#;

    #[test]
    fn ubuntu_two_tick_delta_computes_exact_cpu_and_net_rates() {
        let (snap1, state1) = parse_telemetry_raw(UBUNTU_TICK_1, 1000, None).expect("tick 1");
        assert_eq!(snap1.cpu_percent, 0.0);
        assert_eq!(snap1.mem_total_kb, 16_384_000);
        assert_eq!(snap1.mem_used_kb, 8_192_000);
        assert_eq!(snap1.swap_used_kb, 1_048_576);
        assert_eq!(snap1.disks.len(), 2); // tmpfs filtered out
        assert_eq!(snap1.top_processes[0].command, "nginx");

        // Tick 2 is 2000ms later:
        // d_user=300, d_sys=100, d_idle=500, d_iowait=50 => dt=950
        // busy = (950 - 550) / 950 = 42.1%
        // eth0: +200000 B rx / 2s = 100000 B/s, +100000 B tx / 2s = 50000 B/s
        let (snap2, _state2) =
            parse_telemetry_raw(UBUNTU_TICK_2, 3000, Some(&state1)).expect("tick 2");
        assert!((snap2.cpu_percent - 42.1).abs() < 0.2);
        assert!((snap2.cpu_user - 31.6).abs() < 0.2);
        assert!((snap2.cpu_system - 10.5).abs() < 0.2);
        assert_eq!(snap2.net_interfaces.len(), 1);
        assert_eq!(snap2.net_interfaces[0].name, "eth0");
        assert!((snap2.net_interfaces[0].rx_bytes_per_sec - 100_000.0).abs() < 1.0);
        assert!((snap2.net_interfaces[0].tx_bytes_per_sec - 50_000.0).abs() < 1.0);
    }

    #[test]
    fn alpine_busybox_and_missing_memavailable_fallback_parse_cleanly() {
        let (snap, _) =
            parse_telemetry_raw(ALPINE_BUSYBOX_FIXTURE, 5000, None).expect("alpine parse");
        // MemAvailable fallback: MemFree(1000000) + Buffers(200000) + Cached(800000) = 2000000
        assert_eq!(snap.mem_available_kb, 2_000_000);
        assert_eq!(snap.mem_used_kb, 2_096_000);
        assert_eq!(snap.disks.len(), 1);
        assert_eq!(snap.disks[0].mount_point, "/");
        assert_eq!(snap.top_processes.len(), 2);
        assert_eq!(snap.top_processes[0].command, "sshd");
        assert_eq!(snap.top_processes[0].cpu_percent, 0.0);
    }
}
