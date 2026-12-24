export type Locale = "zh_cn" | "en_us";
export type ThemeModeSetting = "light" | "dark" | "system";
export type AccentPreset = "indigo_slate" | "cyber_cyan" | "emerald_ops" | "amber_term";
export type UiDensity = "comfortable" | "compact";
export type CursorStyleSetting = "block" | "beam" | "underline";
export type TerminalColorScheme =
  | "kite_dark"
  | "tokyo_night"
  | "catppuccin_mocha"
  | "solarized_light";
export type GuardStrictness = "standard" | "strict";
export type AuthKind = "password" | "private_key";
export type ProtocolKind = "ssh" | "sftp" | "vnc" | "rdp" | "telnet" | "local";

export interface AppSettings {
  general: {
    locale: Locale;
    themeMode: ThemeModeSetting;
    accent: AccentPreset;
    density: UiDensity;
    autoCheckUpdates: boolean;
    skippedUpdateVersion: string | null;
  };
  terminal: {
    fontFamily: string;
    fontSize: number;
    lineHeight: number;
    cursorStyle: CursorStyleSetting;
    cursorBlink: boolean;
    colorScheme: TerminalColorScheme;
    scrollbackLines: number;
    copyOnSelect: boolean;
  };
  security: {
    autoLockMinutes: number;
    defaultRecordAudit: boolean;
    guardStrictness: GuardStrictness;
  };
  ssh: {
    connectTimeoutSecs: number;
    keepaliveIntervalSecs: number;
    telemetryIntervalSecs: number;
    showTelemetryOnConnect: boolean;
    defaultBatchConcurrency: number;
    defaultBatchTimeoutSecs: number;
  };
  sftp: {
    defaultDownloadDir: string;
    resumeByDefault: boolean;
    showHiddenFiles: boolean;
    chunkSizeKib: number;
  };
}

export type VaultStatus =
  | { state: "uninitialized" }
  | { state: "locked"; keychainAvailable: boolean }
  | { state: "unlocked"; keychainEnabled: boolean };

export interface VaultOverview {
  status: VaultStatus;
  hasMasterPassword: boolean;
}

export interface StorageInfo {
  dbPath: string;
  auditDir: string;
  auditCount: number;
  auditBytes: number;
}

