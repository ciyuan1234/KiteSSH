import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Panel, PanelGroup, PanelResizeHandle } from "react-resizable-panels";
import { Toaster, toast } from "sonner";
import {
  Activity,
  ArrowRight,
  BookMarked,
  Download,
  Eraser,
  Film,
  FolderOpen,
  Keyboard,
  Languages,
  Laptop,
  LayoutGrid,
  Lock,
  Monitor,
  Moon,
  MoreHorizontal,
  Network,
  PanelLeft,
  Pencil,
  Plus,
  Radio,
  Search,
  Server,
  Settings,
  Shield,
  Sun,
  Terminal,
  Trash2,
  X,
  Zap,
} from "lucide-react";
import { AuditView } from "@/components/AuditView";
import { BatchView } from "@/components/BatchView";
import { CommandPalette, type NavPage } from "@/components/CommandPalette";
import { HostKeyDialog } from "@/components/HostKeyDialog";
import { HostModal, type HostPrefill } from "@/components/HostModal";
import { KnownHostsView } from "@/components/KnownHostsView";
import { RdpPane } from "@/components/RdpPane";
import { SettingsView } from "@/components/SettingsView";
import { SftpDrawer } from "@/components/SftpDrawer";
import { SnippetsDialog } from "@/components/SnippetsDialog";
import { TelemetryDrawer } from "@/components/TelemetryDrawer";
import { TerminalPane, type TerminalPaneHandle } from "@/components/TerminalPane";
import { TunnelsView } from "@/components/TunnelsView";
import { UpdateDialog } from "@/components/UpdateDialog";
import { VaultUnlockScreen } from "@/components/VaultUnlockScreen";
import { VncPane } from "@/components/VncPane";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import { api, DEFAULT_SETTINGS, isTauri } from "@/lib/api";
import { PROTOCOL_META, tr } from "@/lib/i18n";
import { checkForUpdates, type UpdateCandidate } from "@/lib/updater";
import { parseQuickConnect } from "@/lib/validation";
import type {
  ApiErrorShape,
  AppSettings,
  HostKeyPrompt,
  HostProfile,
  PlatformCapabilities,
  ProtocolKind,
  SessionInfo,
  VaultOverview,
} from "@/types";

type ProtocolFilter = "all" | "ssh" | "desktop" | "sftp" | "other";

interface OpenTab {
  tabId: string;
  hostId: string | null;
  hostName: string;
  protocol: ProtocolKind;
  recording: boolean;
  reconnectSignal: number;
}

const DEFAULT_CAPABILITIES: PlatformCapabilities = {
  os: "macos",
  formFactor: "desktop",
  sshCore: true,
  sftpStreaming: true,
  localPty: true,
  rdpExternalLauncher: true,
  vncEmbeddedBridge: true,
  osKeychain: false,
  windowVibrancy: true,
  sshConfigImport: true,
  notes: [],
};

const ACCENT_ATTR: Record<AppSettings["general"]["accent"], string> = {
  indigo_slate: "blue",
  cyber_cyan: "graphite",
  emerald_ops: "emerald",
  amber_term: "amber",
};

function ProtocolIcon({ protocol, className }: { protocol: ProtocolKind; className?: string }) {
  switch (protocol) {
    case "rdp":
    case "vnc":
      return <Monitor className={className} />;
    case "sftp":
      return <FolderOpen className={className} />;
    case "telnet":
      return <Radio className={className} />;
    case "local":
      return <Laptop className={className} />;
    default:
      return <Terminal className={className} />;
  }
}

