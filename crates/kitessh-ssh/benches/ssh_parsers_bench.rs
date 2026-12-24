#![allow(clippy::expect_used)]

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use kitessh_ssh::{FrameCoalescer, assess_command, encode_cast_event_line, parse_telemetry_raw};
use std::hint::black_box;

const SAMPLE_PROC_RAW: &str = r#"cpu  1300 100 400 8500 250 0 50 0 0 0
__KS_SEC__
MemTotal:       16384000 kB
MemFree:         3900000 kB
MemAvailable:    8000000 kB
Buffers:          500000 kB
Cached:          3500000 kB
SwapTotal:       2097152 kB
SwapFree:        1048576 kB
__KS_SEC__
0.60 0.40 0.30 3/315 12399
__KS_SEC__
86402.50 172001.00
__KS_SEC__
Inter-| Receive | Transmit
 face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed
    lo: 1000000 1000 0 0 0 0 0 0 1000000 1000 0 0 0 0 0 0
  eth0: 5200000 5200 0 0 0 0 0 0 2100000 2600 0 0 0 0 0 0
__KS_SEC__
Filesystem 1024-blocks Used Available Capacity Mounted on
/dev/vda1 100000000 40000000 60000000 40% /
/dev/vdb1 200000000 150000000 50000000 75% /data
__KS_SEC__
  PID COMMAND %CPU %MEM
 1024 nginx 15.0 1.8
 2048 postgres 8.2 6.4
 3001 redis-server 2.1 1.1
"#;

fn bench_ssh_parsers(c: &mut Criterion) {
    let (_, prev) = parse_telemetry_raw(SAMPLE_PROC_RAW, 1000, None).expect("seed prev");

    c.bench_function("telemetry_proc_parse_with_delta", |b| {
        b.iter(|| {
            parse_telemetry_raw(black_box(SAMPLE_PROC_RAW), 3000, Some(black_box(&prev)))
                .expect("parse")
        });
    });

    c.bench_function("command_guard_assess", |b| {
        b.iter(|| {
            let _ = assess_command(black_box(
                "systemctl restart nginx && tail -n 50 /var/log/syslog",
            ));
            let _ = assess_command(black_box("rm -rf /"));
        });
    });

    let payload = vec![b'X'; 4096];
    let mut group = c.benchmark_group("pty_pipeline");
    group.throughput(Throughput::Bytes(1024 * 1024));
    group.bench_function("coalescer_1mib_in_4k_chunks", |b| {
        b.iter(|| {
            let mut coalescer = FrameCoalescer::new(32 * 1024);
            let mut frames = 0usize;
            for _ in 0..256 {
                if let Some(batch) = coalescer.push(black_box(&payload)) {
                    black_box(batch);
                    frames += 1;
                }
            }
            if !coalescer.is_empty() {
                black_box(coalescer.flush());
                frames += 1;
            }
            frames
        });
    });
    group.finish();

    c.bench_function("asciinema_v2_encode_512b", |b| {
        let frame = b"\x1b[36m[INFO]\x1b[0m service healthy: latency=1.2ms cpu=14.5% mem=42.0%\r\n"
            .repeat(8);
        b.iter(|| {
            encode_cast_event_line(black_box(12.345_678), "o", black_box(&frame)).expect("encode")
        });
    });
}

criterion_group!(benches, bench_ssh_parsers);
criterion_main!(benches);