export interface HostProfile {
  id: string;
  name: string;
  groupName: string;
  tags: string[];
  protocol: ProtocolKind;
  hostname: string;
  port: number;
  username: string;
  authKind: AuthKind;
  jumpHostId: string | null;
  recordAudit: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface CreateHostInput {
  name: string;
  groupName: string;
  tags: string[];
  protocol: ProtocolKind;
  hostname: string;
  port: number;
  username: string;
  authKind: AuthKind;
  password: string | null;
  privateKeyPem: string | null;
  passphrase: string | null;
  jumpHostId: string | null;
  recordAudit: boolean;
}

export interface UpdateHostInput extends CreateHostInput {
  id: string;
}

export interface SessionInfo {
  sessionId: string;
  hostId: string;
  hostName: string;
  status: "connecting" | "connected" | "disconnected";
  connectedAt: string;
  jumpHops: string[];
}

export interface PtySummary {
  ptyId: string;
  hostId: string;
  cols: number;
  rows: number;
  auditSessionId: string | null;
}

export interface VncSessionInfo {
  sessionId: string;
  wsUrl: string;
  password: string;
  viaJump: boolean;
}

export interface ProtocolProbeResult {
  reachable: boolean;
  latencyMs: number;
  endpoint: string;
  detail: string;
}

export interface ExternalDesktopLaunch {
  endpoint: string;
  tunnelId: string | null;
  launcher: string;
}

export interface NetInterfaceRate {
  name: string;
  rxBytesPerSec: number;
  txBytesPerSec: number;
  rxTotalBytes: number;
  txTotalBytes: number;
}

export interface DiskUsage {
  filesystem: string;
  mountPoint: string;
  totalKb: number;
  usedKb: number;
  availableKb: number;
  usePercent: number;
}

export interface ProcessInfo {
  pid: number;
  command: string;
  cpuPercent: number;
  memPercent: number;
}

export interface TelemetrySnapshot {
  timestampMs: number;
  cpuPercent: number;
  cpuUser: number;
  cpuSystem: number;
  cpuIowait: number;
  memTotalKb: number;
  memUsedKb: number;
  memAvailableKb: number;
  swapTotalKb: number;
  swapUsedKb: number;
  loadAvg: [number, number, number];
  uptimeSecs: number;
  netInterfaces: NetInterfaceRate[];
  disks: DiskUsage[];
  topProcesses: ProcessInfo[];
}

export interface SftpEntry {
  name: string;
  path: string;
  isDir: boolean;
  isSymlink: boolean;
  size: number;
  permissions: number;
  modeDisplay: string;
  modifiedAt: number | null;
}

export interface SftpListResult {
  canonicalPath: string;
  entries: SftpEntry[];
}

export type TransferState =
  | { status: "pending" }
  | { status: "running" }
  | { status: "completed" }
  | { status: "cancelled" }
  | { status: "failed"; error: string };

export interface TransferProgress {
  transferId: string;
  hostId: string;
  direction: "upload" | "download";
  localPath: string;
  remotePath: string;
  bytesDone: number;
  totalBytes: number;
  speedBps: number;
  etaSecs: number | null;
  resumedFrom: number;
  state: TransferState;
}

export interface TunnelSpec {
  id: string;
  hostId: string;
  name: string;
  localAddr: string;
  localPort: number;
  remoteHost: string;
  remotePort: number;
}

export interface TunnelStatus {
  spec: TunnelSpec;
  active: boolean;
  boundPort: number | null;
  activeConnections: number;
  bytesUp: number;
  bytesDown: number;
}

export interface CommandAssessment {
  level: "safe" | "caution" | "critical";
  reason: string | null;
  confirmToken: string | null;
}

export interface BatchRequest {
  hostIds: string[];
  command: string;
  maxConcurrency: number;
  timeoutSecs: number;
  confirmToken: string | null;
}

export interface BatchHostResult {
  hostId: string;
  hostName: string;
  status: "pending" | "running" | "success" | "failed" | "timed_out";
  exitCode: number | null;
  stdout: string;
  stderr: string;
  durationMs: number;
  error: string | null;
}

export interface AuditSessionMeta {
  id: string;
  hostId: string;
  hostName: string;
  startedAt: string;
  endedAt: string | null;
  width: number;
  height: number;
  filePath: string;
  sizeBytes: number;
  durationSecs: number;
}

export interface CastHeader {
  version: number;
  width: number;
  height: number;
  timestamp: number;
  title?: string;
}

export interface CastEvent {
  time: number;
  eventType: string;
  data: string;
}

export interface CastRecording {
  header: CastHeader;
  events: CastEvent[];
}

export interface KnownHostRecord {
  host: string;
  port: number;
  keyType: string;
  fingerprint: string;
  firstSeenAt: string;
  lastSeenAt: string;
}

export interface HostKeyPrompt {
  isMismatch: boolean;
  host: string;
  port: number;
  keyType: string;
  fingerprint: string;
  expectedFingerprint?: string;
  retryHostId: string;
}

export interface CommandSnippet {
  id: string;
  name: string;
  command: string;
  category: string;
  autoEnter: boolean;
}

export interface SshConfigImportResult {
  sourcePath: string;
  imported: HostProfile[];
  skipped: number;
  needsCredentials: string[];
}

export type PlatformOs =
  | "macos"
  | "windows"
  | "linux"
  | "ios"
  | "android"
  | "harmonyos"
  | "web";

export type PlatformFormFactor = "desktop" | "tablet" | "mobile";

export interface PlatformCapabilities {
  os: PlatformOs;
  formFactor: PlatformFormFactor;
  sshCore: boolean;
  sftpStreaming: boolean;
  localPty: boolean;
  rdpExternalLauncher: boolean;
  vncEmbeddedBridge: boolean;
  osKeychain: boolean;
  windowVibrancy: boolean;
  sshConfigImport: boolean;
  notes: string[];
}

export interface SyncScope {
  includeHosts: boolean;
  includeSnippets: boolean;
  includeTunnels: boolean;
  includeSettings: boolean;
  includeKnownHosts: boolean;
  includeCredentials: boolean;
}

export type SyncConflictPolicy = "keep_local" | "prefer_incoming" | "keep_both";

export interface SyncConflictItem {
  entityType: string;
  id: string;
  name: string;
  localUpdatedAt: string;
  incomingUpdatedAt: string;
  changedFields: string[];
}

export interface SyncPreviewReport {
  formatVersion: number;
  sourceDevice: string;
  sourceOs: PlatformOs;
  exportedAt: string;
  hasEncryptedCredentials: boolean;
  credentialsUnlocked: boolean;
  hostsToAdd: number;
  hostsUnchanged: number;
  hostConflicts: SyncConflictItem[];
  snippetsToAdd: number;
  tunnelsToAdd: number;
  knownHostsToAdd: number;
  willUpdateSettings: boolean;
}

export interface SyncApplyResult {
  hostsAdded: number;
  hostsUpdated: number;
  hostsKeptBoth: number;
  hostsSkipped: number;
  credentialsRestored: number;
  snippetsMerged: number;
  tunnelsMerged: number;
  knownHostsMerged: number;
  settingsUpdated: boolean;
}

export interface RdpLaunchOptions {
  fullscreen: boolean;
  width: number | null;
  height: number | null;
  clipboard: boolean;
  audio: boolean;
}

export interface ApiErrorShape {
  code?: string;
  message?: string;
  details?: Record<string, unknown>;
}
