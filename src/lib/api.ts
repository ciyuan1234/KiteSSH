import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppSettings,
  AuditSessionMeta,
  BatchHostResult,
  BatchRequest,
  CastRecording,
  CommandAssessment,
  CommandSnippet,
  CreateHostInput,
  ExternalDesktopLaunch,
  HostProfile,
  KnownHostRecord,
  PlatformCapabilities,
  ProtocolProbeResult,
  PtySummary,
  RdpLaunchOptions,
  SessionInfo,
  SftpListResult,
  SshConfigImportResult,
  StorageInfo,
  SyncApplyResult,
  SyncConflictPolicy,
  SyncPreviewReport,
  SyncScope,
  TelemetrySnapshot,
  TransferProgress,
  TunnelSpec,
  TunnelStatus,
  UpdateHostInput,
  VaultOverview,
  VncSessionInfo,
} from "@/types";

export const isTauri = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export const DEFAULT_SETTINGS: AppSettings = {
  general: {
    locale: "zh_cn",
    themeMode: "light",
    accent: "indigo_slate",
    density: "comfortable",
    autoCheckUpdates: true,
    skippedUpdateVersion: null,
  },
  terminal: {
    fontFamily: "SF Mono",
    fontSize: 13.5,
    lineHeight: 1.35,
    cursorStyle: "beam",
    cursorBlink: true,
    colorScheme: "kite_dark",
    scrollbackLines: 10000,
    copyOnSelect: false,
  },
  security: {
    autoLockMinutes: 0,
    defaultRecordAudit: false,
    guardStrictness: "standard",
  },
  ssh: {
    connectTimeoutSecs: 15,
    keepaliveIntervalSecs: 20,
    telemetryIntervalSecs: 2,
    showTelemetryOnConnect: true,
    defaultBatchConcurrency: 5,
    defaultBatchTimeoutSecs: 15,
  },
  sftp: {
    defaultDownloadDir: "/tmp/kitessh-downloads",
    resumeByDefault: true,
    showHiddenFiles: false,
    chunkSizeKib: 128,
  },
};

// Preview-only state (only active when opening Vite in browser outside Tauri)
let previewSettings: AppSettings = structuredClone(DEFAULT_SETTINGS);
let previewHosts: HostProfile[] = [
  {
    id: "22222222-2222-4222-8222-222222222222",
    name: "prod-linux-01",
    groupName: "Servers",
    tags: [],
    protocol: "ssh",
    hostname: "127.0.0.1",
    port: 2222,
    username: "ops",
    authKind: "password",
    jumpHostId: null,
    recordAudit: true,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  },
  {
    id: "33333333-3333-4333-8333-333333333333",
    name: "internal-app",
    groupName: "Servers",
    tags: [],
    protocol: "ssh",
    hostname: "target-b",
    port: 22,
    username: "ops",
    authKind: "private_key",
    jumpHostId: "11111111-1111-4111-8111-111111111111",
    recordAudit: true,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  },
  {
    id: "55555555-5555-4555-8555-555555555555",
    name: "win-build-01",
    groupName: "Remote Desktop",
    tags: [],
    protocol: "rdp",
    hostname: "10.0.2.18",
    port: 3389,
    username: "Administrator",
    authKind: "password",
    jumpHostId: "11111111-1111-4111-8111-111111111111",
    recordAudit: false,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  },
  {
    id: "66666666-6666-4666-8666-666666666666",
    name: "ubuntu-gui-lab",
    groupName: "Remote Desktop",
    tags: [],
    protocol: "vnc",
    hostname: "10.0.2.40",
    port: 5900,
    username: "",
    authKind: "password",
    jumpHostId: null,
    recordAudit: false,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  },
  {
    id: "77777777-7777-4777-8777-777777777777",
    name: "artifacts-sftp",
    groupName: "Storage & Network",
    tags: [],
    protocol: "sftp",
    hostname: "127.0.0.1",
    port: 2222,
    username: "ops",
    authKind: "password",
    jumpHostId: null,
    recordAudit: false,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  },
  {
    id: "88888888-8888-4888-8888-888888888888",
    name: "core-switch-01",
    groupName: "Storage & Network",
    tags: [],
    protocol: "telnet",
    hostname: "192.168.1.1",
    port: 23,
    username: "admin",
    authKind: "password",
    jumpHostId: null,
    recordAudit: false,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  },
];

