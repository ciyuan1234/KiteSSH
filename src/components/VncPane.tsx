import { useEffect, useRef, useState } from "react";
import RFB from "@novnc/novnc";
import {
  ExternalLink,
  Eye,
  Keyboard,
  Maximize2,
  Minimize2,
  Monitor,
  RefreshCw,
} from "lucide-react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { api, isTauri } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import type { ApiErrorShape, HostProfile } from "@/types";

interface VncPaneProps {
  host: HostProfile;
  t: Dict;
}

export function VncPane({ host, t }: VncPaneProps) {
  const mountRef = useRef<HTMLDivElement>(null);
  const rfbRef = useRef<RFB | null>(null);
  const bridgeIdRef = useRef<string | null>(null);

  const [status, setStatus] = useState<"connecting" | "connected" | "disconnected">("connecting");
  const [detail, setDetail] = useState<string>("");
  const [scaleViewport, setScaleViewport] = useState(true);
  const [viewOnly, setViewOnly] = useState(false);
  const [retryCount, setRetryCount] = useState(0);

  useEffect(() => {
    let cancelled = false;

    async function start() {
      setStatus("connecting");
      setDetail("");

      if (!isTauri()) {
        setStatus("disconnected");
        setDetail(`${host.hostname}:${host.port}`);
        return;
      }

      try {
        const info = await api.vncStart(host.id);
        if (cancelled) {
          void api.vncStop(info.sessionId);
          return;
        }
        bridgeIdRef.current = info.sessionId;
        const container = mountRef.current;
        if (!container) return;

        const rfb = new RFB(container, info.wsUrl, {
          credentials: info.password ? { password: info.password } : undefined,
          shared: true,
        });
        rfb.scaleViewport = scaleViewport;
        rfb.viewOnly = viewOnly;
        rfb.resizeSession = true;
        rfb.background = "transparent";

        rfb.addEventListener("connect", () => {
          if (!cancelled) setStatus("connected");
        });
        rfb.addEventListener("disconnect", (ev) => {
          if (!cancelled) {
            setStatus("disconnected");
            setDetail(ev.detail?.clean ? "" : t.vncDisconnected);
          }
        });
        rfb.addEventListener("credentialsrequired", () => {
          toast.error("VNC server requires authentication password");
        });
        rfbRef.current = rfb;
      } catch (err) {
        if (!cancelled) {
          setStatus("disconnected");
          setDetail((err as ApiErrorShape)?.message ?? String(err));
        }
      }
    }

    void start();
    return () => {
      cancelled = true;
      rfbRef.current?.disconnect();
      rfbRef.current = null;
      if (bridgeIdRef.current) {
        void api.vncStop(bridgeIdRef.current);
        bridgeIdRef.current = null;
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [host.id, retryCount]);

  useEffect(() => {
    if (rfbRef.current) rfbRef.current.scaleViewport = scaleViewport;
  }, [scaleViewport]);

  useEffect(() => {
    if (rfbRef.current) rfbRef.current.viewOnly = viewOnly;
  }, [viewOnly]);

  async function openNative() {
    try {
      const res = await api.desktopLaunchExternal(host.id);
      toast.success(`${res.launcher} (${res.endpoint})`);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  return (
    <div className="relative flex h-full w-full flex-col bg-background/40">
      {/* Minimal Frosted Toolbar */}
      <div className="glass-surface flex h-10 shrink-0 items-center justify-between gap-2 overflow-x-auto border-b border-border bg-card/70 px-3.5">
        <div className="flex shrink-0 items-center gap-2 text-xs">
          <Monitor className="size-3.5 shrink-0 text-rose-500" />
          <span className="font-mono text-muted-foreground whitespace-nowrap">
            {host.hostname}:{host.port}
          </span>
          <Badge
            className="shrink-0 whitespace-nowrap"
            variant={status === "connected" ? "success" : "secondary"}
          >
            {status === "connected"
              ? t.vncConnected
              : status === "connecting"
                ? t.vncConnecting
                : t.vncDisconnected}
          </Badge>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <Button
            size="sm"
            variant={scaleViewport ? "secondary" : "ghost"}
            onClick={() => setScaleViewport((v) => !v)}
          >
            {scaleViewport ? <Minimize2 className="size-3.5" /> : <Maximize2 className="size-3.5" />}
            {scaleViewport ? t.vncScaleFit : t.vncScaleActual}
          </Button>
          <Button
            size="sm"
            variant={viewOnly ? "secondary" : "ghost"}
            onClick={() => setViewOnly((v) => !v)}
          >
            <Eye className="size-3.5" />
            {t.vncViewOnly}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            disabled={status !== "connected"}
            onClick={() => rfbRef.current?.sendCtrlAltDel()}
          >
            <Keyboard className="size-3.5" />
            {t.vncSendCad}
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setRetryCount((n) => n + 1)}>
            <RefreshCw className="size-3.5" />
            {t.reconnect}
          </Button>
          <Button size="sm" variant="outline" onClick={() => void openNative()}>
            <ExternalLink className="size-3.5" />
            {t.vncOpenNative}
          </Button>
        </div>
      </div>

      {/* Embedded noVNC Canvas */}
      <div className="relative min-h-0 flex-1 overflow-hidden">
        <div ref={mountRef} className="h-full w-full" />
        {status !== "connected" && (
          <div className="absolute inset-0 flex items-center justify-center p-6">
            <div className="glass-card flex max-w-sm flex-col items-center gap-4 rounded-2xl border border-border bg-card p-6 text-center">
              <div className="flex size-12 items-center justify-center rounded-2xl bg-rose-500/10 text-rose-500">
                <Monitor className="size-6" />
              </div>
              <div className="space-y-1">
                <div className="text-sm font-semibold">{host.name}</div>
                <div className="font-mono text-xs text-muted-foreground">
                  vnc://{host.hostname}:{host.port}
                </div>
                {detail && <div className="pt-1 text-xs text-muted-foreground">{detail}</div>}
              </div>
              <div className="flex items-center gap-2">
                <Button size="sm" onClick={() => setRetryCount((n) => n + 1)}>
                  <RefreshCw className="size-3.5" />
                  {t.reconnect}
                </Button>
                <Button size="sm" variant="outline" onClick={() => void openNative()}>
                  <ExternalLink className="size-3.5" />
                  {t.vncOpenNative}
                </Button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
