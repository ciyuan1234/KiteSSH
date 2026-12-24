# ADR-0004: Tauri v2 Binary Channel Streaming & Adaptive PTY Coalescing

- **Status**: Accepted
- **Date**: 2026-12-23

## Context
High-throughput terminal output (e.g., `seq 1 100000` or verbose container logs) can emit thousands of small SSH data packets per second. In Tauri v1 or naive event-emit implementations, Base64/JSON serialization per packet causes severe CPU spikes, WebView main-thread starvation, and multi-second input lag.

## Decision
1. Use Tauri v2 **`tauri::ipc::Channel`** with `tauri::ipc::InvokeResponseBody::Raw` to deliver PTY bytes directly as native JavaScript `ArrayBuffer` payloads with zero Base64/JSON encoding overhead.
2. Insert an **Adaptive Frame Coalescer** in `kitessh-ssh::pty`: accumulate incoming bytes and flush downstream whenever **either `4 ms` elapses since the first buffered byte OR the buffer reaches `32 KiB`**.
3. Tap raw frames into a bounded async `mpsc` channel for `asciinema v2` audit recording using non-blocking `try_send` so disk I/O never adds backpressure to interactive rendering.

## Consequences
- **Positive**: Keeps interactive single-keystroke echo latency under a few milliseconds while bounding worst-case IPC message rate to `<= 250 Hz` under heavy log floods; guarantees ordered byte delivery to `xterm.js`.
- **Negative**: Adds ~4 ms worst-case coalescing delay during burst starts, which is imperceptible to human operators (well below 16.6 ms / 60 fps frame budget).
