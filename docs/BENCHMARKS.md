# KiteSSH Performance Benchmarks & Engineering Baselines

All measurements below were collected locally on **Apple Silicon (arm64 macOS)** with `Rust 1.98.1`, `Docker 29.8.2`, and `Criterion 0.8.2` (`cargo bench --workspace`).

## 1. Core Engine Micro-Benchmarks (Criterion · Release Profile)

| Benchmark | Median Time | Throughput / Notes |
| :--- | :---: | :--- |
| `aes256gcm_encrypt_1700b_with_aad` | **1.13 µs** | 1,700 B private key PEM + row/column AAD |
| `aes256gcm_decrypt_1700b_with_aad` | **1.76 µs** | Authenticated decryption + tag verify |
| `argon2id_kdf/production_64mib_t3_p1` | **134.75 ms** | OWASP interactive desktop baseline (`m=64MiB, t=3, p=1`) |
| `telemetry_proc_parse_with_delta` | **3.20 µs** | Full `/proc` + `df` + `ps` parse + delta (~312k ops/sec) |
| `command_guard_assess` | **961.6 ns** | Regex risk grading (`Safe` / `Caution` / `Critical`) + SHA-256 token |
| `pty_pipeline/coalescer_1mib_in_4k_chunks` | **47.24 µs** | **20.67 GiB/s** in-memory coalescing throughput |
| `asciinema_v2_encode_512b` | **959.9 ns** | ANSI escape-safe NDJSON serialization |

## 2. End-to-End Docker Multi-Host SSH Baselines (`docker_ssh_e2e`)

Executed against the 4-node local OpenSSH Docker testbed (`bastion`, `target-a` Debian, `target-b` internal-only Debian, `target-c` Alpine BusyBox):

| Scenario | Measured Baseline | Engineering Target | Status |
| :--- | :--- | :--- | :---: |
| `seq 1 100000` PTY Flood (`689.6 KB`) | **25.9 ms** total, **12** coalesced binary frames (avg **56.1 KB/frame**) | Zero packet loss, no OOM, capped IPC rate | PASS |
| Agentless `/proc` Probe (Debian `target-a`) | **55.7 ms** RTT + parse | Single multiplexed exec, zero remote agent | PASS |
| Agentless `/proc` Probe (Alpine `target-c`) | **49.2 ms** RTT + parse | BusyBox fallback compatible | PASS |
| SFTP 16 MiB Streaming Upload | **93.3 MB/s** (128 KiB constant-memory chunks) | Constant RAM, 100% SHA-256 match | PASS |
| SFTP Cancel + Offset Resume (from 6.4 MiB) | **171 ms** remainder, `.kitessh.part` atomic rename | 100% SHA-256 integrity after resume | PASS |
| Full 8-Test Multi-Host E2E Suite | **2.79 s** total | TOFU/MITM + ProxyJump + `-L` + Telemetry + SFTP + Batch + Audit | PASS |

## 3. Frontend Production Bundle (`pnpm build`)

| Chunk | Raw Size | Gzip Size |
| :--- | :---: | :---: |
| `dist/assets/index-*.js` (App + Lucide) | 273.76 kB | 83.31 kB |
| `dist/assets/xterm-*.js` (`xterm.js` + Fit + WebGL) | 446.49 kB | 114.71 kB |
| `dist/assets/react-*.js` (`react` + `react-dom`) | 12.46 kB | 4.38 kB |
| `dist/assets/index-*.css` | 12.88 kB | 4.00 kB |

## Reproducing Benchmarks

```bash
# 1. Criterion micro-benchmarks
cargo bench -p kitessh-vault -p kitessh-ssh

# 2. Docker multi-host E2E baselines
docker compose -f docker/docker-compose.test.yml up -d --build --wait
KITESSH_DOCKER_TESTS=1 cargo test -p kitessh-ssh --test docker_ssh_e2e -- --nocapture
docker compose -f docker/docker-compose.test.yml down -v
```