let previewTunnels: TunnelStatus[] = [
  {
    spec: {
      id: "aaaa1111-1111-4111-8111-111111111111",
      hostId: "33333333-3333-4333-8333-333333333333",
      name: "internal-http",
      localAddr: "127.0.0.1",
      localPort: 18080,
      remoteHost: "127.0.0.1",
      remotePort: 8080,
    },
    active: true,
    boundPort: 18080,
    activeConnections: 2,
    bytesUp: 48200,
    bytesDown: 1294400,
  },
];

let previewSnippets: CommandSnippet[] = [
  { id: "sn-1", name: "System Overview", command: "uname -a && uptime && free -h", category: "System", autoEnter: true },
  { id: "sn-2", name: "Disk Usage", command: "df -hT", category: "System", autoEnter: true },
  { id: "sn-3", name: "Top Processes", command: "ps aux --sort=-%cpu | head -n 15", category: "System", autoEnter: true },
  { id: "sn-4", name: "Listening Ports", command: "ss -tulnp", category: "Network", autoEnter: true },
  { id: "sn-5", name: "Docker Containers", command: "docker ps --format 'table {{.Names}}\\t{{.Status}}\\t{{.Ports}}'", category: "Docker", autoEnter: true },
  { id: "sn-6", name: "Follow Journal", command: "journalctl -n 50 -f", category: "Logs", autoEnter: false },
];

const previewTextFiles: Record<string, string> = {
  "/home/ops/docker-compose.yml": `services:\n  api:\n    image: nginx:alpine\n    restart: unless-stopped\n    ports:\n      - "8080:80"\n`,
};

