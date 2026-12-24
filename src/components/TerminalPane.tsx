import { forwardRef, useEffect, useImperativeHandle, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import "@xterm/xterm/css/xterm.css";
import { ChevronDown, ChevronUp, ClipboardPaste, RefreshCw, Search, WifiOff, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api, decodeBase64ToBytes, isTauri } from "@/lib/api";
import { TERMINAL_THEMES } from "@/lib/terminal-themes";
import { applyStickyCtrl, resolveTouchKeyPayload, type TouchAuxKey } from "@/lib/validation";
import type { Dict } from "@/lib/i18n";
import type { ApiErrorShape, AppSettings, HostKeyPrompt, ProtocolKind } from "@/types";

export interface TerminalPaneHandle {
  openSearch: () => void;
  sendCommand: (command: string, autoEnter: boolean) => void;
  clear: () => void;
  focus: () => void;
}

interface TerminalPaneProps {
  hostId: string | null; // null => instant ad-hoc Local Shell
  hostName: string;
  protocol: ProtocolKind;
  visible: boolean;
  showTouchKeybar: boolean;
  settings: AppSettings["terminal"];
  t: Dict;
  onRecordingChange: (recording: boolean) => void;
  onHostKeyPrompt: (prompt: HostKeyPrompt) => void;
  onSessionChanged: () => void;
  reconnectSignal: number;
}

const TOUCH_KEYS: { id: TouchAuxKey; label: string }[] = [
  { id: "ESC", label: "Esc" },
  { id: "TAB", label: "Tab" },
  { id: "UP", label: "↑" },
  { id: "DOWN", label: "↓" },
  { id: "LEFT", label: "←" },
  { id: "RIGHT", label: "→" },
  { id: "CTRL_C", label: "^C" },
  { id: "CTRL_D", label: "^D" },
  { id: "CTRL_L", label: "^L" },
  { id: "PIPE", label: "|" },
  { id: "SLASH", label: "/" },
  { id: "DASH", label: "-" },
  { id: "TILDE", label: "~" },
];

export const TerminalPane = forwardRef<TerminalPaneHandle, TerminalPaneProps>(function TerminalPane(
  {
    hostId,
    hostName,
    protocol,
    visible,
    showTouchKeybar,
    settings,
    t,
    onRecordingChange,
    onHostKeyPrompt,
    onSessionChanged,
    reconnectSignal,
  },
  ref,
) {
  const containerRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const searchRef = useRef<SearchAddon | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const ptyIdRef = useRef<string | null>(null);
  const ctrlStickyRef = useRef(false);
  const [ctrlSticky, setCtrlSticky] = useState(false);
  const [closedMsg, setClosedMsg] = useState<string | null>(null);
  const [localRetry, setLocalRetry] = useState(0);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [matchStatus, setMatchStatus] = useState<"idle" | "found" | "empty">("idle");

  function writeRawToSession(raw: string) {
    if (ptyIdRef.current) {
      void api.ptyWrite(ptyIdRef.current, new TextEncoder().encode(raw));
    } else if (!isTauri() && termRef.current) {
      termRef.current.write(
        raw.replace(/\r/g, `\r\n\x1b[32mops@${hostName}\x1b[0m:\x1b[34m~\x1b[0m$ `),
      );
    }
  }

  useImperativeHandle(
    ref,
    () => ({
      openSearch() {
        setSearchOpen(true);
        requestAnimationFrame(() => searchInputRef.current?.select());
      },
      sendCommand(command: string, autoEnter: boolean) {
        writeRawToSession(autoEnter ? `${command}\r` : command);
        termRef.current?.focus();
      },
      clear() {
        termRef.current?.clear();
        termRef.current?.focus();
      },
      focus() {
        termRef.current?.focus();
      },
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [hostName],
  );

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const term = new Terminal({
      fontFamily: `"${settings.fontFamily}", "SF Mono", Menlo, Monaco, monospace`,
      fontSize: settings.fontSize,
      lineHeight: settings.lineHeight,
      cursorStyle: settings.cursorStyle === "beam" ? "bar" : settings.cursorStyle,
      cursorBlink: settings.cursorBlink,
      scrollback: settings.scrollbackLines,
      theme: TERMINAL_THEMES[settings.colorScheme],
      allowProposedApi: true,
    });
    const fit = new FitAddon();
    const search = new SearchAddon();
    term.loadAddon(fit);
    term.loadAddon(search);
    term.loadAddon(new WebLinksAddon());
    term.open(el);
    try {
      const webgl = new WebglAddon();
      webgl.onContextLoss(() => webgl.dispose());
      term.loadAddon(webgl);
    } catch {
      // Fallback to DOM renderer (e.g. mobile WebViews without WebGL2)
    }

    fit.fit();
    termRef.current = term;
    fitRef.current = fit;
    searchRef.current = search;

    const dataSub = term.onData((data) => {
      let outbound = data;
      if (ctrlStickyRef.current && data.length === 1) {
        outbound = applyStickyCtrl(data);
        ctrlStickyRef.current = false;
        setCtrlSticky(false);
      }
      if (ptyIdRef.current) {
        void api.ptyWrite(ptyIdRef.current, new TextEncoder().encode(outbound));
      } else if (!isTauri()) {
        term.write(
          outbound === "\r" ? `\r\n\x1b[32mops@${hostName}\x1b[0m:\x1b[34m~\x1b[0m$ ` : outbound,
        );
      }
    });

    const selSub = term.onSelectionChange(() => {
      if (settings.copyOnSelect) {
        const sel = term.getSelection();
        if (sel) void navigator.clipboard.writeText(sel);
      }
    });

    const syncFit = () => {
      fit.fit();
      if (ptyIdRef.current && term.cols > 0 && term.rows > 0) {
        void api.ptyResize(ptyIdRef.current, term.cols, term.rows);
      }
    };

    const ro = new ResizeObserver(syncFit);
    ro.observe(el);

    // Refit smoothly when mobile soft keyboard opens/closes via VisualViewport API
    const vv = window.visualViewport;
    vv?.addEventListener("resize", syncFit);

    return () => {
      ro.disconnect();
      vv?.removeEventListener("resize", syncFit);
      dataSub.dispose();
      selSub.dispose();
      if (ptyIdRef.current) {
        void api.ptyClose(ptyIdRef.current);
        ptyIdRef.current = null;
      }
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
      searchRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hostId, protocol]);

  useEffect(() => {
    const term = termRef.current;
    if (!term) return;
    term.options.fontFamily = `"${settings.fontFamily}", "SF Mono", Menlo, Monaco, monospace`;
    term.options.fontSize = settings.fontSize;
    term.options.lineHeight = settings.lineHeight;
    term.options.cursorStyle = settings.cursorStyle === "beam" ? "bar" : settings.cursorStyle;
    term.options.cursorBlink = settings.cursorBlink;
    term.options.scrollback = settings.scrollbackLines;
    term.options.theme = TERMINAL_THEMES[settings.colorScheme];
    fitRef.current?.fit();
  }, [settings]);

  useEffect(() => {
    if (visible && fitRef.current && termRef.current) {
      requestAnimationFrame(() => {
        fitRef.current?.fit();
        termRef.current?.focus();
      });
    }
  }, [visible, showTouchKeybar]);

  useEffect(() => {
    let cancelled = false;
    let unlistenData: (() => void) | null = null;
    let unlistenClosed: (() => void) | null = null;

    async function connect() {
      const term = termRef.current;
      const fit = fitRef.current;
      if (!term || !fit) return;

      setClosedMsg(null);
      if (ptyIdRef.current) {
        await api.ptyClose(ptyIdRef.current);
        ptyIdRef.current = null;
      }

      await new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));
      if (cancelled) return;
      fit.fit();
      const cols = Math.max(30, term.cols || 120);
      const rows = Math.max(10, term.rows || 32);

      if (!isTauri()) {
        term.writeln(
          `\x1b[90mConnected to ${hostName} (${protocol.toUpperCase()} · ${cols}×${rows})\x1b[0m`,
        );
        term.write(`\x1b[32mops@${hostName}\x1b[0m:\x1b[34m~\x1b[0m$ `);
        return;
      }

      try {
        const unData = await api.onPtyData((payload) => {
          if (payload.ptyId === ptyIdRef.current) {
            term.write(decodeBase64ToBytes(payload.dataB64));
          }
        });
        const unClosed = await api.onPtyClosed((payload) => {
          if (payload.ptyId === ptyIdRef.current) {
            ptyIdRef.current = null;
            onRecordingChange(false);
            onSessionChanged();
            const msg =
              payload.exitCode !== null
                ? `${t.sessionClosed} (exit ${payload.exitCode})`
                : t.sessionClosed;
            term.writeln(`\r\n\x1b[33m[${msg}]\x1b[0m`);
            setClosedMsg(msg);
          }
        });
        if (cancelled) {
          unData();
          unClosed();
          return;
        }
        unlistenData = unData;
        unlistenClosed = unClosed;

        const summary =
          hostId === null || protocol === "local"
            ? await api.localPtyOpen(cols, rows)
            : await api.ptyOpen(hostId, cols, rows);

        if (cancelled) {
          await api.ptyClose(summary.ptyId);
          return;
        }
        ptyIdRef.current = summary.ptyId;
        onRecordingChange(Boolean(summary.auditSessionId));
        onSessionChanged();
        term.focus();
      } catch (err) {
        const e = err as ApiErrorShape;
        if (hostId && e?.code === "HOST_KEY_UNKNOWN" && e.details) {
          onHostKeyPrompt({
            isMismatch: false,
            host: String(e.details.host ?? ""),
            port: Number(e.details.port ?? 22),
            keyType: String(e.details.keyType ?? ""),
            fingerprint: String(e.details.fingerprint ?? ""),
            retryHostId: hostId,
          });
          setClosedMsg(t.tofuTitle);
          return;
        }
        if (hostId && e?.code === "HOST_KEY_MISMATCH" && e.details) {
          onHostKeyPrompt({
            isMismatch: true,
            host: String(e.details.host ?? ""),
            port: Number(e.details.port ?? 22),
            keyType: String(e.details.keyType ?? ""),
            fingerprint: String(e.details.actualFingerprint ?? ""),
            expectedFingerprint: String(e.details.expectedFingerprint ?? ""),
            retryHostId: hostId,
          });
          setClosedMsg(t.mitmTitle);
          return;
        }
        const msg = e?.message ?? String(err);
        term.writeln(`\r\n\x1b[31m[Error]\x1b[0m ${msg}`);
        setClosedMsg(msg);
      }
    }

    void connect();
    return () => {
      cancelled = true;
      unlistenData?.();
      unlistenClosed?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hostId, protocol, reconnectSignal, localRetry]);

  function runSearch(direction: "next" | "prev", q = searchQuery, cs = caseSensitive) {
    if (!searchRef.current || !q) {
      setMatchStatus("idle");
      return;
    }
    const found =
      direction === "next"
        ? searchRef.current.findNext(q, { caseSensitive: cs })
        : searchRef.current.findPrevious(q, { caseSensitive: cs });
    setMatchStatus(found ? "found" : "empty");
  }

  function closeSearch() {
    setSearchOpen(false);
    setMatchStatus("idle");
    searchRef.current?.clearDecorations();
    termRef.current?.focus();
  }

  async function handlePasteClick() {
    try {
      const text = await navigator.clipboard.readText();
      if (text) writeRawToSession(text);
    } catch {
      // Clipboard API requires focus/permission
    }
    termRef.current?.focus();
  }

  const bgColor = TERMINAL_THEMES[settings.colorScheme].background ?? "#141518";

  return (
    <div className="relative flex h-full w-full flex-col overflow-hidden" style={{ backgroundColor: bgColor }}>
      <div className="relative min-h-0 flex-1">
        <div ref={containerRef} className="h-full w-full" />

        {searchOpen && (
          <div className="glass-card absolute top-3 right-3 z-20 flex items-center gap-1 rounded-xl border border-border bg-popover p-1.5 text-popover-foreground">
            <Search className="ml-1.5 size-3.5 text-muted-foreground" />
            <Input
              ref={searchInputRef}
              autoFocus
              aria-label={t.termSearchPlaceholder}
              className={`h-7 w-44 sm:w-52 border-0 bg-transparent px-1.5 text-xs shadow-none focus-visible:ring-0 ${
                matchStatus === "empty" ? "text-destructive" : ""
              }`}
              placeholder={t.termSearchPlaceholder}
              value={searchQuery}
              onChange={(e) => {
                const val = e.target.value;
                setSearchQuery(val);
                runSearch("next", val, caseSensitive);
              }}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  closeSearch();
                } else if (e.key === "Enter") {
                  e.preventDefault();
                  runSearch(e.shiftKey ? "prev" : "next");
                }
              }}
            />
            <Button
              size="icon-xs"
              variant={caseSensitive ? "secondary" : "ghost"}
              aria-label="Case sensitive"
              className="font-mono text-[10px]"
              onClick={() => {
                const next = !caseSensitive;
                setCaseSensitive(next);
                runSearch("next", searchQuery, next);
              }}
            >
              Aa
            </Button>
            <Button size="icon-xs" variant="ghost" aria-label="Previous match" onClick={() => runSearch("prev")}>
              <ChevronUp className="size-3.5" />
            </Button>
            <Button size="icon-xs" variant="ghost" aria-label="Next match" onClick={() => runSearch("next")}>
              <ChevronDown className="size-3.5" />
            </Button>
            <Button size="icon-xs" variant="ghost" aria-label="Close search" onClick={closeSearch}>
              <X className="size-3.5" />
            </Button>
          </div>
        )}

        {closedMsg && (
          <div className="glass-card absolute right-4 bottom-4 z-20 flex items-center gap-3 rounded-xl border border-border bg-popover px-3.5 py-2 text-popover-foreground">
            <WifiOff className="size-3.5 text-amber-500" />
            <span className="max-w-xs truncate text-xs">{closedMsg}</span>
            <Button size="sm" onClick={() => setLocalRetry((n) => n + 1)}>
              <RefreshCw className="size-3.5" />
              {t.reconnect}
            </Button>
          </div>
        )}
      </div>

      {/* Touch / Mobile Auxiliary Keybar (40px tap targets + sticky Ctrl) */}
      {showTouchKeybar && (
        <div
          aria-label={t.toggleTouchKeys}
          className="safe-bottom flex shrink-0 items-center gap-1 overflow-x-auto border-t border-white/10 bg-[#1c1e24] px-2 py-1.5 text-zinc-100"
        >
          <button
            type="button"
            aria-pressed={ctrlSticky}
            onClick={() => {
              const next = !ctrlStickyRef.current;
              ctrlStickyRef.current = next;
              setCtrlSticky(next);
              termRef.current?.focus();
            }}
            className={`h-9 min-w-[44px] shrink-0 rounded-md border px-2.5 font-mono text-xs font-medium cursor-pointer transition-colors ${
              ctrlSticky
                ? "border-primary bg-primary text-primary-foreground"
                : "border-white/15 bg-white/8 hover:bg-white/15"
            }`}
          >
            Ctrl
          </button>
          {TOUCH_KEYS.map((k) => (
            <button
              key={k.id}
              type="button"
              onClick={() => {
                writeRawToSession(resolveTouchKeyPayload(k.id, ctrlStickyRef.current));
                if (ctrlStickyRef.current) {
                  ctrlStickyRef.current = false;
                  setCtrlSticky(false);
                }
                termRef.current?.focus();
              }}
              className="h-9 min-w-[40px] shrink-0 rounded-md border border-white/15 bg-white/8 px-2.5 font-mono text-xs font-medium hover:bg-white/15 active:bg-white/25 cursor-pointer"
            >
              {k.label}
            </button>
          ))}
          <button
            type="button"
            aria-label="Paste"
            onClick={() => void handlePasteClick()}
            className="flex h-9 min-w-[40px] shrink-0 items-center justify-center rounded-md border border-white/15 bg-white/8 px-2.5 text-xs hover:bg-white/15 cursor-pointer"
          >
            <ClipboardPaste className="size-3.5" />
          </button>
        </div>
      )}
    </div>
  );
});
