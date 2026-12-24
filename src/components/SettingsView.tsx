import { useEffect, useState } from "react";
import { open as openFileDialog, save as saveFileDialog } from "@tauri-apps/plugin-dialog";
import {
  CheckCircle2,
  Download,
  ExternalLink,
  FolderOpen,
  HardDrive,
  Info,
  Keyboard,
  KeyRound,
  Palette,
  RefreshCw,
  RotateCcw,
  Server,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Smartphone,
  Terminal,
  Trash2,
  Upload,
} from "lucide-react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { Slider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import { api, DEFAULT_SETTINGS, isTauri } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import { TERMINAL_THEMES } from "@/lib/terminal-themes";
import type { UpdateCandidate } from "@/lib/updater";
import { formatBytes } from "@/lib/utils";
import type {
  AccentPreset,
  ApiErrorShape,
  AppSettings,
  CursorStyleSetting,
  GuardStrictness,
  Locale,
  PlatformCapabilities,
  StorageInfo,
  SyncConflictPolicy,
  SyncPreviewReport,
  SyncScope,
  TerminalColorScheme,
  ThemeModeSetting,
  UiDensity,
} from "@/types";

type SettingsTab =
  | "general"
  | "terminal"
  | "ssh"
  | "sftp"
  | "security"
  | "sync"
  | "shortcuts"
  | "storage";

interface SettingsViewProps {
  settings: AppSettings;
  hasMasterPassword: boolean;
  capabilities: PlatformCapabilities;
  appVersion: string;
  updateCandidate: UpdateCandidate | null;
  checkingUpdate: boolean;
  t: Dict;
  onChange: (next: AppSettings) => void;
  onVaultChanged: () => void;
  onHostsChanged: () => void;
  onCheckUpdate: () => void;
  onOpenUpdateDialog: () => void;
}

const ACCENTS: { id: AccentPreset; label: string; dot: string }[] = [
  { id: "indigo_slate", label: "Apple Blue", dot: "bg-[#0066d6]" },
  { id: "cyber_cyan", label: "Graphite", dot: "bg-zinc-600 dark:bg-zinc-300" },
  { id: "emerald_ops", label: "Sage", dot: "bg-emerald-600" },
  { id: "amber_term", label: "Amber", dot: "bg-amber-600" },
];

const SCHEMES: { id: TerminalColorScheme; label: string }[] = [
  { id: "kite_dark", label: "Graphite Dark" },
  { id: "tokyo_night", label: "Tokyo Night" },
  { id: "catppuccin_mocha", label: "Catppuccin" },
  { id: "solarized_light", label: "Solarized Light" },
];