export const api = {
  async vaultOverview(): Promise<VaultOverview> {
    if (!isTauri()) {
      return { status: { state: "unlocked", keychainEnabled: false }, hasMasterPassword: false };
    }
    return invoke("vault_overview");
  },

  async vaultUnlock(password: string, enableKeychain?: boolean): Promise<VaultOverview> {
    return invoke("vault_unlock", { password, enableKeychain });
  },

  async vaultUnlockKeychain(): Promise<VaultOverview> {
    return invoke("vault_unlock_keychain");
  },

  async vaultLock(): Promise<VaultOverview> {
    return invoke("vault_lock");
  },

  async vaultChangePassword(currentPassword: string, newPassword: string): Promise<VaultOverview> {
    if (!isTauri()) {
      return { status: { state: "unlocked", keychainEnabled: false }, hasMasterPassword: true };
    }
    return invoke("vault_change_password", { currentPassword, newPassword });
  },

  async settingsLoad(): Promise<AppSettings> {
    if (!isTauri()) return structuredClone(previewSettings);
    return invoke("settings_load");
  },

  async settingsSave(settings: AppSettings): Promise<void> {
    if (!isTauri()) {
      previewSettings = structuredClone(settings);
      return;
    }
    return invoke("settings_save", { settings });
  },

  async snippetsLoad(): Promise<CommandSnippet[]> {
    if (!isTauri()) return structuredClone(previewSnippets);
    return invoke("snippets_load");
  },

  async snippetsSave(snippets: CommandSnippet[]): Promise<void> {
    if (!isTauri()) {
      previewSnippets = structuredClone(snippets);
      return;
    }
    return invoke("snippets_save", { snippets });
  },

  async revealLocalPath(path: string): Promise<void> {
    if (!isTauri()) return;
    return invoke("reveal_local_path", { path });
  },

  async readLocalKeyFile(path: string): Promise<string> {
    if (!isTauri()) {
      return "-----BEGIN OPENSSH PRIVATE KEY-----\n(preview key content)\n-----END OPENSSH PRIVATE KEY-----";
    }
    return invoke("read_local_key_file", { path });
  },

  async sshConfigImport(): Promise<SshConfigImportResult> {
    if (!isTauri()) {
      return { sourcePath: "~/.ssh/config", imported: [], skipped: 2, needsCredentials: [] };
    }
    return invoke("ssh_config_import");
  },

  async appVersion(): Promise<string> {
    if (!isTauri()) return "0.1.1";
    return invoke("app_version");
  },

  async openReleaseUrl(url: string): Promise<void> {
    if (!isTauri()) {
      window.open(url, "_blank", "noopener,noreferrer");
      return;
    }
    return invoke("open_release_url", { url });
  },

  async platformCapabilities(): Promise<PlatformCapabilities> {
    if (!isTauri()) {
      const mobile = typeof window !== "undefined" && window.innerWidth < 768;
      return {
        os: "web",
        formFactor: mobile ? "mobile" : "desktop",
        sshCore: false,
        sftpStreaming: false,
        localPty: false,
        rdpExternalLauncher: false,
        vncEmbeddedBridge: false,
        osKeychain: false,
        windowVibrancy: false,
        sshConfigImport: false,
        notes: [
          "Browser preview mode uses mock data; native SSH/SFTP/Vault require the Tauri runtime.",
        ],
      };
    }
    return invoke("platform_capabilities");
  },

  async syncExportFile(
    targetPath: string,
    scope: SyncScope,
    transferPassphrase: string | null,
  ): Promise<void> {
    if (!isTauri()) return;
    await invoke("sync_export_file", { targetPath, scope, transferPassphrase });
  },

  async syncPreviewFile(
    sourcePath: string,
    transferPassphrase: string | null,
  ): Promise<SyncPreviewReport> {
    if (!isTauri()) {
      return {
        formatVersion: 1,
        sourceDevice: "demo-device",
        sourceOs: "macos",
        exportedAt: new Date().toISOString(),
        hasEncryptedCredentials: false,
        credentialsUnlocked: false,
        hostsToAdd: 2,
        hostsUnchanged: 1,
        hostConflicts: [],
        snippetsToAdd: 3,
        tunnelsToAdd: 1,
        knownHostsToAdd: 0,
        willUpdateSettings: false,
      };
    }
    return invoke("sync_preview_file", { sourcePath, transferPassphrase });
  },

  async syncApplyFile(
    sourcePath: string,
    policy: SyncConflictPolicy,
    transferPassphrase: string | null,
  ): Promise<SyncApplyResult> {
    if (!isTauri()) {
      return {
        hostsAdded: 2,
        hostsUpdated: 0,
        hostsKeptBoth: 0,
        hostsSkipped: 1,
        credentialsRestored: 0,
        snippetsMerged: 3,
        tunnelsMerged: 1,
        knownHostsMerged: 0,
        settingsUpdated: false,
      };
    }
    return invoke("sync_apply_file", { sourcePath, policy, transferPassphrase });
  },

  async hostsExportJson(targetPath: string): Promise<number> {
    if (!isTauri()) return previewHosts.length;
    return invoke("hosts_export_json", { targetPath });
  },

  async storageInfo(): Promise<StorageInfo> {
    if (!isTauri()) {
      return {
        dbPath: "~/Library/Application Support/dev.kitessh.KiteSSH/vault.db",
        auditDir: "~/Library/Application Support/dev.kitessh.KiteSSH/recordings",
        auditCount: 1,
        auditBytes: 18420,
      };
    }
    return invoke("storage_info");
  },

  async storageClearRecordings(): Promise<void> {
    if (!isTauri()) return;
    return invoke("storage_clear_recordings");
  },

  async hostList(): Promise<HostProfile[]> {
    if (!isTauri()) return [...previewHosts];
    return invoke("host_list");
  },

  async hostCreate(input: CreateHostInput): Promise<HostProfile> {
    if (!isTauri()) {
      const h: HostProfile = {
        id: crypto.randomUUID(),
        ...input,
        groupName: input.groupName || "Default",
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
      };
      previewHosts = [...previewHosts, h];
      return h;
    }
    return invoke("host_create", { input });
  },

  async hostUpdate(input: UpdateHostInput): Promise<HostProfile> {
    if (!isTauri()) {
      previewHosts = previewHosts.map((h) =>
        h.id === input.id ? { ...h, ...input, updatedAt: new Date().toISOString() } : h,
      );
      return previewHosts.find((h) => h.id === input.id)!;
    }
    return invoke("host_update", { input });
  },

  async hostDelete(hostId: string): Promise<void> {
    if (!isTauri()) {
      previewHosts = previewHosts.filter((h) => h.id !== hostId);
      return;
    }
    return invoke("host_delete", { hostId });
  },

  async hostSeedDocker(): Promise<HostProfile[]> {
    if (!isTauri()) return [...previewHosts];
    return invoke("host_seed_docker");
  },

  async sessionList(): Promise<SessionInfo[]> {
    if (!isTauri()) {
      return [
        {
          sessionId: "s-1",
          hostId: "22222222-2222-4222-8222-222222222222",
          hostName: "prod-linux-01",
          status: "connected",
          connectedAt: new Date().toISOString(),
          jumpHops: [],
        },
      ];
    }
    return invoke("session_list");
  },

  async ptyOpen(hostId: string, cols: number, rows: number): Promise<PtySummary> {
    if (!isTauri()) {
      return { ptyId: crypto.randomUUID(), hostId, cols, rows, auditSessionId: null };
    }
    return invoke("pty_open", { hostId, cols, rows });
  },

  async localPtyOpen(cols: number, rows: number): Promise<PtySummary> {
    if (!isTauri()) {
      return { ptyId: crypto.randomUUID(), hostId: "local", cols, rows, auditSessionId: null };
    }
    return invoke("local_pty_open", { cols, rows });
  },

  async ptyWrite(ptyId: string, bytes: Uint8Array): Promise<void> {
    if (!isTauri()) return;
    let binary = "";
    for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]);
    return invoke("pty_write", { ptyId, dataB64: btoa(binary) });
  },

  async ptyResize(ptyId: string, cols: number, rows: number): Promise<void> {
    if (!isTauri()) return;
    return invoke("pty_resize", { ptyId, cols, rows });
  },

  async ptyClose(ptyId: string): Promise<void> {
    if (!isTauri()) return;
    return invoke("pty_close", { ptyId });
  },

  async vncStart(hostId: string): Promise<VncSessionInfo> {
    if (!isTauri()) {
      return {
        sessionId: crypto.randomUUID(),
        wsUrl: "",
        password: "",
        viaJump: false,
      };
    }
    return invoke("vnc_start", { hostId });
  },

  async vncStop(sessionId: string): Promise<void> {
    if (!isTauri()) return;
    return invoke("vnc_stop", { sessionId });
  },

  async desktopLaunchExternal(
    hostId: string,
    options?: RdpLaunchOptions,
  ): Promise<ExternalDesktopLaunch> {
    if (!isTauri()) {
      return { endpoint: "10.0.2.18:3389", tunnelId: null, launcher: "Windows App (Preview)" };
    }
    return invoke("desktop_launch_external", { hostId, options: options ?? null });
  },

  async protocolProbe(hostId: string): Promise<ProtocolProbeResult> {
    if (!isTauri()) {
      return { reachable: true, latencyMs: 14, endpoint: "10.0.2.18:3389", detail: "TCP handshake succeeded" };
    }
    return invoke("protocol_probe", { hostId });
  },

  async protocolProbeRaw(
    hostname: string,
    port: number,
    jumpHostId: string | null,
  ): Promise<ProtocolProbeResult> {
    if (!isTauri()) {
      return {
        reachable: true,
        latencyMs: 12,
        endpoint: `${hostname}:${port}`,
        detail: "TCP handshake succeeded",
      };
    }
    return invoke("protocol_probe_raw", { hostname, port, jumpHostId });
  },

  async telemetryPoll(hostId: string): Promise<TelemetrySnapshot> {
    if (!isTauri()) {
      const jitter = (Math.sin(Date.now() / 1600) + 1) * 10;
      return {
        timestampMs: Date.now(),
        cpuPercent: Number((16.2 + jitter).toFixed(1)),
        cpuUser: Number((11.4 + jitter * 0.7).toFixed(1)),
        cpuSystem: 3.8,
        cpuIowait: 1.0,
        memTotalKb: 8_192_000,
        memUsedKb: 3_280_000 + Math.round(jitter * 9000),
        memAvailableKb: 4_912_000,
        swapTotalKb: 2_048_000,
        swapUsedKb: 128_000,
        loadAvg: [0.36, 0.31, 0.28],
        uptimeSecs: 42_180,
        netInterfaces: [
          { name: "eth0", rxBytesPerSec: 142_000, txBytesPerSec: 48_200, rxTotalBytes: 0, txTotalBytes: 0 },
        ],
        disks: [
          { filesystem: "/dev/vda1", mountPoint: "/", totalKb: 50_000_000, usedKb: 19_000_000, availableKb: 31_000_000, usePercent: 38 },
          { filesystem: "/dev/vdb1", mountPoint: "/data", totalKb: 100_000_000, usedKb: 64_000_000, availableKb: 36_000_000, usePercent: 64 },
        ],
        topProcesses: [
          { pid: 1042, command: "nginx", cpuPercent: 4.8, memPercent: 3.2 },
          { pid: 814, command: "postgres", cpuPercent: 2.9, memPercent: 10.4 },
          { pid: 192, command: "sshd", cpuPercent: 0.6, memPercent: 0.5 },
        ],
      };
    }
    return invoke("telemetry_poll", { hostId });
  },

  async sftpList(hostId: string, path: string): Promise<SftpListResult> {
    if (!isTauri()) {
      return {
        canonicalPath: path === "." ? "/home/ops" : path,
        entries: [
          { name: "deployments", path: "/home/ops/deployments", isDir: true, isSymlink: false, size: 4096, permissions: 0o755, modeDisplay: "drwxr-xr-x", modifiedAt: null },
          { name: "logs", path: "/home/ops/logs", isDir: true, isSymlink: false, size: 4096, permissions: 0o755, modeDisplay: "drwxr-xr-x", modifiedAt: null },
          { name: "docker-compose.yml", path: "/home/ops/docker-compose.yml", isDir: false, isSymlink: false, size: 4820, permissions: 0o644, modeDisplay: "-rw-r--r--", modifiedAt: null },
          { name: "release.tar.gz", path: "/home/ops/release.tar.gz", isDir: false, isSymlink: false, size: 24_810_496, permissions: 0o644, modeDisplay: "-rw-r--r--", modifiedAt: null },
        ],
      };
    }
    return invoke("sftp_list", { hostId, path });
  },

  async sftpMkdir(hostId: string, path: string): Promise<void> {
    if (!isTauri()) return;
    return invoke("sftp_mkdir", { hostId, path });
  },

  async sftpRename(hostId: string, oldPath: string, newPath: string): Promise<void> {
    if (!isTauri()) return;
    return invoke("sftp_rename", { hostId, oldPath, newPath });
  },

  async sftpReadText(hostId: string, path: string): Promise<string> {
    if (!isTauri()) {
      return previewTextFiles[path] ?? `# ${path}\n# Inline remote text editor preview\n`;
    }
    return invoke("sftp_read_text", { hostId, path });
  },

  async sftpWriteText(hostId: string, path: string, content: string): Promise<void> {
    if (!isTauri()) {
      previewTextFiles[path] = content;
      return;
    }
    return invoke("sftp_write_text", { hostId, path, content });
  },

  async sftpRemove(hostId: string, path: string, isDir: boolean): Promise<void> {
    if (!isTauri()) return;
    return invoke("sftp_remove", { hostId, path, isDir });
  },

  async sftpUpload(hostId: string, localPath: string, remotePath: string, resume: boolean): Promise<TransferProgress> {
    return invoke("sftp_upload", { hostId, localPath, remotePath, resume });
  },

  async sftpDownload(hostId: string, remotePath: string, localPath: string, resume: boolean): Promise<TransferProgress> {
    return invoke("sftp_download", { hostId, remotePath, localPath, resume });
  },

  async sftpCancel(transferId: string): Promise<void> {
    return invoke("sftp_cancel", { transferId });
  },

  async tunnelList(): Promise<TunnelStatus[]> {
    if (!isTauri()) return [...previewTunnels];
    return invoke("tunnel_list");
  },

  async tunnelSave(spec: TunnelSpec): Promise<void> {
    if (!isTauri()) {
      previewTunnels = [
        ...previewTunnels,
        { spec, active: false, boundPort: null, activeConnections: 0, bytesUp: 0, bytesDown: 0 },
      ];
      return;
    }
    return invoke("tunnel_save", { spec });
  },

  async tunnelDelete(tunnelId: string): Promise<void> {
    if (!isTauri()) {
      previewTunnels = previewTunnels.filter((t) => t.spec.id !== tunnelId);
      return;
    }
    return invoke("tunnel_delete", { tunnelId });
  },

  async tunnelStart(spec: TunnelSpec): Promise<TunnelStatus> {
    if (!isTauri()) {
      previewTunnels = previewTunnels.map((t) =>
        t.spec.id === spec.id ? { ...t, active: true, boundPort: spec.localPort } : t,
      );
      return previewTunnels.find((t) => t.spec.id === spec.id)!;
    }
    return invoke("tunnel_start", { spec });
  },

  async tunnelStop(tunnelId: string): Promise<void> {
    if (!isTauri()) {
      previewTunnels = previewTunnels.map((t) =>
        t.spec.id === tunnelId ? { ...t, active: false, boundPort: null } : t,
      );
      return;
    }
    return invoke("tunnel_stop", { tunnelId });
  },

  async batchAssess(command: string): Promise<CommandAssessment> {
    if (!isTauri()) {
      if (command.includes("rm -rf /") || command.includes("mkfs")) {
        return { level: "critical", reason: "Destructive command", confirmToken: "demo" };
      }
      return { level: "safe", reason: null, confirmToken: null };
    }
    return invoke("batch_assess", { command });
  },

  async batchRun(req: BatchRequest): Promise<BatchHostResult[]> {
    if (!isTauri()) {
      return req.hostIds.map((hid) => ({
        hostId: hid,
        hostName: previewHosts.find((h) => h.id === hid)?.name ?? hid,
        status: "success",
        exitCode: 0,
        stdout: "Linux prod-node 6.12.0 aarch64 GNU/Linux\n",
        stderr: "",
        durationMs: 92,
        error: null,
      }));
    }
    return invoke("batch_run", { req });
  },

  async auditList(): Promise<AuditSessionMeta[]> {
    if (!isTauri()) {
      return [
        {
          id: "aud-1",
          hostId: "22222222-2222-4222-8222-222222222222",
          hostName: "prod-linux-01",
          startedAt: new Date(Date.now() - 3600_000).toISOString(),
          endedAt: new Date(Date.now() - 3540_000).toISOString(),
          width: 120,
          height: 32,
          filePath: "/recordings/prod.cast",
          sizeBytes: 18420,
          durationSecs: 60.4,
        },
      ];
    }
    return invoke("audit_list");
  },

  async auditRead(filePath: string): Promise<CastRecording> {
    if (!isTauri()) {
      return {
        header: { version: 2, width: 120, height: 32, timestamp: Math.floor(Date.now() / 1000) },
        events: [{ time: 0.1, eventType: "o", data: "ops@prod:~$ uptime\r\n 16:30:00 up 12 days\r\n" }],
      };
    }
    return invoke("audit_read", { filePath });
  },

  async auditDelete(sessionId: string): Promise<void> {
    if (!isTauri()) return;
    return invoke("audit_delete", { sessionId });
  },

  async knownHostsList(): Promise<KnownHostRecord[]> {
    if (!isTauri()) {
      return [
        {
          host: "127.0.0.1",
          port: 2222,
          keyType: "ssh-ed25519",
          fingerprint: "SHA256:4bT7nXy2KdP9qR6mW1vL8sC3fH5jG0aZ7eU9oI2pQ4A",
          firstSeenAt: new Date().toISOString(),
          lastSeenAt: new Date().toISOString(),
        },
      ];
    }
    return invoke("known_hosts_list");
  },

  async knownHostsTrust(host: string, port: number, keyType: string, fingerprint: string): Promise<void> {
    if (!isTauri()) return;
    return invoke("known_hosts_trust", { host, port, keyType, fingerprint });
  },

  async knownHostsRemove(host: string, port: number, keyType: string): Promise<void> {
    if (!isTauri()) return;
    return invoke("known_hosts_remove", { host, port, keyType });
  },

  async onPtyData(cb: (payload: { ptyId: string; dataB64: string }) => void): Promise<UnlistenFn> {
    if (!isTauri()) return () => {};
    return listen("pty-data", (ev) => cb(ev.payload as { ptyId: string; dataB64: string }));
  },

  async onPtyClosed(cb: (payload: { ptyId: string; exitCode: number | null }) => void): Promise<UnlistenFn> {
    if (!isTauri()) return () => {};
    return listen("pty-closed", (ev) => cb(ev.payload as { ptyId: string; exitCode: number | null }));
  },

  async onSftpProgress(cb: (payload: TransferProgress) => void): Promise<UnlistenFn> {
    if (!isTauri()) return () => {};
    return listen("sftp-progress", (ev) => cb(ev.payload as TransferProgress));
  },

  async onBatchProgress(cb: (payload: BatchHostResult) => void): Promise<UnlistenFn> {
    if (!isTauri()) return () => {};
    return listen("batch-progress", (ev) => cb(ev.payload as BatchHostResult));
  },
};

export function decodeBase64ToBytes(b64: string): Uint8Array {
  const raw = atob(b64);
  const arr = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) arr[i] = raw.charCodeAt(i);
  return arr;
}