export function App() {
  const [vault, setVault] = useState<VaultOverview>({
    status: { state: "unlocked", keychainEnabled: false },
    hasMasterPassword: false,
  });
  const [capabilities, setCapabilities] = useState<PlatformCapabilities>(DEFAULT_CAPABILITIES);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [page, setPage] = useState<NavPage>("terminal");
  const [filter, setFilter] = useState<ProtocolFilter>("all");
  const [hubSearch, setHubSearch] = useState("");
  const [quickInput, setQuickInput] = useState("");
  const [hosts, setHosts] = useState<HostProfile[]>([]);
  const [sessions, setSessions] = useState<SessionInfo[]>([]);
  const [tabs, setTabs] = useState<OpenTab[]>([]);
  const [activeTabId, setActiveTabId] = useState<string | null>(null);
  const [showHub, setShowHub] = useState(true);
  const [showHostDrawer, setShowHostDrawer] = useState(true);
  const [showTelemetry, setShowTelemetry] = useState(true);
  const [showSftp, setShowSftp] = useState(false);
  const [showTouchKeybar, setShowTouchKeybar] = useState(() =>
    typeof window !== "undefined"
      ? window.matchMedia?.("(pointer: coarse)").matches || window.innerWidth < 768
      : false,
  );
  const [isBackgrounded, setIsBackgrounded] = useState(false);

  const [cmdOpen, setCmdOpen] = useState(false);
  const [snippetsOpen, setSnippetsOpen] = useState(false);
  const [hostModalOpen, setHostModalOpen] = useState(false);
  const [editingHost, setEditingHost] = useState<HostProfile | null>(null);
  const [hostPrefill, setHostPrefill] = useState<HostPrefill | null>(null);
  const [hostKeyPrompt, setHostKeyPrompt] = useState<HostKeyPrompt | null>(null);

  const [appVersion, setAppVersion] = useState("0.1.1");
  const [updateCandidate, setUpdateCandidate] = useState<UpdateCandidate | null>(null);
  const [updateDialogOpen, setUpdateDialogOpen] = useState(false);
  const [checkingUpdate, setCheckingUpdate] = useState(false);

  const terminalRefs = useRef<Map<string, TerminalPaneHandle>>(new Map());
  const lastActivityRef = useRef<number>(Date.now());

  const t = tr(settings.general.locale);

  const resolvedDark = useMemo(() => {
    if (settings.general.themeMode === "dark") return true;
    if (settings.general.themeMode === "light") return false;
    return window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
  }, [settings.general.themeMode]);

  useEffect(() => {
    const root = document.documentElement;
    root.classList.toggle("dark", resolvedDark);
    root.dataset.accent = ACCENT_ATTR[settings.general.accent] ?? "blue";
  }, [resolvedDark, settings.general.accent]);

  const refreshInventory = useCallback(async () => {
    try {
      const [hList, sList] = await Promise.all([api.hostList(), api.sessionList()]);
      setHosts(hList);
      setSessions(sList);
    } catch {
      // ignore when locked
    }
  }, []);

  const refreshVault = useCallback(async () => {
    const ov = await api.vaultOverview();
    setVault(ov);
    if (ov.status.state === "unlocked") {
      await refreshInventory();
    }
  }, [refreshInventory]);

  const runUpdateCheck = useCallback(
    async (manual: boolean, versionOverride?: string, skippedOverride?: string | null) => {
      setCheckingUpdate(true);
      try {
        const ver = versionOverride ?? appVersion;
        const found = await checkForUpdates(ver, isTauri());
        if (found) {
          setUpdateCandidate(found);
          const skipped = skippedOverride ?? settings.general.skippedUpdateVersion;
          if (manual) {
            setUpdateDialogOpen(true);
          } else if (found.version !== skipped) {
            toast.info(`${t.updateAvailable}: v${found.version}`, {
              duration: 8000,
              action: {
                label: t.updateDownloadInstall,
                onClick: () => setUpdateDialogOpen(true),
              },
            });
          }
        } else {
          setUpdateCandidate(null);
          if (manual) {
            toast.success(`${t.updateUpToDate} (v${ver})`);
          }
        }
      } catch (err) {
        if (manual) {
          toast.error(err instanceof Error ? err.message : String(err));
        }
      } finally {
        setCheckingUpdate(false);
      }
    },
    [
      appVersion,
      settings.general.skippedUpdateVersion,
      t.updateAvailable,
      t.updateDownloadInstall,
      t.updateUpToDate,
    ],
  );

  useEffect(() => {
    let updateTimer: number | undefined;
    async function boot() {
      const [cfg, ov, caps, ver] = await Promise.all([
        api.settingsLoad(),
        api.vaultOverview(),
        api.platformCapabilities(),
        api.appVersion(),
      ]);
      setSettings(cfg);
      setCapabilities(caps);
      setAppVersion(ver);
      setShowTelemetry(cfg.ssh.showTelemetryOnConnect);
      if (caps.formFactor !== "desktop") {
        setShowTouchKeybar(true);
        setShowHostDrawer(false);
        setShowTelemetry(false);
      }
      setVault(ov);
      if (ov.status.state === "unlocked") {
        const [hList, sList] = await Promise.all([api.hostList(), api.sessionList()]);
        setHosts(hList);
        setSessions(sList);
      }
      if (cfg.general.autoCheckUpdates && isTauri()) {
        updateTimer = window.setTimeout(() => {
          void runUpdateCheck(false, ver, cfg.general.skippedUpdateVersion);
        }, 3500);
      }
    }
    void boot();
    return () => {
      if (updateTimer !== undefined) window.clearTimeout(updateTimer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Cross-platform Background Lifecycle + Wall-Clock Idle Auto-Lock
  useEffect(() => {
    const checkAutoLock = async () => {
      const mins = settings.security.autoLockMinutes;
      if (!vault.hasMasterPassword || vault.status.state !== "unlocked" || mins <= 0) return;
      if (Date.now() - lastActivityRef.current >= mins * 60_000) {
        try {
          const ov = await api.vaultLock();
          setTabs([]);
          setActiveTabId(null);
          setShowHub(true);
          setVault(ov);
        } catch {
          // ignore
        }
      }
    };

    const bump = () => {
      lastActivityRef.current = Date.now();
    };
    const onVisChange = () => {
      const hidden = document.hidden;
      setIsBackgrounded(hidden);
      if (!hidden) {
        void checkAutoLock();
      }
    };

    window.addEventListener("mousemove", bump);
    window.addEventListener("keydown", bump);
    window.addEventListener("mousedown", bump);
    window.addEventListener("touchstart", bump, { passive: true });
    document.addEventListener("visibilitychange", onVisChange);

    const timer = window.setInterval(() => void checkAutoLock(), 15_000);
    return () => {
      window.removeEventListener("mousemove", bump);
      window.removeEventListener("keydown", bump);
      window.removeEventListener("mousedown", bump);
      window.removeEventListener("touchstart", bump);
      document.removeEventListener("visibilitychange", onVisChange);
      window.clearInterval(timer);
    };
  }, [vault.hasMasterPassword, vault.status.state, settings.security.autoLockMinutes]);

  const activeTab = useMemo(
    () => tabs.find((tb) => tb.tabId === activeTabId) ?? null,
    [tabs, activeTabId],
  );
  const viewingSession = page === "terminal" && !showHub && Boolean(activeTab);
  const activeIsTerminal =
    viewingSession &&
    (activeTab?.protocol === "ssh" ||
      activeTab?.protocol === "telnet" ||
      activeTab?.protocol === "local");

  const canOpenLocalShell = !isTauri() || capabilities.localPty;

  const openLocalShell = useCallback(() => {
    if (!canOpenLocalShell) {
      toast.info(t.platformUnavailableLocal);
      return;
    }
    setPage("terminal");
    setShowHub(false);
    setTabs((prev) => {
      const count = prev.filter((tb) => tb.protocol === "local").length;
      const newTab: OpenTab = {
        tabId: crypto.randomUUID(),
        hostId: null,
        hostName: count === 0 ? t.localShell : `${t.localShell} ${count + 1}`,
        protocol: "local",
        recording: false,
        reconnectSignal: 0,
      };
      setActiveTabId(newTab.tabId);
      return [...prev, newTab];
    });
  }, [canOpenLocalShell, t.localShell, t.platformUnavailableLocal]);

  const closeTab = useCallback(
    (tabId: string) => {
      setTabs((prev) => {
        const remaining = prev.filter((tb) => tb.tabId !== tabId);
        if (activeTabId === tabId) {
          const next = remaining[remaining.length - 1]?.tabId ?? null;
          setActiveTabId(next);
          if (!next) setShowHub(true);
        }
        return remaining;
      });
    },
    [activeTabId],
  );

  // Full Desktop Keyboard Shortcuts (⌘K, ⌘,, ⌘B, ⌘N, ⌘T, ⌘W, ⌘F, ⌘J, ⌘1..9)
  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      const mod = e.metaKey || e.ctrlKey;
      if (!mod) return;
      const key = e.key.toLowerCase();

      if (key === "k") {
        e.preventDefault();
        setCmdOpen((v) => !v);
      } else if (e.key === ",") {
        e.preventDefault();
        setPage((p) => (p === "settings" ? "terminal" : "settings"));
      } else if (key === "b" && viewingSession) {
        e.preventDefault();
        setShowHostDrawer((v) => !v);
      } else if (key === "n") {
        e.preventDefault();
        setEditingHost(null);
        setHostPrefill(null);
        setHostModalOpen(true);
      } else if (key === "t") {
        e.preventDefault();
        openLocalShell();
      } else if (key === "w" && viewingSession && activeTabId) {
        e.preventDefault();
        closeTab(activeTabId);
      } else if (key === "f" && activeIsTerminal && activeTabId) {
        e.preventDefault();
        terminalRefs.current.get(activeTabId)?.openSearch();
      } else if (key === "j" && activeIsTerminal) {
        e.preventDefault();
        setSnippetsOpen((v) => !v);
      } else if (e.key >= "1" && e.key <= "9") {
        const idx = Number(e.key) - 1;
        if (idx < tabs.length) {
          e.preventDefault();
          setPage("terminal");
          setShowHub(false);
          setActiveTabId(tabs[idx].tabId);
        }
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [activeTabId, activeIsTerminal, closeTab, openLocalShell, tabs, viewingSession]);

  function updateSettings(next: AppSettings) {
    setSettings(next);
    void api.settingsSave(next);
  }

  function openHost(host: HostProfile) {
    setPage("terminal");
    setShowHub(false);
    const existing = tabs.find((tb) => tb.hostId === host.id);
    if (existing) {
      setActiveTabId(existing.tabId);
      return;
    }
    const newTab: OpenTab = {
      tabId: crypto.randomUUID(),
      hostId: host.id,
      hostName: host.name,
      protocol: host.protocol ?? "ssh",
      recording: false,
      reconnectSignal: 0,
    };
    setTabs((prev) => [...prev, newTab]);
    setActiveTabId(newTab.tabId);
  }

  function handleQuickConnectSubmit(e: React.FormEvent) {
    e.preventDefault();
    const parsed = parseQuickConnect(quickInput);
    if (!parsed) {
      toast.error(t.quickConnectHint);
      return;
    }
    setEditingHost(null);
    setHostPrefill(parsed);
    setHostModalOpen(true);
    setQuickInput("");
  }

  async function deleteHost(host: HostProfile) {
    try {
      await api.hostDelete(host.id);
      const openTab = tabs.find((tb) => tb.hostId === host.id);
      if (openTab) closeTab(openTab.tabId);
      toast.success(`Deleted ${host.name}`);
      await refreshInventory();
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function seedDockerLab() {
    try {
      const list = await api.hostSeedDocker();
      setHosts(list);
      toast.success(t.importDocker);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function importSshConfig() {
    try {
      const res = await api.sshConfigImport();
      const extra =
        res.needsCredentials.length > 0
          ? ` (${res.needsCredentials.length} need credentials)`
          : "";
      toast.success(`+${res.imported.length} imported, ${res.skipped} skipped${extra}`);
      await refreshInventory();
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function handleTrustHostKey(prompt: HostKeyPrompt) {
    try {
      await api.knownHostsTrust(prompt.host, prompt.port, prompt.keyType, prompt.fingerprint);
      setHostKeyPrompt(null);
      setTabs((prev) =>
        prev.map((tb) =>
          tb.hostId === prompt.retryHostId ? { ...tb, reconnectSignal: tb.reconnectSignal + 1 } : tb,
        ),
      );
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  const onlineIds = useMemo(() => new Set(sessions.map((s) => s.hostId)), [sessions]);
  const hostMap = useMemo(() => new Map(hosts.map((h) => [h.id, h])), [hosts]);

  const filteredHosts = useMemo(() => {
    const q = hubSearch.trim().toLowerCase();
    return hosts.filter((h) => {
      const p = h.protocol ?? "ssh";
      if (filter === "ssh" && p !== "ssh") return false;
      if (filter === "desktop" && p !== "rdp" && p !== "vnc") return false;
      if (filter === "sftp" && p !== "sftp") return false;
      if (filter === "other" && p !== "telnet" && p !== "local") return false;
      if (!q) return true;
      return (
        h.name.toLowerCase().includes(q) ||
        h.hostname.toLowerCase().includes(q) ||
        h.groupName.toLowerCase().includes(q) ||
        p.includes(q)
      );
    });
  }, [hosts, filter, hubSearch]);

  const groupedHosts = useMemo(() => {
    const map = new Map<string, HostProfile[]>();
    for (const h of filteredHosts) {
      const grp = h.groupName || "Default";
      const list = map.get(grp) ?? [];
      list.push(h);
      map.set(grp, list);
    }
    return Array.from(map.entries()).sort(([a], [b]) => a.localeCompare(b));
  }, [filteredHosts]);

  if (vault.status.state === "locked") {
    return (
      <div className={`h-full w-full ${isTauri() ? "bg-transparent" : "web-glass-canvas"}`}>
        <VaultUnlockScreen
          keychainAvailable={vault.status.keychainAvailable}
          t={t}
          onUnlocked={(ov) => {
            setVault(ov);
            void refreshInventory();
          }}
        />
        <Toaster richColors position="bottom-right" theme={resolvedDark ? "dark" : "light"} />
      </div>
    );
  }

  const compact = settings.general.density === "compact";
  const filterItems: { id: ProtocolFilter; label: string }[] = [
    { id: "all", label: t.filterAll },
    { id: "ssh", label: t.filterSsh },
    { id: "desktop", label: t.filterDesktop },
    { id: "sftp", label: t.filterSftp },
    { id: "other", label: t.filterOther },
  ];

  const primaryNav: {
    id: NavPage;
    label: string;
    icon: React.ComponentType<{ className?: string }>;
  }[] = [
    { id: "terminal", label: t.navTerminal, icon: Server },
    { id: "tunnels", label: t.navTunnels, icon: Network },
    { id: "batch", label: t.navBatch, icon: Zap },
    { id: "audit", label: t.navAudit, icon: Film },
    { id: "known_hosts", label: t.navKnownHosts, icon: Shield },
  ];

  const pageTitle =
    page === "tunnels"
      ? t.tunnelsTitle
      : page === "batch"
        ? t.batchTitle
        : page === "audit"
          ? t.auditTitle
          : page === "known_hosts"
            ? t.knownHostsTitle
            : page === "settings"
              ? t.settingsTitle
              : t.navAllHosts;

  return (
    <TooltipProvider delayDuration={250}>
      <div
        className={`flex h-full w-full flex-col overflow-hidden text-foreground md:flex-row ${
          isTauri() ? "bg-transparent" : "web-glass-canvas"
        }`}
      >
        {/* ================================================================
            Primary Desktop Activity Rail (76px, single unmistakable hierarchy)
            ================================================================ */}
        <aside
          aria-label="Primary Navigation"
          className="glass-surface hidden w-[76px] shrink-0 flex-col items-center justify-between border-r border-sidebar-border bg-sidebar py-2.5 select-none md:flex"
        >
          <div className="flex w-full flex-col items-center gap-2">
            {/* Brand Cat App Icon (clears macOS traffic lights cleanly) */}
            <div
              data-tauri-drag-region
              className={`flex w-full flex-col items-center ${isTauri() ? "pt-7 pb-1" : "pt-1 pb-1"}`}
            >
              <button
                type="button"
                title="KiteSSH"
                onClick={() => {
                  setPage("terminal");
                  setShowHub(true);
                }}
                className="group relative flex size-10 items-center justify-center rounded-xl transition-transform hover:scale-105 cursor-pointer"
              >
                <img
                  src="/app-icon.png"
                  alt="KiteSSH"
                  className="size-9 rounded-xl shadow-xs"
                />
              </button>
            </div>

            <nav className="flex w-full flex-col items-center gap-1 px-1.5">
              {primaryNav.map((item) => {
                const Icon = item.icon;
                const active = page === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    aria-current={active ? "page" : undefined}
                    onClick={() => {
                      if (item.id === "terminal" && page === "terminal" && tabs.length > 0) {
                        setShowHub((v) => !v);
                      } else {
                        setPage(item.id);
                      }
                    }}
                    className={`flex w-full flex-col items-center gap-1 rounded-xl py-2 text-[11px] font-medium transition-colors cursor-pointer ${
                      active
                        ? "bg-card text-primary shadow-2xs ring-1 ring-border"
                        : "text-foreground/75 hover:bg-sidebar-accent hover:text-foreground"
                    }`}
                  >
                    <Icon className="size-[18px]" />
                    <span className="leading-none">{item.label}</span>
                  </button>
                );
              })}
            </nav>
          </div>

          {/* Anchored Bottom Controls — Settings always clear & reachable */}
          <div className="flex w-full flex-col items-center gap-1 px-1.5">
            <div className="flex items-center gap-1">
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t.setLang}
                    className="text-foreground/75 hover:text-foreground"
                    onClick={() =>
                      updateSettings({
                        ...settings,
                        general: {
                          ...settings.general,
                          locale: settings.general.locale === "zh_cn" ? "en_us" : "zh_cn",
                        },
                      })
                    }
                  >
                    <Languages className="size-3.5" />
                  </Button>
                </TooltipTrigger>
                <TooltipContent side="right">{t.setLang}</TooltipContent>
              </Tooltip>

              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t.setTheme}
                    className="text-foreground/75 hover:text-foreground"
                    onClick={() =>
                      updateSettings({
                        ...settings,
                        general: {
                          ...settings.general,
                          themeMode: resolvedDark ? "light" : "dark",
                        },
                      })
                    }
                  >
                    {resolvedDark ? <Sun className="size-3.5" /> : <Moon className="size-3.5" />}
                  </Button>
                </TooltipTrigger>
                <TooltipContent side="right">{t.setTheme}</TooltipContent>
              </Tooltip>
            </div>

            {vault.hasMasterPassword && (
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t.lockVault}
                    className="text-foreground/75 hover:text-foreground"
                    onClick={async () => {
                      const ov = await api.vaultLock();
                      setTabs([]);
                      setActiveTabId(null);
                      setShowHub(true);
                      setVault(ov);
                    }}
                  >
                    <Lock className="size-3.5" />
                  </Button>
                </TooltipTrigger>
                <TooltipContent side="right">{t.lockVault}</TooltipContent>
              </Tooltip>
            )}

            {updateCandidate && (
              <Tooltip>
                <TooltipTrigger asChild>
                  <button
                    type="button"
                    aria-label={`${t.updateAvailable} v${updateCandidate.version}`}
                    onClick={() => setUpdateDialogOpen(true)}
                    className="flex w-full items-center justify-center gap-1 rounded-lg border border-primary/40 bg-primary/12 py-1.5 text-[10.5px] font-semibold text-primary hover:bg-primary/20 cursor-pointer"
                  >
                    <Download className="size-3" />
                    <span>v{updateCandidate.version}</span>
                  </button>
                </TooltipTrigger>
                <TooltipContent side="right">
                  {t.updateAvailable}: v{updateCandidate.version}
                </TooltipContent>
              </Tooltip>
            )}

            <button
              type="button"
              aria-current={page === "settings" ? "page" : undefined}
              onClick={() => setPage(page === "settings" ? "terminal" : "settings")}
              className={`mt-0.5 flex w-full flex-col items-center gap-1 rounded-xl py-2 text-[11px] font-medium transition-colors cursor-pointer ${
                page === "settings"
                  ? "bg-card text-primary shadow-2xs ring-1 ring-border"
                  : "text-foreground/80 hover:bg-sidebar-accent hover:text-foreground"
              }`}
            >
              <Settings className="size-[18px]" />
              <span className="leading-none">{t.navSettings}</span>
            </button>
          </div>
        </aside>

        {/* ================================================================
            Main Content Column (No double-sidebar!)
            ================================================================ */}
        <main className="flex min-h-0 min-w-0 flex-1 flex-col bg-background">
          {/* Top 44px Unified Header / Tab Strip */}
          <header
            data-tauri-drag-region
            className="glass-surface safe-top flex h-11 shrink-0 items-center justify-between gap-2 border-b border-border bg-sidebar/60 px-3"
          >
            {page === "terminal" ? (
              <>
                <div
                  data-tauri-drag-region
                  className="flex min-w-0 flex-1 items-center gap-1.5 overflow-x-auto"
                >
                  {viewingSession && (
                    <Tooltip>
                      <TooltipTrigger asChild>
                        <Button
                          size="icon-xs"
                          variant={showHostDrawer ? "secondary" : "ghost"}
                          aria-label={t.toggleSidebar}
                          onClick={() => setShowHostDrawer((v) => !v)}
                        >
                          <PanelLeft className="size-3.5" />
                        </Button>
                      </TooltipTrigger>
                      <TooltipContent side="bottom">{t.toggleSidebar} (⌘B)</TooltipContent>
                    </Tooltip>
                  )}

                  {/* Connections Hub Home Pill */}
                  <button
                    type="button"
                    onClick={() => setShowHub(true)}
                    className={`flex h-7 shrink-0 items-center gap-1.5 rounded-lg border px-2.5 text-xs font-medium transition-colors cursor-pointer ${
                      showHub || tabs.length === 0
                        ? "border-border bg-card text-foreground shadow-2xs"
                        : "border-transparent text-muted-foreground hover:bg-accent hover:text-foreground"
                    }`}
                  >
                    <LayoutGrid className="size-3.5" />
                    <span>{t.navAllHosts}</span>
                    {hosts.length > 0 && (
                      <span className="rounded bg-secondary px-1 font-mono text-[10px] text-muted-foreground">
                        {hosts.length}
                      </span>
                    )}
                  </button>

                  {/* Open Session Tabs */}
                  {tabs.map((tab) => {
                    const active = !showHub && tab.tabId === activeTabId;
                    return (
                      <div
                        key={tab.tabId}
                        role="tab"
                        aria-selected={active}
                        onClick={() => {
                          setShowHub(false);
                          setActiveTabId(tab.tabId);
                        }}
                        className={`flex h-7 shrink-0 items-center gap-2 rounded-lg border px-2.5 text-xs transition-colors cursor-pointer ${
                          active
                            ? "border-border bg-card text-foreground shadow-2xs"
                            : "border-transparent text-muted-foreground hover:bg-accent hover:text-foreground"
                        }`}
                      >
                        <ProtocolIcon
                          protocol={tab.protocol}
                          className="size-3 text-muted-foreground"
                        />
                        <span className="max-w-[140px] truncate font-medium">{tab.hostName}</span>
                        {tab.recording && (
                          <span
                            title={t.recording}
                            className="size-1.5 rounded-full bg-destructive animate-pulse"
                          />
                        )}
                        <button
                          type="button"
                          aria-label={`Close ${tab.hostName}`}
                          onClick={(e) => {
                            e.stopPropagation();
                            closeTab(tab.tabId);
                          }}
                          className="rounded p-0.5 text-muted-foreground hover:bg-secondary hover:text-foreground cursor-pointer"
                        >
                          <X className="size-3" />
                        </button>
                      </div>
                    );
                  })}

                  <Tooltip>
                    <TooltipTrigger asChild>
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        aria-label={t.addServer}
                        onClick={() => {
                          setEditingHost(null);
                          setHostPrefill(null);
                          setHostModalOpen(true);
                        }}
                      >
                        <Plus className="size-3.5" />
                      </Button>
                    </TooltipTrigger>
                    <TooltipContent side="bottom">{t.addServer} (⌘N)</TooltipContent>
                  </Tooltip>
                </div>

                {/* Right Contextual Session Controls */}
                <div className="flex shrink-0 items-center gap-1.5">
                  <Button
                    size="sm"
                    variant="outline"
                    className="hidden h-7 gap-2 px-2.5 text-xs text-muted-foreground sm:flex"
                    onClick={() => setCmdOpen(true)}
                  >
                    <Search className="size-3.5" />
                    <kbd className="font-mono text-[10px]">⌘K</kbd>
                  </Button>

                  {activeIsTerminal && activeTabId && (
                    <div className="flex items-center gap-0.5">
                      <Tooltip>
                        <TooltipTrigger asChild>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            aria-label={t.termSearch}
                            onClick={() => terminalRefs.current.get(activeTabId)?.openSearch()}
                          >
                            <Search className="size-3.5" />
                          </Button>
                        </TooltipTrigger>
                        <TooltipContent side="bottom">{t.termSearch} (⌘F)</TooltipContent>
                      </Tooltip>

                      <Tooltip>
                        <TooltipTrigger asChild>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            aria-label={t.snippets}
                            onClick={() => setSnippetsOpen(true)}
                          >
                            <BookMarked className="size-3.5" />
                          </Button>
                        </TooltipTrigger>
                        <TooltipContent side="bottom">{t.snippets} (⌘J)</TooltipContent>
                      </Tooltip>

                      <Tooltip>
                        <TooltipTrigger asChild>
                          <Button
                            size="icon-xs"
                            variant={showTouchKeybar ? "secondary" : "ghost"}
                            aria-label={t.toggleTouchKeys}
                            onClick={() => setShowTouchKeybar((v) => !v)}
                          >
                            <Keyboard className="size-3.5" />
                          </Button>
                        </TooltipTrigger>
                        <TooltipContent side="bottom">{t.toggleTouchKeys}</TooltipContent>
                      </Tooltip>

                      <Tooltip>
                        <TooltipTrigger asChild>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            aria-label={t.termClear}
                            onClick={() => terminalRefs.current.get(activeTabId)?.clear()}
                          >
                            <Eraser className="size-3.5" />
                          </Button>
                        </TooltipTrigger>
                        <TooltipContent side="bottom">{t.termClear}</TooltipContent>
                      </Tooltip>
                    </div>
                  )}

                  {viewingSession && activeTab?.protocol === "ssh" && (
                    <div className="flex shrink-0 items-center gap-1 rounded-lg bg-secondary p-0.5">
                      <Button
                        size="sm"
                        variant={showSftp ? "default" : "ghost"}
                        className="h-6 px-2 text-[11px]"
                        onClick={() => setShowSftp((v) => !v)}
                      >
                        <FolderOpen className="size-3" />
                        <span className="hidden sm:inline">{t.toggleSftp}</span>
                      </Button>
                      <Button
                        size="sm"
                        variant={showTelemetry ? "default" : "ghost"}
                        className="h-6 px-2 text-[11px]"
                        onClick={() => setShowTelemetry((v) => !v)}
                      >
                        <Activity className="size-3" />
                        <span className="hidden sm:inline">{t.toggleTelemetry}</span>
                      </Button>
                    </div>
                  )}
                </div>
              </>
            ) : (
              <>
                <div data-tauri-drag-region className="flex items-center gap-2 text-xs">
                  <button
                    type="button"
                    onClick={() => setPage("terminal")}
                    className="font-medium text-muted-foreground hover:text-foreground cursor-pointer"
                  >
                    {t.navTerminal}
                  </button>
                  <span className="text-muted-foreground/60">/</span>
                  <span className="font-semibold text-foreground">{pageTitle}</span>
                </div>
                <Button
                  size="sm"
                  variant="outline"
                  className="h-7 gap-1.5 px-2.5 text-xs text-muted-foreground"
                  onClick={() => setCmdOpen(true)}
                >
                  <Search className="size-3.5" />
                  <kbd className="font-mono text-[10px]">⌘K</kbd>
                </Button>
              </>
            )}
          </header>

          {/* ================================================================
              Workspace Body (keeps live terminals mounted across views!)
              ================================================================ */}
          <div className="relative min-h-0 flex-1 overflow-hidden">
            {/* 1. Connections Hub View */}
            {page === "terminal" && (showHub || tabs.length === 0) && (
              <ScrollArea className="h-full">
                <div className="mx-auto max-w-5xl space-y-6 p-4 sm:p-6 lg:p-8">
                  {/* Top Quick-Connect Bar + Primary Actions */}
                  <div className="rounded-2xl border border-border bg-card/90 p-4 shadow-xs space-y-3">
                    <div className="flex flex-col gap-2.5 sm:flex-row sm:items-center">
                      <form
                        onSubmit={handleQuickConnectSubmit}
                        className="flex min-w-0 flex-1 items-center gap-2"
                      >
                        <div className="relative flex-1">
                          <Terminal className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" />
                          <Input
                            aria-label={t.quickConnect}
                            className="h-9 pl-9 font-mono text-xs"
                            placeholder={t.quickConnectHint}
                            value={quickInput}
                            onChange={(e) => setQuickInput(e.target.value)}
                          />
                        </div>
                        <Button type="submit" size="sm" variant="secondary" className="h-9 shrink-0">
                          {t.quickConnectGo}
                          <ArrowRight className="size-3.5" />
                        </Button>
                      </form>

                      <div className="flex shrink-0 flex-wrap items-center gap-2">
                        <Button
                          size="sm"
                          className="h-9"
                          onClick={() => {
                            setEditingHost(null);
                            setHostPrefill(null);
                            setHostModalOpen(true);
                          }}
                        >
                          <Plus className="size-4" />
                          {t.addServer}
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          className="h-9"
                          disabled={!canOpenLocalShell}
                          onClick={openLocalShell}
                        >
                          <Laptop className="size-4" />
                          {t.localShell}
                        </Button>
                      </div>
                    </div>

                    {/* Filter Pills + Search */}
                    <div className="flex flex-col gap-2 pt-0.5 sm:flex-row sm:items-center sm:justify-between">
                      <div className="flex items-center gap-1 overflow-x-auto">
                        {filterItems.map((f) => {
                          const active = filter === f.id;
                          return (
                            <button
                              key={f.id}
                              type="button"
                              onClick={() => setFilter(f.id)}
                              className={`shrink-0 rounded-lg px-3 py-1.5 text-xs font-medium transition-colors cursor-pointer ${
                                active
                                  ? "bg-primary text-primary-foreground shadow-2xs"
                                  : "text-muted-foreground hover:bg-accent hover:text-foreground"
                              }`}
                            >
                              {f.label}
                            </button>
                          );
                        })}
                      </div>

                      <div className="relative w-full sm:w-60">
                        <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
                        <Input
                          className="h-8 pl-8 text-xs"
                          placeholder={t.searchPlaceholder}
                          value={hubSearch}
                          onChange={(e) => setHubSearch(e.target.value)}
                        />
                      </div>
                    </div>
                  </div>

                  {/* Hosts Grid or Guided Onboarding Empty State */}
                  {groupedHosts.length === 0 ? (
                    <div className="space-y-5 py-4">
                      <div className="flex flex-col items-center gap-3 text-center">
                        <img
                          src="/app-icon.png"
                          alt="KiteSSH"
                          className="size-16 rounded-2xl shadow-md"
                        />
                        <div className="space-y-1">
                          <h1 className="text-lg font-semibold tracking-tight">{t.noServers}</h1>
                          <p className="mx-auto max-w-lg text-xs leading-relaxed text-muted-foreground">
                            {t.emptyGuideSubtitle}
                          </p>
                        </div>
                      </div>

                      <div className="grid grid-cols-1 gap-3.5 md:grid-cols-3">
                        <button
                          type="button"
                          onClick={() => {
                            setEditingHost(null);
                            setHostPrefill(null);
                            setHostModalOpen(true);
                          }}
                          className="flex flex-col items-start gap-2.5 rounded-2xl border border-border bg-card/90 p-5 text-left shadow-xs transition-all hover:border-primary/40 hover:shadow-md cursor-pointer"
                        >
                          <div className="flex size-9 items-center justify-center rounded-xl bg-primary/12 text-primary">
                            <Plus className="size-4" />
                          </div>
                          <div className="text-sm font-semibold">{t.emptyStep1Title}</div>
                          <p className="text-xs leading-relaxed text-muted-foreground">
                            {t.emptyStep1Desc}
                          </p>
                        </button>

                        <button
                          type="button"
                          disabled={isTauri() && !capabilities.sshConfigImport}
                          onClick={() => void importSshConfig()}
                          className="flex flex-col items-start gap-2.5 rounded-2xl border border-border bg-card/90 p-5 text-left shadow-xs transition-all hover:border-primary/40 hover:shadow-md disabled:opacity-50 cursor-pointer"
                        >
                          <div className="flex size-9 items-center justify-center rounded-xl bg-amber-500/12 text-amber-700 dark:text-amber-400">
                            <Download className="size-4" />
                          </div>
                          <div className="text-sm font-semibold">{t.emptyStep2Title}</div>
                          <p className="text-xs leading-relaxed text-muted-foreground">
                            {t.emptyStep2Desc}
                          </p>
                        </button>

                        <div className="flex flex-col items-start justify-between gap-3 rounded-2xl border border-border bg-card/90 p-5 text-left shadow-xs">
                          <div className="space-y-2">
                            <div className="flex size-9 items-center justify-center rounded-xl bg-emerald-500/12 text-emerald-700 dark:text-emerald-400">
                              <Laptop className="size-4" />
                            </div>
                            <div className="text-sm font-semibold">{t.emptyStep3Title}</div>
                            <p className="text-xs leading-relaxed text-muted-foreground">
                              {t.emptyStep3Desc}
                            </p>
                          </div>
                          <div className="flex flex-wrap gap-2">
                            <Button
                              size="sm"
                              variant="secondary"
                              disabled={!canOpenLocalShell}
                              onClick={openLocalShell}
                            >
                              {t.localShell}
                            </Button>
                            {hosts.length === 0 && (
                              <Button
                                size="sm"
                                variant="outline"
                                onClick={() => void seedDockerLab()}
                              >
                                {t.importDocker}
                              </Button>
                            )}
                          </div>
                        </div>
                      </div>
                    </div>
                  ) : (
                    <div className="space-y-5">
                      {groupedHosts.map(([grp, list]) => (
                        <section key={grp} className="space-y-2.5">
                          <div className="flex items-center justify-between px-1">
                            <h2 className="text-xs font-semibold tracking-wide text-muted-foreground">
                              {grp}
                            </h2>
                            <span className="font-mono text-[11px] text-muted-foreground">
                              {list.length}
                            </span>
                          </div>
                          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
                            {list.map((host) => {
                              const proto = host.protocol ?? "ssh";
                              const online = onlineIds.has(host.id);
                              const meta = PROTOCOL_META[proto];
                              return (
                                <ContextMenu key={host.id}>
                                  <ContextMenuTrigger asChild>
                                    <div
                                      role="button"
                                      tabIndex={0}
                                      onClick={() => openHost(host)}
                                      onKeyDown={(e) => {
                                        if (e.key === "Enter" || e.key === " ") {
                                          e.preventDefault();
                                          openHost(host);
                                        }
                                      }}
                                      className={`group flex items-center gap-3 rounded-xl border border-border bg-card/90 shadow-2xs ${
                                        compact ? "p-3" : "p-3.5"
                                      } transition-all hover:border-primary/45 hover:shadow-md cursor-pointer`}
                                    >
                                      <div
                                        className={`relative flex size-10 shrink-0 items-center justify-center rounded-xl border ${meta.badgeClass}`}
                                      >
                                        <ProtocolIcon protocol={proto} className="size-4" />
                                        {online && (
                                          <span className="absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full bg-emerald-500 ring-2 ring-card" />
                                        )}
                                      </div>

                                      <div className="min-w-0 flex-1 space-y-0.5">
                                        <div className="flex items-center gap-1.5">
                                          <span className="truncate text-[13px] font-semibold">
                                            {host.name}
                                          </span>
                                          <Badge
                                            variant="outline"
                                            className={`shrink-0 px-1.5 py-0 text-[10px] font-semibold ${meta.badgeClass}`}
                                          >
                                            {meta.label}
                                          </Badge>
                                        </div>
                                        <div className="truncate font-mono text-[11px] text-muted-foreground">
                                          {proto === "local"
                                            ? "localhost"
                                            : `${host.username ? `${host.username}@` : ""}${host.hostname}:${host.port}`}
                                        </div>
                                      </div>

                                      <DropdownMenu>
                                        <DropdownMenuTrigger asChild>
                                          <Button
                                            size="icon-xs"
                                            variant="ghost"
                                            aria-label={`Actions for ${host.name}`}
                                            onClick={(e) => e.stopPropagation()}
                                            className="shrink-0 text-muted-foreground hover:text-foreground"
                                          >
                                            <MoreHorizontal className="size-4" />
                                          </Button>
                                        </DropdownMenuTrigger>
                                        <DropdownMenuContent align="end">
                                          <DropdownMenuItem onClick={() => openHost(host)}>
                                            <ProtocolIcon protocol={proto} />
                                            {t.connect}
                                          </DropdownMenuItem>
                                          <DropdownMenuItem
                                            onClick={() => {
                                              setEditingHost(host);
                                              setHostPrefill(null);
                                              setHostModalOpen(true);
                                            }}
                                          >
                                            <Pencil />
                                            {t.editServer}
                                          </DropdownMenuItem>
                                          <DropdownMenuSeparator />
                                          <DropdownMenuItem
                                            className="text-destructive focus:text-destructive"
                                            onClick={() => void deleteHost(host)}
                                          >
                                            <Trash2 />
                                            {t.deleteServer}
                                          </DropdownMenuItem>
                                        </DropdownMenuContent>
                                      </DropdownMenu>
                                    </div>
                                  </ContextMenuTrigger>
                                  <ContextMenuContent>
                                    <ContextMenuItem onClick={() => openHost(host)}>
                                      <ProtocolIcon protocol={proto} />
                                      {t.connect}
                                    </ContextMenuItem>
                                    <ContextMenuItem
                                      onClick={() => {
                                        setEditingHost(host);
                                        setHostPrefill(null);
                                        setHostModalOpen(true);
                                      }}
                                    >
                                      <Pencil />
                                      {t.editServer}
                                    </ContextMenuItem>
                                    <ContextMenuSeparator />
                                    <ContextMenuItem
                                      className="text-destructive focus:text-destructive"
                                      onClick={() => void deleteHost(host)}
                                    >
                                      <Trash2 />
                                      {t.deleteServer}
                                    </ContextMenuItem>
                                  </ContextMenuContent>
                                </ContextMenu>
                              );
                            })}
                          </div>
                        </section>
                      ))}
                    </div>
                  )}
                </div>
              </ScrollArea>
            )}

            {/* 2. Live Session Workspace (stays mounted while hidden so PTYs never drop!) */}
            <div className={viewingSession ? "flex h-full w-full" : "hidden"}>
              {showHostDrawer && (
                <div className="glass-surface hidden w-56 shrink-0 flex-col border-r border-sidebar-border bg-sidebar/75 lg:flex">
                  <div className="flex items-center justify-between border-b border-sidebar-border px-3 py-2">
                    <span className="text-xs font-semibold">{t.servers}</span>
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      aria-label={t.addServer}
                      onClick={() => {
                        setEditingHost(null);
                        setHostPrefill(null);
                        setHostModalOpen(true);
                      }}
                    >
                      <Plus className="size-3.5" />
                    </Button>
                  </div>
                  <ScrollArea className="flex-1 p-2">
                    <div className="space-y-0.5">
                      {hosts.map((host) => {
                        const proto = host.protocol ?? "ssh";
                        const online = onlineIds.has(host.id);
                        const selected = activeTab?.hostId === host.id;
                        const meta = PROTOCOL_META[proto];
                        return (
                          <button
                            key={host.id}
                            type="button"
                            onClick={() => openHost(host)}
                            className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left transition-colors cursor-pointer ${
                              selected
                                ? "bg-card text-foreground shadow-2xs ring-1 ring-border"
                                : "hover:bg-sidebar-accent"
                            }`}
                          >
                            <div
                              className={`relative flex size-6 shrink-0 items-center justify-center rounded-md border ${meta.badgeClass}`}
                            >
                              <ProtocolIcon protocol={proto} className="size-3" />
                              {online && (
                                <span className="absolute -right-0.5 -bottom-0.5 size-1.5 rounded-full bg-emerald-500 ring-1 ring-sidebar" />
                              )}
                            </div>
                            <div className="min-w-0 flex-1">
                              <div className="truncate text-xs font-medium">{host.name}</div>
                              <div className="truncate font-mono text-[10px] text-muted-foreground">
                                {proto === "local" ? "localhost" : `${host.hostname}:${host.port}`}
                              </div>
                            </div>
                          </button>
                        );
                      })}
                    </div>
                  </ScrollArea>
                </div>
              )}

              <div className="min-w-0 flex-1">
                <PanelGroup direction="horizontal" autoSaveId="kitessh-h-split-v3">
                  <Panel minSize={45}>
                    <PanelGroup direction="vertical" autoSaveId="kitessh-v-split-v3">
                      <Panel minSize={35}>
                        <div className="relative h-full w-full">
                          {tabs.map((tab) => {
                            const visible = viewingSession && tab.tabId === activeTabId;
                            const hostObj = tab.hostId ? hostMap.get(tab.hostId) ?? null : null;

                            return (
                              <div key={tab.tabId} className={visible ? "h-full w-full" : "hidden"}>
                                {tab.protocol === "vnc" && hostObj ? (
                                  <VncPane host={hostObj} t={t} />
                                ) : tab.protocol === "rdp" && hostObj ? (
                                  <RdpPane host={hostObj} capabilities={capabilities} t={t} />
                                ) : tab.protocol === "sftp" && tab.hostId ? (
                                  <SftpDrawer hostId={tab.hostId} settings={settings.sftp} t={t} />
                                ) : (
                                  <TerminalPane
                                    ref={(handle) => {
                                      if (handle) terminalRefs.current.set(tab.tabId, handle);
                                      else terminalRefs.current.delete(tab.tabId);
                                    }}
                                    hostId={tab.hostId}
                                    hostName={tab.hostName}
                                    protocol={tab.protocol}
                                    visible={visible}
                                    showTouchKeybar={showTouchKeybar}
                                    settings={settings.terminal}
                                    t={t}
                                    reconnectSignal={tab.reconnectSignal}
                                    onRecordingChange={(rec) =>
                                      setTabs((prev) =>
                                        prev.map((x) =>
                                          x.tabId === tab.tabId ? { ...x, recording: rec } : x,
                                        ),
                                      )
                                    }
                                    onHostKeyPrompt={setHostKeyPrompt}
                                    onSessionChanged={() => void refreshInventory()}
                                  />
                                )}
                              </div>
                            );
                          })}
                        </div>
                      </Panel>

                      {showSftp && activeTab?.protocol === "ssh" && activeTab.hostId && (
                        <>
                          <PanelResizeHandle className="h-1 bg-border/60 transition-colors hover:bg-primary/50" />
                          <Panel defaultSize={36} minSize={20} maxSize={65}>
                            <SftpDrawer hostId={activeTab.hostId} settings={settings.sftp} t={t} />
                          </Panel>
                        </>
                      )}
                    </PanelGroup>
                  </Panel>

                  {showTelemetry && activeTab?.protocol === "ssh" && activeTab.hostId && (
                    <>
                      <PanelResizeHandle className="w-1 bg-border/60 transition-colors hover:bg-primary/50" />
                      <Panel defaultSize={27} minSize={20} maxSize={40}>
                        <TelemetryDrawer
                          hostId={activeTab.hostId}
                          intervalSecs={settings.ssh.telemetryIntervalSecs}
                          backgroundPaused={isBackgrounded || !viewingSession}
                          t={t}
                        />
                      </Panel>
                    </>
                  )}
                </PanelGroup>
              </div>
            </div>

            {/* 3. Full-Canvas Tool & Settings Views */}
            {page === "tunnels" && (
              <TunnelsView hosts={hosts.filter((h) => (h.protocol ?? "ssh") === "ssh")} t={t} />
            )}
            {page === "batch" && (
              <BatchView
                hosts={hosts.filter((h) => (h.protocol ?? "ssh") === "ssh")}
                sshSettings={settings.ssh}
                t={t}
              />
            )}
            {page === "audit" && <AuditView terminalSettings={settings.terminal} t={t} />}
            {page === "known_hosts" && <KnownHostsView t={t} />}
            {page === "settings" && (
              <SettingsView
                settings={settings}
                hasMasterPassword={vault.hasMasterPassword}
                capabilities={capabilities}
                appVersion={appVersion}
                updateCandidate={updateCandidate}
                checkingUpdate={checkingUpdate}
                t={t}
                onChange={updateSettings}
                onVaultChanged={() => void refreshVault()}
                onHostsChanged={() => void refreshInventory()}
                onCheckUpdate={() => void runUpdateCheck(true)}
                onOpenUpdateDialog={() => setUpdateDialogOpen(true)}
              />
            )}
          </div>

          {/* ================================================================
              Mobile / Narrow Bottom Tab Bar (< 768px, 44px touch targets)
              ================================================================ */}
          <nav
            aria-label="Mobile Navigation"
            className="glass-surface safe-bottom flex shrink-0 items-center justify-around border-t border-sidebar-border bg-sidebar/90 px-1 py-1 md:hidden"
          >
            {[...primaryNav, { id: "settings" as NavPage, label: t.navSettings, icon: Settings }].map(
              (item) => {
                const Icon = item.icon;
                const active = page === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    aria-current={active ? "page" : undefined}
                    onClick={() => {
                      setPage(item.id);
                      if (item.id === "terminal" && tabs.length === 0) setShowHub(true);
                    }}
                    className={`flex min-h-[44px] flex-1 flex-col items-center justify-center gap-0.5 rounded-lg text-[10.5px] font-medium cursor-pointer ${
                      active ? "text-primary" : "text-muted-foreground"
                    }`}
                  >
                    <Icon className="size-[18px]" />
                    <span>{item.label}</span>
                  </button>
                );
              },
            )}
          </nav>
        </main>
      </div>

      <CommandPalette
        open={cmdOpen}
        onOpenChange={setCmdOpen}
        hosts={hosts}
        onlineHostIds={onlineIds}
        isDark={resolvedDark}
        t={t}
        onConnectHost={openHost}
        onQuickConnect={(prefill) => {
          setEditingHost(null);
          setHostPrefill(prefill);
          setHostModalOpen(true);
        }}
        onOpenLocalShell={openLocalShell}
        onNavigate={setPage}
        onNewHost={() => {
          setEditingHost(null);
          setHostPrefill(null);
          setHostModalOpen(true);
        }}
        onToggleTheme={() =>
          updateSettings({
            ...settings,
            general: { ...settings.general, themeMode: resolvedDark ? "light" : "dark" },
          })
        }
        onToggleLocale={() =>
          updateSettings({
            ...settings,
            general: {
              ...settings.general,
              locale: settings.general.locale === "zh_cn" ? "en_us" : "zh_cn",
            },
          })
        }
      />

      <SnippetsDialog
        open={snippetsOpen}
        onOpenChange={setSnippetsOpen}
        t={t}
        onSend={(cmd, autoEnter) => {
          if (activeTabId) {
            terminalRefs.current.get(activeTabId)?.sendCommand(cmd, autoEnter);
          }
        }}
      />

      <HostModal
        open={hostModalOpen}
        existing={editingHost}
        prefill={hostPrefill}
        allHosts={hosts}
        defaultRecordAudit={settings.security.defaultRecordAudit}
        hasMasterPassword={vault.hasMasterPassword}
        capabilities={capabilities}
        t={t}
        onOpenChange={setHostModalOpen}
        onSaved={(saved) => {
          void refreshInventory();
          if (saved && hostPrefill) {
            setHostPrefill(null);
            openHost(saved);
          }
        }}
      />

      <HostKeyDialog
        prompt={hostKeyPrompt}
        t={t}
        onTrust={(p) => void handleTrustHostKey(p)}
        onCancel={() => setHostKeyPrompt(null)}
      />

      <UpdateDialog
        open={updateDialogOpen}
        candidate={updateCandidate}
        t={t}
        onOpenChange={setUpdateDialogOpen}
        onSkipVersion={(ver) =>
          updateSettings({
            ...settings,
            general: { ...settings.general, skippedUpdateVersion: ver },
          })
        }
      />

      <Toaster richColors position="bottom-right" theme={resolvedDark ? "dark" : "light"} />
    </TooltipProvider>
  );
}