export function SettingsView({
  settings,
  hasMasterPassword,
  capabilities,
  appVersion,
  updateCandidate,
  checkingUpdate,
  t,
  onChange,
  onVaultChanged,
  onHostsChanged,
  onCheckUpdate,
  onOpenUpdateDialog,
}: SettingsViewProps) {
  const [tab, setTab] = useState<SettingsTab>("general");
  const [storage, setStorage] = useState<StorageInfo | null>(null);
  const [currPw, setCurrPw] = useState("");
  const [newPw, setNewPw] = useState("");
  const [savingPw, setSavingPw] = useState(false);
  const [importing, setImporting] = useState(false);

  // Local-First Sync State
  const [syncScope, setSyncScope] = useState<SyncScope>({
    includeHosts: true,
    includeSnippets: true,
    includeTunnels: true,
    includeSettings: false,
    includeKnownHosts: false,
    includeCredentials: false,
  });
  const [exportPass, setExportPass] = useState("");
  const [importPath, setImportPath] = useState<string | null>(null);
  const [importPass, setImportPass] = useState("");
  const [preview, setPreview] = useState<SyncPreviewReport | null>(null);
  const [conflictPolicy, setConflictPolicy] = useState<SyncConflictPolicy>("keep_local");
  const [syncBusy, setSyncBusy] = useState(false);

  async function loadStorage() {
    try {
      setStorage(await api.storageInfo());
    } catch {
      // ignore
    }
  }

  useEffect(() => {
    void loadStorage();
  }, []);

  function patch(updater: (draft: AppSettings) => void) {
    const next = structuredClone(settings);
    updater(next);
    onChange(next);
  }

  async function handleSavePassword(e: React.FormEvent) {
    e.preventDefault();
    setSavingPw(true);
    try {
      await api.vaultChangePassword(hasMasterPassword ? currPw : "", newPw);
      setCurrPw("");
      setNewPw("");
      toast.success("Master Password saved");
      onVaultChanged();
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setSavingPw(false);
    }
  }

  async function handleImportSshConfig() {
    setImporting(true);
    try {
      const res = await api.sshConfigImport();
      const extra =
        res.needsCredentials.length > 0
          ? ` · needs credentials: ${res.needsCredentials.join(", ")}`
          : "";
      toast.success(
        `${res.sourcePath}: +${res.imported.length} imported (${res.skipped} skipped)${extra}`,
      );
      onHostsChanged();
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setImporting(false);
    }
  }

  async function handleExportHosts() {
    if (!isTauri()) {
      toast.info("Export uses native Save dialog in desktop app");
      return;
    }
    const dest = await saveFileDialog({
      defaultPath: "kitessh-connections.json",
      filters: [{ name: "JSON", extensions: ["json"] }],
    });
    if (!dest) return;
    try {
      const count = await api.hostsExportJson(dest);
      toast.success(`Exported ${count} connections → ${dest}`);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function handlePickDownloadDir() {
    if (!isTauri()) {
      toast.info("Folder picker runs in native desktop app");
      return;
    }
    const picked = await openFileDialog({
      directory: true,
      multiple: false,
      defaultPath: settings.sftp.defaultDownloadDir,
    });
    if (picked && typeof picked === "string") {
      patch((d) => (d.sftp.defaultDownloadDir = picked));
    }
  }

  async function handleExportSyncBundle() {
    if (syncScope.includeCredentials && exportPass.length < 12) {
      toast.error(t.syncPassphrasePlaceholder);
      return;
    }
    if (!isTauri()) {
      toast.info("Sync export writes a local .json file in the native app");
      return;
    }
    const dest = await saveFileDialog({
      defaultPath: "kitessh-sync-bundle.json",
      filters: [{ name: "KiteSSH Sync Bundle", extensions: ["json"] }],
    });
    if (!dest) return;
    setSyncBusy(true);
    try {
      await api.syncExportFile(dest, syncScope, syncScope.includeCredentials ? exportPass : null);
      setExportPass("");
      toast.success(`Saved sync bundle → ${dest}`);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setSyncBusy(false);
    }
  }

  async function handlePreviewSyncBundle(existingPath?: string) {
    let source = existingPath ?? importPath;
    if (!existingPath) {
      if (!isTauri()) {
        source = "preview-bundle.json";
      } else {
        const picked = await openFileDialog({
          multiple: false,
          directory: false,
          filters: [{ name: "KiteSSH Sync Bundle", extensions: ["json"] }],
        });
        if (!picked || typeof picked !== "string") return;
        source = picked;
      }
      setImportPath(source);
    }
    if (!source) return;
    setSyncBusy(true);
    try {
      const report = await api.syncPreviewFile(source, importPass.trim() ? importPass : null);
      setPreview(report);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setSyncBusy(false);
    }
  }

  async function handleApplySyncBundle() {
    if (!importPath) return;
    setSyncBusy(true);
    try {
      const res = await api.syncApplyFile(
        importPath,
        conflictPolicy,
        importPass.trim() ? importPass : null,
      );
      toast.success(
        `Merged: +${res.hostsAdded} added, ${res.hostsUpdated} updated, ${res.hostsKeptBoth} kept both, ${res.credentialsRestored} creds restored`,
      );
      setPreview(null);
      setImportPass("");
      onHostsChanged();
      if (res.settingsUpdated) {
        const fresh = await api.settingsLoad();
        onChange(fresh);
      }
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setSyncBusy(false);
    }
  }

  const navItems: {
    id: SettingsTab;
    label: string;
    icon: React.ComponentType<{ className?: string }>;
  }[] = [
    { id: "general", label: t.secGeneral, icon: Palette },
    { id: "terminal", label: t.secTerminal, icon: Terminal },
    { id: "ssh", label: t.secSsh, icon: Server },
    { id: "sftp", label: t.secSftp, icon: FolderOpen },
    { id: "security", label: t.secSecurity, icon: Shield },
    { id: "sync", label: t.secSync, icon: Smartphone },
    { id: "shortcuts", label: t.secShortcuts, icon: Keyboard },
    { id: "storage", label: t.secStorage, icon: HardDrive },
  ];

  const shortcuts: { keys: string; label: string }[] = [
    { keys: "⌘ K", label: `${t.quickConnect} / ${t.searchPlaceholder}` },
    { keys: "⌘ ,", label: t.settingsTitle },
    { keys: "⌘ B", label: t.toggleSidebar },
    { keys: "⌘ N", label: t.addServer },
    { keys: "⌘ T", label: t.localShell },
    { keys: "⌘ W", label: t.shortcutCloseTab },
    { keys: "⌘ F", label: t.termSearch },
    { keys: "⌘ J", label: t.snippets },
    { keys: "⌘ 1 – 9", label: t.shortcutSwitchTab },
  ];

  const capRows: { label: string; ok: boolean }[] = [
    { label: "SSH Core (russh)", ok: capabilities.sshCore },
    { label: "Streaming SFTP", ok: capabilities.sftpStreaming },
    { label: "Local Shell PTY", ok: capabilities.localPty },
    { label: "External RDP Launcher", ok: capabilities.rdpExternalLauncher },
    { label: "Embedded VNC Bridge", ok: capabilities.vncEmbeddedBridge },
    { label: "OS Keychain", ok: capabilities.osKeychain },
    { label: "OS Window Vibrancy", ok: capabilities.windowVibrancy },
    { label: "~/.ssh/config Import", ok: capabilities.sshConfigImport },
  ];

  return (
    <div className="flex h-full flex-col md:flex-row">
      {/* Responsive Settings Nav: horizontal pill bar on narrow screens, clean 216px rail on md+ */}
      <div className="shrink-0 border-b border-border bg-sidebar/35 px-3 py-2.5 md:w-56 md:border-r md:border-b-0 md:p-4">
        <div className="mb-2.5 hidden px-2.5 text-sm font-semibold tracking-tight md:block">
          {t.settingsTitle}
        </div>
        <nav
          aria-label={t.settingsTitle}
          className="flex gap-1 overflow-x-auto md:flex-col md:space-y-0.5 md:overflow-visible"
        >
          {navItems.map((item) => {
            const Icon = item.icon;
            const active = tab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                aria-current={active ? "page" : undefined}
                onClick={() => setTab(item.id)}
                className={`flex shrink-0 items-center gap-2.5 rounded-lg px-3 py-2 text-xs font-medium transition-colors cursor-pointer md:w-full ${
                  active
                    ? "bg-card text-foreground shadow-2xs ring-1 ring-border"
                    : "text-muted-foreground hover:bg-accent hover:text-foreground"
                }`}
              >
                <Icon className="size-3.5 shrink-0" />
                <span className="truncate">{item.label}</span>
              </button>
            );
          })}
        </nav>
      </div>

      <ScrollArea className="min-h-0 flex-1">
        <div className="mx-auto max-w-4xl space-y-5 p-4 sm:p-6 lg:p-8">
          {tab === "general" && (
            <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
              <Card>
                <CardHeader>
                  <CardTitle>{t.secGeneral}</CardTitle>
                </CardHeader>
                <CardContent className="space-y-4">
                  <SettingRow title={t.setLang}>
                    <Select
                      value={settings.general.locale}
                      onValueChange={(v) => patch((d) => (d.general.locale = v as Locale))}
                    >
                      <SelectTrigger className="w-40">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="zh_cn">简体中文</SelectItem>
                        <SelectItem value="en_us">English</SelectItem>
                      </SelectContent>
                    </Select>
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setTheme}>
                    <Select
                      value={settings.general.themeMode}
                      onValueChange={(v) =>
                        patch((d) => (d.general.themeMode = v as ThemeModeSetting))
                      }
                    >
                      <SelectTrigger className="w-40">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="light">{t.themeLight}</SelectItem>
                        <SelectItem value="dark">{t.themeDark}</SelectItem>
                        <SelectItem value="system">{t.themeSystem}</SelectItem>
                      </SelectContent>
                    </Select>
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setDensity}>
                    <Select
                      value={settings.general.density}
                      onValueChange={(v) => patch((d) => (d.general.density = v as UiDensity))}
                    >
                      <SelectTrigger className="w-40">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="comfortable">{t.densityComfortable}</SelectItem>
                        <SelectItem value="compact">{t.densityCompact}</SelectItem>
                      </SelectContent>
                    </Select>
                  </SettingRow>
                </CardContent>
              </Card>

              <Card>
                <CardHeader>
                  <CardTitle>{t.setAccent}</CardTitle>
                </CardHeader>
                <CardContent>
                  <div className="grid grid-cols-2 gap-2.5">
                    {ACCENTS.map((a) => {
                      const active = settings.general.accent === a.id;
                      return (
                        <button
                          key={a.id}
                          type="button"
                          onClick={() => patch((d) => (d.general.accent = a.id))}
                          className={`flex items-center gap-2.5 rounded-lg border px-3 py-2.5 text-xs font-medium transition-colors cursor-pointer ${
                            active
                              ? "border-primary bg-primary/10 text-foreground"
                              : "border-border text-foreground hover:bg-accent"
                          }`}
                        >
                          <span className={`size-3 rounded-full ${a.dot}`} />
                          <span className="truncate">{a.label}</span>
                        </button>
                      );
                    })}
                  </div>
                </CardContent>
              </Card>
            </div>
          )}

          {tab === "terminal" && (
            <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
              <Card>
                <CardHeader>
                  <CardTitle>{t.secTerminal}</CardTitle>
                </CardHeader>
                <CardContent className="space-y-4">
                  <SettingRow title={t.setFontFamily}>
                    <Select
                      value={settings.terminal.fontFamily}
                      onValueChange={(v) => patch((d) => (d.terminal.fontFamily = v))}
                    >
                      <SelectTrigger className="w-44 font-mono text-xs">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="SF Mono">SF Mono</SelectItem>
                        <SelectItem value="JetBrains Mono">JetBrains Mono</SelectItem>
                        <SelectItem value="Menlo">Menlo</SelectItem>
                        <SelectItem value="Monaco">Monaco</SelectItem>
                      </SelectContent>
                    </Select>
                  </SettingRow>
                  <Separator />
                  <SettingRow title={`${t.setFontSize} (${settings.terminal.fontSize}px)`}>
                    <div className="w-40">
                      <Slider
                        min={11}
                        max={20}
                        step={0.5}
                        value={[settings.terminal.fontSize]}
                        onValueChange={([v]) => patch((d) => (d.terminal.fontSize = v))}
                      />
                    </div>
                  </SettingRow>
                  <Separator />
                  <SettingRow
                    title={`${t.setLineHeight} (${settings.terminal.lineHeight.toFixed(2)})`}
                  >
                    <div className="w-40">
                      <Slider
                        min={1.1}
                        max={1.7}
                        step={0.05}
                        value={[settings.terminal.lineHeight]}
                        onValueChange={([v]) => patch((d) => (d.terminal.lineHeight = v))}
                      />
                    </div>
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setScrollback}>
                    <Select
                      value={String(settings.terminal.scrollbackLines)}
                      onValueChange={(v) => patch((d) => (d.terminal.scrollbackLines = Number(v)))}
                    >
                      <SelectTrigger className="w-36 font-mono">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="2000">2,000</SelectItem>
                        <SelectItem value="5000">5,000</SelectItem>
                        <SelectItem value="10000">10,000</SelectItem>
                        <SelectItem value="50000">50,000</SelectItem>
                      </SelectContent>
                    </Select>
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setCursorStyle}>
                    <Select
                      value={settings.terminal.cursorStyle}
                      onValueChange={(v) =>
                        patch((d) => (d.terminal.cursorStyle = v as CursorStyleSetting))
                      }
                    >
                      <SelectTrigger className="w-36">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="beam">Beam</SelectItem>
                        <SelectItem value="block">Block</SelectItem>
                        <SelectItem value="underline">Underline</SelectItem>
                      </SelectContent>
                    </Select>
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setCursorBlink}>
                    <Switch
                      checked={settings.terminal.cursorBlink}
                      onCheckedChange={(v) => patch((d) => (d.terminal.cursorBlink = v))}
                    />
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setCopyOnSelect}>
                    <Switch
                      checked={settings.terminal.copyOnSelect}
                      onCheckedChange={(v) => patch((d) => (d.terminal.copyOnSelect = v))}
                    />
                  </SettingRow>
                </CardContent>
              </Card>

              <Card>
                <CardHeader>
                  <CardTitle>{t.setColorScheme}</CardTitle>
                </CardHeader>
                <CardContent>
                  <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-1">
                    {SCHEMES.map((sc) => {
                      const theme = TERMINAL_THEMES[sc.id];
                      const active = settings.terminal.colorScheme === sc.id;
                      return (
                        <button
                          key={sc.id}
                          type="button"
                          onClick={() => patch((d) => (d.terminal.colorScheme = sc.id))}
                          className={`rounded-xl border p-3 text-left transition-all cursor-pointer ${
                            active ? "border-primary ring-2 ring-primary/30" : "border-border"
                          }`}
                          style={{ backgroundColor: theme.background }}
                        >
                          <div
                            className="mb-1 text-xs font-medium"
                            style={{ color: theme.foreground }}
                          >
                            {sc.label}
                          </div>
                          <div className="font-mono text-[11px]" style={{ color: theme.green }}>
                            ops@host:~$ <span style={{ color: theme.foreground }}>ls -la</span>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                </CardContent>
              </Card>
            </div>
          )}

          {tab === "ssh" && (
            <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
              <Card>
                <CardHeader>
                  <CardTitle>{t.secSsh}</CardTitle>
                </CardHeader>
                <CardContent className="space-y-4">
                  <SettingRow title={t.setConnectTimeout}>
                    <Input
                      type="number"
                      min={3}
                      max={120}
                      className="w-24 font-mono"
                      value={settings.ssh.connectTimeoutSecs}
                      onChange={(e) =>
                        patch((d) => (d.ssh.connectTimeoutSecs = Number(e.target.value) || 15))
                      }
                    />
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setKeepalive}>
                    <Input
                      type="number"
                      min={0}
                      max={300}
                      className="w-24 font-mono"
                      value={settings.ssh.keepaliveIntervalSecs}
                      onChange={(e) =>
                        patch(
                          (d) => (d.ssh.keepaliveIntervalSecs = Math.max(0, Number(e.target.value))),
                        )
                      }
                    />
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setTelemetryInt}>
                    <Select
                      value={String(settings.ssh.telemetryIntervalSecs)}
                      onValueChange={(v) => patch((d) => (d.ssh.telemetryIntervalSecs = Number(v)))}
                    >
                      <SelectTrigger className="w-24 font-mono">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="1">1s</SelectItem>
                        <SelectItem value="2">2s</SelectItem>
                        <SelectItem value="5">5s</SelectItem>
                        <SelectItem value="10">10s</SelectItem>
                      </SelectContent>
                    </Select>
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setAutoTelemetry}>
                    <Switch
                      checked={settings.ssh.showTelemetryOnConnect}
                      onCheckedChange={(v) => patch((d) => (d.ssh.showTelemetryOnConnect = v))}
                    />
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setBatchConc}>
                    <Input
                      type="number"
                      className="w-24 font-mono"
                      value={settings.ssh.defaultBatchConcurrency}
                      onChange={(e) =>
                        patch(
                          (d) =>
                            (d.ssh.defaultBatchConcurrency = Math.max(
                              1,
                              Number(e.target.value) || 5,
                            )),
                        )
                      }
                    />
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.setBatchTimeout}>
                    <Input
                      type="number"
                      className="w-24 font-mono"
                      value={settings.ssh.defaultBatchTimeoutSecs}
                      onChange={(e) =>
                        patch(
                          (d) =>
                            (d.ssh.defaultBatchTimeoutSecs = Math.max(
                              5,
                              Number(e.target.value) || 15,
                            )),
                        )
                      }
                    />
                  </SettingRow>
                </CardContent>
              </Card>

              <Card>
                <CardHeader>
                  <CardTitle>{t.importSshConfig}</CardTitle>
                </CardHeader>
                <CardContent className="space-y-4">
                  <SettingRow
                    title={t.importSshConfig}
                    desc="Reads explicit IdentityFile & ProxyJump; never plants placeholder passwords"
                  >
                    <Button
                      size="sm"
                      variant="outline"
                      disabled={importing || (isTauri() && !capabilities.sshConfigImport)}
                      onClick={() => void handleImportSshConfig()}
                    >
                      <Download className="size-3.5" />
                      {t.importSshConfig}
                    </Button>
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.exportHosts} desc="Metadata JSON only (no secrets)">
                    <Button size="sm" variant="outline" onClick={() => void handleExportHosts()}>
                      <Upload className="size-3.5" />
                      {t.exportHosts}
                    </Button>
                  </SettingRow>
                </CardContent>
              </Card>
            </div>
          )}

          {tab === "sftp" && (
            <Card>
              <CardHeader>
                <CardTitle>{t.secSftp}</CardTitle>
              </CardHeader>
              <CardContent className="space-y-4">
                <div className="space-y-2">
                  <div className="text-[13px] font-medium">{t.setDownloadDir}</div>
                  <div className="flex items-center gap-2">
                    <Input
                      className="flex-1 font-mono text-xs"
                      value={settings.sftp.defaultDownloadDir}
                      onChange={(e) => patch((d) => (d.sftp.defaultDownloadDir = e.target.value))}
                    />
                    <Button size="sm" variant="outline" onClick={() => void handlePickDownloadDir()}>
                      {t.chooseFolder}
                    </Button>
                    <Button
                      size="icon-sm"
                      variant="ghost"
                      title={t.openFolder}
                      onClick={() => void api.revealLocalPath(settings.sftp.defaultDownloadDir)}
                    >
                      <ExternalLink className="size-3.5" />
                    </Button>
                  </div>
                </div>
                <Separator />
                <SettingRow title={t.setResumeDefault}>
                  <Switch
                    checked={settings.sftp.resumeByDefault}
                    onCheckedChange={(v) => patch((d) => (d.sftp.resumeByDefault = v))}
                  />
                </SettingRow>
                <Separator />
                <SettingRow title={t.setShowHidden}>
                  <Switch
                    checked={settings.sftp.showHiddenFiles}
                    onCheckedChange={(v) => patch((d) => (d.sftp.showHiddenFiles = v))}
                  />
                </SettingRow>
                <Separator />
                <SettingRow title={t.setChunkSize}>
                  <Select
                    value={String(settings.sftp.chunkSizeKib)}
                    onValueChange={(v) => patch((d) => (d.sftp.chunkSizeKib = Number(v)))}
                  >
                    <SelectTrigger className="w-28 font-mono">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      <SelectItem value="64">64 KiB</SelectItem>
                      <SelectItem value="128">128 KiB</SelectItem>
                      <SelectItem value="256">256 KiB</SelectItem>
                    </SelectContent>
                  </Select>
                </SettingRow>
              </CardContent>
            </Card>
          )}

          {tab === "security" && (
            <div className="space-y-5">
              {/* Honest Vault Encryption State Banner */}
              <div
                className={`flex items-start gap-3 rounded-xl border p-4 text-xs leading-relaxed ${
                  hasMasterPassword
                    ? "border-emerald-600/30 bg-emerald-500/10"
                    : "border-amber-600/35 bg-amber-500/10"
                }`}
              >
                {hasMasterPassword ? (
                  <ShieldCheck className="mt-0.5 size-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
                ) : (
                  <ShieldAlert className="mt-0.5 size-4 shrink-0 text-amber-600 dark:text-amber-400" />
                )}
                <span>{hasMasterPassword ? t.credStatusProtected : t.credStatusPasswordless}</span>
              </div>

              <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
                <Card>
                  <CardHeader>
                    <CardTitle>{t.secSecurity}</CardTitle>
                  </CardHeader>
                  <CardContent className="space-y-4">
                    <div className="space-y-2">
                      <SettingRow title={t.setDefaultAudit}>
                        <Switch
                          checked={settings.security.defaultRecordAudit}
                          onCheckedChange={(v) => patch((d) => (d.security.defaultRecordAudit = v))}
                        />
                      </SettingRow>
                      <p className="text-[11.5px] leading-relaxed text-muted-foreground">
                        {t.recordDisclosureBody}
                      </p>
                    </div>
                    <Separator />
                    <SettingRow title={t.setGuardStrict}>
                      <Select
                        value={settings.security.guardStrictness}
                        onValueChange={(v) =>
                          patch((d) => (d.security.guardStrictness = v as GuardStrictness))
                        }
                      >
                        <SelectTrigger className="w-48">
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          <SelectItem value="standard">{t.guardStandard}</SelectItem>
                          <SelectItem value="strict">{t.guardStrict}</SelectItem>
                        </SelectContent>
                      </Select>
                    </SettingRow>
                    <Separator />
                    <SettingRow title={t.setAutoLock}>
                      <Select
                        value={String(settings.security.autoLockMinutes)}
                        onValueChange={(v) =>
                          patch((d) => (d.security.autoLockMinutes = Number(v)))
                        }
                      >
                        <SelectTrigger className="w-36">
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          <SelectItem value="0">{t.never}</SelectItem>
                          <SelectItem value="5">5 min</SelectItem>
                          <SelectItem value="15">15 min</SelectItem>
                          <SelectItem value="30">30 min</SelectItem>
                        </SelectContent>
                      </Select>
                    </SettingRow>
                  </CardContent>
                </Card>

                <Card>
                  <CardHeader>
                    <CardTitle>
                      {hasMasterPassword ? t.setMasterPwRotate : t.setMasterPwEnable}
                    </CardTitle>
                  </CardHeader>
                  <CardContent>
                    <form onSubmit={handleSavePassword} className="space-y-3">
                      {hasMasterPassword && (
                        <Input
                          type="password"
                          placeholder={t.setCurrentPw}
                          value={currPw}
                          onChange={(e) => setCurrPw(e.target.value)}
                        />
                      )}
                      <Input
                        type="password"
                        placeholder={t.setNewPw}
                        value={newPw}
                        onChange={(e) => setNewPw(e.target.value)}
                      />
                      <Button type="submit" disabled={savingPw || newPw.length < 8}>
                        <KeyRound className="size-3.5" />
                        {t.setPwBtn}
                      </Button>
                    </form>
                  </CardContent>
                </Card>
              </div>
            </div>
          )}

          {tab === "sync" && (
            <div className="space-y-5">
              {/* Local-First Offline Sync */}
              <Card>
                <CardHeader>
                  <CardTitle>{t.syncTitle}</CardTitle>
                </CardHeader>
                <CardContent className="space-y-4">
                  <p className="text-xs leading-relaxed text-muted-foreground">{t.syncDesc}</p>

                  <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                    {/* Export column */}
                    <div className="space-y-3 rounded-xl border border-border bg-muted/35 p-4">
                      <div className="text-xs font-semibold">{t.syncExportBtn}</div>
                      <div className="space-y-2 text-xs">
                        {(
                          [
                            ["includeHosts", t.syncScopeHosts],
                            ["includeSnippets", t.syncScopeSnippets],
                            ["includeTunnels", t.syncScopeTunnels],
                            ["includeSettings", t.syncScopeSettings],
                            ["includeKnownHosts", t.syncScopeKnownHosts],
                            ["includeCredentials", t.syncScopeCreds],
                          ] as const
                        ).map(([key, label]) => (
                          <label
                            key={key}
                            className="flex items-center justify-between gap-2 cursor-pointer"
                          >
                            <span
                              className={
                                key === "includeCredentials"
                                  ? "font-medium text-amber-700 dark:text-amber-400"
                                  : "text-foreground"
                              }
                            >
                              {label}
                            </span>
                            <Switch
                              checked={syncScope[key]}
                              onCheckedChange={(v) =>
                                setSyncScope((prev) => ({ ...prev, [key]: v }))
                              }
                            />
                          </label>
                        ))}
                      </div>

                      {syncScope.includeCredentials && (
                        <Input
                          type="password"
                          placeholder={t.syncPassphrasePlaceholder}
                          value={exportPass}
                          onChange={(e) => setExportPass(e.target.value)}
                        />
                      )}

                      <Button
                        size="sm"
                        className="w-full"
                        disabled={
                          syncBusy || (syncScope.includeCredentials && exportPass.length < 12)
                        }
                        onClick={() => void handleExportSyncBundle()}
                      >
                        <Upload className="size-3.5" />
                        {t.syncExportBtn}
                      </Button>
                    </div>

                    {/* Import & Preview column */}
                    <div className="space-y-3 rounded-xl border border-border bg-muted/35 p-4">
                      <div className="text-xs font-semibold">{t.syncPickPreviewBtn}</div>
                      <Input
                        type="password"
                        placeholder={t.syncPassphrasePlaceholder}
                        value={importPass}
                        onChange={(e) => setImportPass(e.target.value)}
                      />
                      <div className="flex gap-2">
                        <Button
                          size="sm"
                          variant="outline"
                          className="flex-1"
                          disabled={syncBusy}
                          onClick={() => void handlePreviewSyncBundle()}
                        >
                          <Download className="size-3.5" />
                          {t.syncPickPreviewBtn}
                        </Button>
                        {importPath && (
                          <Button
                            size="icon-sm"
                            variant="ghost"
                            disabled={syncBusy}
                            onClick={() => void handlePreviewSyncBundle(importPath)}
                          >
                            <RefreshCw className="size-3.5" />
                          </Button>
                        )}
                      </div>

                      {preview && (
                        <div className="space-y-2.5 rounded-lg border border-border bg-card p-3 text-xs">
                          <div className="flex items-center justify-between gap-2">
                            <span className="font-semibold">{t.syncPreviewSummary}</span>
                            <Badge variant="outline">
                              {preview.sourceDevice} ({preview.sourceOs})
                            </Badge>
                          </div>
                          <div className="grid grid-cols-2 gap-1.5 font-mono text-[11px] text-muted-foreground">
                            <span>Hosts +{preview.hostsToAdd}</span>
                            <span>Conflicts: {preview.hostConflicts.length}</span>
                            <span>Snippets +{preview.snippetsToAdd}</span>
                            <span>Tunnels +{preview.tunnelsToAdd}</span>
                          </div>
                          {preview.hostConflicts.length > 0 && (
                            <div className="space-y-1 rounded border border-amber-500/30 bg-amber-500/10 p-2 text-[11px]">
                              {preview.hostConflicts.map((c) => (
                                <div key={c.id} className="truncate">
                                  <span className="font-medium">{c.name}</span>:{" "}
                                  {c.changedFields.join(", ")}
                                </div>
                              ))}
                            </div>
                          )}
                          <div className="space-y-1">
                            <div className="text-[11px] text-muted-foreground">
                              {t.syncConflictPolicy}
                            </div>
                            <Select
                              value={conflictPolicy}
                              onValueChange={(v) => setConflictPolicy(v as SyncConflictPolicy)}
                            >
                              <SelectTrigger className="h-8 text-xs">
                                <SelectValue />
                              </SelectTrigger>
                              <SelectContent>
                                <SelectItem value="keep_local">{t.syncKeepLocal}</SelectItem>
                                <SelectItem value="prefer_incoming">
                                  {t.syncPreferIncoming}
                                </SelectItem>
                                <SelectItem value="keep_both">{t.syncKeepBoth}</SelectItem>
                              </SelectContent>
                            </Select>
                          </div>
                          <Button
                            size="sm"
                            className="w-full"
                            disabled={syncBusy}
                            onClick={() => void handleApplySyncBundle()}
                          >
                            <CheckCircle2 className="size-3.5" />
                            {t.syncApplyBtn}
                          </Button>
                        </div>
                      )}
                    </div>
                  </div>
                </CardContent>
              </Card>

              {/* Platform Capabilities & HarmonyOS Boundary */}
              <Card>
                <CardHeader>
                  <CardTitle className="flex items-center justify-between">
                    <span>{t.platformMatrixTitle}</span>
                    <Badge variant="secondary" className="font-mono uppercase">
                      {capabilities.os} · {capabilities.formFactor}
                    </Badge>
                  </CardTitle>
                </CardHeader>
                <CardContent className="space-y-4">
                  <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                    {capRows.map((row) => (
                      <div
                        key={row.label}
                        className="flex items-center justify-between gap-2 rounded-lg border border-border bg-muted/35 px-2.5 py-2 text-xs"
                      >
                        <span className="truncate">{row.label}</span>
                        <Badge variant={row.ok ? "success" : "outline"} className="shrink-0 text-[10px]">
                          {row.ok ? "OK" : "N/A"}
                        </Badge>
                      </div>
                    ))}
                  </div>
                  <div className="flex items-start gap-2.5 rounded-xl border border-border bg-muted/40 p-3.5 text-xs leading-relaxed">
                    <Info className="mt-0.5 size-4 shrink-0 text-primary" />
                    <div className="space-y-1">
                      <div className="font-semibold text-foreground">{t.harmonyBoundaryTitle}</div>
                      <p className="text-muted-foreground">{t.harmonyBoundaryDesc}</p>
                    </div>
                  </div>
                </CardContent>
              </Card>
            </div>
          )}

          {tab === "shortcuts" && (
            <Card>
              <CardHeader>
                <CardTitle>{t.secShortcuts}</CardTitle>
              </CardHeader>
              <CardContent className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                {shortcuts.map((sc) => (
                  <div
                    key={sc.keys}
                    className="flex items-center justify-between gap-4 rounded-lg border border-border bg-muted/35 px-3 py-2.5 text-xs"
                  >
                    <span className="text-foreground">{sc.label}</span>
                    <kbd className="rounded-md border border-border bg-card px-2 py-0.5 font-mono text-[11px] font-medium">
                      {sc.keys}
                    </kbd>
                  </div>
                ))}
              </CardContent>
            </Card>
          )}

          {tab === "storage" && (
            <div className="space-y-5">
              {/* App Version, Auto-Check Toggle & Manual Check for Updates */}
              <Card>
                <CardHeader>
                  <CardTitle className="flex items-center justify-between gap-3">
                    <div className="flex items-center gap-3">
                      <img
                        src="/app-icon.png"
                        alt="KiteSSH"
                        className="size-9 rounded-xl shadow-xs"
                      />
                      <div>
                        <div className="text-sm font-semibold">KiteSSH v{appVersion}</div>
                        <div className="text-xs font-normal text-muted-foreground">
                          {updateCandidate
                            ? `${t.updateAvailable}: v${updateCandidate.version}`
                            : t.updateUpToDate}
                        </div>
                      </div>
                    </div>
                    <div className="flex items-center gap-2">
                      {updateCandidate && (
                        <Button size="sm" onClick={onOpenUpdateDialog}>
                          <Download className="size-3.5" />
                          v{updateCandidate.version}
                        </Button>
                      )}
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={checkingUpdate}
                        onClick={onCheckUpdate}
                      >
                        <RefreshCw
                          className={`size-3.5 ${checkingUpdate ? "animate-spin" : ""}`}
                        />
                        {checkingUpdate ? t.updateChecking : t.updateCheckBtn}
                      </Button>
                    </div>
                  </CardTitle>
                </CardHeader>
                <CardContent className="space-y-3">
                  <SettingRow title={t.updateAutoCheck}>
                    <Switch
                      checked={settings.general.autoCheckUpdates}
                      onCheckedChange={(v) =>
                        patch((d) => {
                          d.general.autoCheckUpdates = v;
                        })
                      }
                    />
                  </SettingRow>
                  <p className="text-[11.5px] leading-relaxed text-muted-foreground">
                    {t.updatePrivacyNote}
                  </p>
                </CardContent>
              </Card>

              <Card>
                <CardHeader>
                  <CardTitle>{t.secStorage}</CardTitle>
                </CardHeader>
                <CardContent className="space-y-4 text-xs">
                  <div className="space-y-1">
                    <div className="flex items-center justify-between">
                      <span className="font-medium text-muted-foreground">{t.setDbPath}</span>
                      {storage?.dbPath && (
                        <Button
                          size="sm"
                          variant="ghost"
                          className="h-6 px-2 text-[11px]"
                          onClick={() => void api.revealLocalPath(storage.dbPath)}
                        >
                          <ExternalLink className="size-3" />
                          {t.openFolder}
                        </Button>
                      )}
                    </div>
                    <div className="rounded-lg border border-border bg-muted/50 px-3 py-2 font-mono text-[11px] break-all">
                      {storage?.dbPath ?? "—"}
                    </div>
                  </div>
                  <div className="space-y-1">
                    <div className="flex items-center justify-between">
                      <span className="font-medium text-muted-foreground">{t.setAuditDir}</span>
                      {storage?.auditDir && (
                        <Button
                          size="sm"
                          variant="ghost"
                          className="h-6 px-2 text-[11px]"
                          onClick={() => void api.revealLocalPath(storage.auditDir)}
                        >
                          <ExternalLink className="size-3" />
                          {t.openFolder}
                        </Button>
                      )}
                    </div>
                    <div className="rounded-lg border border-border bg-muted/50 px-3 py-2 font-mono text-[11px] break-all">
                      {storage?.auditDir ?? "—"}
                    </div>
                  </div>
                  <Separator />
                  <SettingRow
                    title={t.setAuditFootprint}
                    desc={storage ? `${storage.auditCount} · ${formatBytes(storage.auditBytes)}` : "—"}
                  >
                    <Button
                      size="sm"
                      variant="destructive"
                      onClick={async () => {
                        await api.storageClearRecordings();
                        toast.success("Recordings cleared");
                        await loadStorage();
                      }}
                    >
                      <Trash2 className="size-3.5" />
                      {t.clearRecordings}
                    </Button>
                  </SettingRow>
                  <Separator />
                  <SettingRow title={t.resetDefaults}>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => {
                        onChange(structuredClone(DEFAULT_SETTINGS));
                        toast.success("Reset to defaults");
                      }}
                    >
                      <RotateCcw className="size-3.5" />
                      {t.resetDefaults}
                    </Button>
                  </SettingRow>
                </CardContent>
              </Card>
            </div>
          )}
        </div>
      </ScrollArea>
    </div>
  );
}

function SettingRow({
  title,
  desc,
  children,
}: {
  title: string;
  desc?: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-4">
      <div className="space-y-0.5">
        <div className="text-[13px] font-medium leading-tight">{title}</div>
        {desc && <div className="text-xs text-muted-foreground">{desc}</div>}
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
}
