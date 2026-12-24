import { useEffect, useState } from "react";
import { AlertTriangle, Copy, ExternalLink, Monitor, Network, RefreshCw } from "lucide-react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { Switch } from "@/components/ui/switch";
import { api, isTauri } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import type {
  ApiErrorShape,
  HostProfile,
  PlatformCapabilities,
  ProtocolProbeResult,
  RdpLaunchOptions,
} from "@/types";

interface RdpPaneProps {
  host: HostProfile;
  capabilities: PlatformCapabilities;
  t: Dict;
}

type ResolutionPreset = "adaptive" | "1920x1080" | "2560x1440" | "fullscreen";

export function RdpPane({ host, capabilities, t }: RdpPaneProps) {
  const [probe, setProbe] = useState<ProtocolProbeResult | null>(null);
  const [probing, setProbing] = useState(false);
  const [launching, setLaunching] = useState(false);
  const [activeEndpoint, setActiveEndpoint] = useState<string | null>(null);
  const [resolution, setResolution] = useState<ResolutionPreset>("adaptive");
  const [clipboard, setClipboard] = useState(true);
  const [audio, setAudio] = useState(false);

  const canLaunchExternal = !isTauri() || capabilities.rdpExternalLauncher;

  async function runProbe() {
    setProbing(true);
    try {
      setProbe(await api.protocolProbe(host.id));
    } catch (err) {
      setProbe({
        reachable: false,
        latencyMs: 0,
        endpoint: `${host.hostname}:${host.port}`,
        detail: (err as ApiErrorShape)?.message ?? String(err),
      });
    } finally {
      setProbing(false);
    }
  }

  useEffect(() => {
    void runProbe();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [host.id]);

  async function handleLaunch() {
    setLaunching(true);
    try {
      const options: RdpLaunchOptions = {
        fullscreen: resolution === "fullscreen",
        width: resolution === "1920x1080" ? 1920 : resolution === "2560x1440" ? 2560 : null,
        height: resolution === "1920x1080" ? 1080 : resolution === "2560x1440" ? 1440 : null,
        clipboard,
        audio,
      };
      const res = await api.desktopLaunchExternal(host.id, options);
      setActiveEndpoint(res.endpoint);
      toast.success(`${res.launcher} → ${res.endpoint}`);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setLaunching(false);
    }
  }

  return (
    <div className="flex h-full w-full items-center justify-center overflow-y-auto p-6">
      <Card className="w-full max-w-md">
        <CardContent className="p-6 space-y-4">
          <div className="flex items-start justify-between gap-3">
            <div className="flex min-w-0 items-center gap-3">
              <div className="flex size-11 shrink-0 items-center justify-center rounded-xl bg-violet-500/12 text-violet-700 dark:text-violet-400">
                <Monitor className="size-5" />
              </div>
              <div className="min-w-0">
                <h2 className="truncate text-base font-semibold tracking-tight">{host.name}</h2>
                <div className="truncate font-mono text-xs text-muted-foreground">
                  {host.username ? `${host.username}@` : ""}
                  {host.hostname}:{host.port}
                </div>
              </div>
            </div>
            {probe && (
              <Badge
                className="shrink-0 whitespace-nowrap"
                variant={probe.reachable ? "success" : "destructive"}
              >
                {probe.reachable ? `${t.rdpReachable} · ${probe.latencyMs}ms` : t.rdpUnreachable}
              </Badge>
            )}
          </div>

          {!canLaunchExternal && (
            <div className="flex items-start gap-2 rounded-lg border border-amber-600/35 bg-amber-500/10 px-3 py-2 text-xs text-foreground">
              <AlertTriangle className="mt-0.5 size-4 shrink-0 text-amber-600 dark:text-amber-400" />
              <span>{t.platformUnavailableRdp}</span>
            </div>
          )}

          {host.jumpHostId && (
            <div className="flex items-center gap-2 rounded-lg border border-border bg-muted/50 px-3 py-2 text-xs text-muted-foreground">
              <Network className="size-3.5 text-primary shrink-0" />
              <span>{t.rdpViaJump}</span>
            </div>
          )}

          <div className="space-y-3 rounded-xl border border-border bg-muted/35 p-3.5">
            <div className="flex items-center justify-between gap-3">
              <span className="text-xs font-medium">{t.rdpResolution}</span>
              <Select value={resolution} onValueChange={(v) => setResolution(v as ResolutionPreset)}>
                <SelectTrigger className="h-8 w-40 text-xs">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="adaptive">{t.rdpAdaptive}</SelectItem>
                  <SelectItem value="1920x1080">1920 × 1080</SelectItem>
                  <SelectItem value="2560x1440">2560 × 1440</SelectItem>
                  <SelectItem value="fullscreen">{t.rdpFullscreen}</SelectItem>
                </SelectContent>
              </Select>
            </div>
            <Separator />
            <div className="flex items-center justify-between">
              <span className="text-xs">{t.rdpClipboard}</span>
              <Switch checked={clipboard} onCheckedChange={setClipboard} />
            </div>
            <div className="flex items-center justify-between">
              <span className="text-xs">{t.rdpAudio}</span>
              <Switch checked={audio} onCheckedChange={setAudio} />
            </div>
          </div>

          {activeEndpoint && (
            <div className="flex items-center justify-between gap-2 rounded-lg border border-border bg-muted/40 px-3 py-2 font-mono text-xs text-foreground">
              <span className="truncate">{activeEndpoint}</span>
              <Button
                size="icon-xs"
                variant="ghost"
                aria-label={t.copyEndpoint}
                onClick={() => {
                  void navigator.clipboard.writeText(activeEndpoint);
                  toast.success(t.copyEndpoint);
                }}
              >
                <Copy className="size-3" />
              </Button>
            </div>
          )}

          <p className="text-xs text-muted-foreground">{t.rdpReadyHint}</p>

          <div className="flex items-center gap-2 pt-1">
            <Button
              className="flex-1"
              disabled={launching || !canLaunchExternal}
              onClick={() => void handleLaunch()}
            >
              <ExternalLink className="size-4" />
              {t.rdpLaunch}
            </Button>
            <Button variant="outline" disabled={probing} onClick={() => void runProbe()}>
              <RefreshCw className={`size-3.5 ${probing ? "animate-spin" : ""}`} />
              {t.rdpTestConn}
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>
  );
}
