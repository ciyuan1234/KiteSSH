import { useEffect, useState } from "react";
import { Activity, Pause, Play } from "lucide-react";
import { Area, AreaChart, ResponsiveContainer, Tooltip as ReTooltip, YAxis } from "recharts";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Progress } from "@/components/ui/progress";
import { ScrollArea } from "@/components/ui/scroll-area";
import { api } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import { formatBytes, formatDuration } from "@/lib/utils";
import type { TelemetrySnapshot } from "@/types";

interface MetricPoint {
  t: number;
  cpu: number;
  mem: number;
}

interface TelemetryDrawerProps {
  hostId: string;
  intervalSecs: number;
  backgroundPaused?: boolean;
  t: Dict;
}

export function TelemetryDrawer({
  hostId,
  intervalSecs,
  backgroundPaused = false,
  t,
}: TelemetryDrawerProps) {
  const [snap, setSnap] = useState<TelemetrySnapshot | null>(null);
  const [history, setHistory] = useState<MetricPoint[]>([]);
  const [paused, setPaused] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setSnap(null);
    setHistory([]);
    setError(null);
  }, [hostId]);

  useEffect(() => {
    if (paused || backgroundPaused) return;
    let active = true;
    let timer: number | undefined;

    async function tick() {
      try {
        const res = await api.telemetryPoll(hostId);
        if (!active) return;
        const memPct = res.memTotalKb > 0 ? Number(((res.memUsedKb / res.memTotalKb) * 100).toFixed(1)) : 0;
        setSnap(res);
        setError(null);
        setHistory((prev) => [...prev.slice(-35), { t: Date.now(), cpu: res.cpuPercent, mem: memPct }]);
      } catch (err) {
        if (!active) return;
        setError(String((err as { message?: string })?.message ?? err));
      }
      if (active) {
        timer = window.setTimeout(tick, Math.max(1, intervalSecs) * 1000);
      }
    }

    void tick();
    return () => {
      active = false;
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [hostId, intervalSecs, paused, backgroundPaused]);

  const memPct = snap && snap.memTotalKb > 0 ? (snap.memUsedKb / snap.memTotalKb) * 100 : 0;
  const chartData =
    history.length === 1 ? [history[0], { ...history[0], t: history[0].t + 1000 }] : history;

  return (
    <div className="flex h-full flex-col bg-sidebar border-l border-sidebar-border">
      <div className="flex h-10 shrink-0 items-center justify-between border-b border-sidebar-border px-3.5">
        <div className="flex items-center gap-2">
          <Activity className="size-3.5 text-primary" />
          <span className="text-xs font-semibold tracking-tight">{t.telemetryTitle}</span>
        </div>
        <Button size="sm" variant="ghost" className="h-6 px-2 text-[11px]" onClick={() => setPaused((p) => !p)}>
          {paused ? <Play className="size-3" /> : <Pause className="size-3" />}
          {paused ? t.resume : t.pause}
        </Button>
      </div>

      <ScrollArea className="flex-1">
        <div className="space-y-3 p-3">
          {error && (
            <div className="rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive">
              {error}
            </div>
          )}

          {!snap ? (
            <Card>
              <CardContent className="flex flex-col items-center justify-center gap-2 py-8 text-center text-xs text-muted-foreground">
                <Activity className="size-5 animate-pulse text-primary/70" />
                <span>{t.telemetryWaiting}</span>
              </CardContent>
            </Card>
          ) : (
            <>
              {/* CPU Card with interactive Recharts AreaChart */}
              <Card>
                <CardContent className="p-3.5 space-y-2.5">
                  <div className="flex items-baseline justify-between">
                    <span className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                      {t.cpu}
                    </span>
                    <span className="font-mono text-2xl font-semibold tabular-nums text-primary">
                      {snap.cpuPercent.toFixed(1)}%
                    </span>
                  </div>
                  <div className="h-16 w-full">
                    <ResponsiveContainer width="100%" height="100%">
                      <AreaChart data={chartData} margin={{ top: 2, right: 0, bottom: 0, left: 0 }}>
                        <defs>
                          <linearGradient id="cpuGrad" x1="0" y1="0" x2="0" y2="1">
                            <stop offset="0%" stopColor="var(--primary)" stopOpacity={0.35} />
                            <stop offset="100%" stopColor="var(--primary)" stopOpacity={0.02} />
                          </linearGradient>
                        </defs>
                        <YAxis domain={[0, 100]} hide />
                        <ReTooltip
                          contentStyle={{
                            background: "var(--popover)",
                            border: "1px solid var(--border)",
                            borderRadius: 8,
                            fontSize: 11,
                            padding: "4px 8px",
                          }}
                          labelFormatter={() => "CPU"}
                          formatter={(val: unknown) => [`${Number(val).toFixed(1)}%`, ""]}
                        />
                        <Area
                          type="monotone"
                          dataKey="cpu"
                          stroke="var(--primary)"
                          strokeWidth={1.75}
                          dot={false}
                          fill="url(#cpuGrad)"
                          isAnimationActive={false}
                        />
                      </AreaChart>
                    </ResponsiveContainer>
                  </div>
                  <div className="flex items-center justify-between border-t border-border pt-2 font-mono text-[10.5px] text-muted-foreground tabular-nums">
                    <span>USR {snap.cpuUser.toFixed(1)}%</span>
                    <span>SYS {snap.cpuSystem.toFixed(1)}%</span>
                    <span>IO {snap.cpuIowait.toFixed(1)}%</span>
                  </div>
                </CardContent>
              </Card>

              {/* Memory Card */}
              <Card>
                <CardContent className="p-3.5 space-y-2.5">
                  <div className="flex items-baseline justify-between">
                    <span className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                      {t.memory}
                    </span>
                    <span className="font-mono text-2xl font-semibold tabular-nums text-emerald-500">
                      {memPct.toFixed(1)}%
                    </span>
                  </div>
                  <div className="h-14 w-full">
                    <ResponsiveContainer width="100%" height="100%">
                      <AreaChart data={chartData} margin={{ top: 2, right: 0, bottom: 0, left: 0 }}>
                        <defs>
                          <linearGradient id="memGrad" x1="0" y1="0" x2="0" y2="1">
                            <stop offset="0%" stopColor="#10b981" stopOpacity={0.32} />
                            <stop offset="100%" stopColor="#10b981" stopOpacity={0.02} />
                          </linearGradient>
                        </defs>
                        <YAxis domain={[0, 100]} hide />
                        <ReTooltip
                          contentStyle={{
                            background: "var(--popover)",
                            border: "1px solid var(--border)",
                            borderRadius: 8,
                            fontSize: 11,
                            padding: "4px 8px",
                          }}
                          labelFormatter={() => "RAM"}
                          formatter={(val: unknown) => [`${Number(val).toFixed(1)}%`, ""]}
                        />
                        <Area
                          type="monotone"
                          dataKey="mem"
                          stroke="#10b981"
                          strokeWidth={1.75}
                          dot={false}
                          fill="url(#memGrad)"
                          isAnimationActive={false}
                        />
                      </AreaChart>
                    </ResponsiveContainer>
                  </div>
                  <div className="flex items-center justify-between border-t border-border pt-2 font-mono text-[11px] text-muted-foreground tabular-nums">
                    <span>
                      {formatBytes(snap.memUsedKb * 1024)} / {formatBytes(snap.memTotalKb * 1024)}
                    </span>
                    {snap.swapTotalKb > 0 && (
                      <Badge variant="secondary" className="font-mono text-[10px]">
                        Swap {formatBytes(snap.swapUsedKb * 1024)}
                      </Badge>
                    )}
                  </div>
                </CardContent>
              </Card>

              {/* Load Average & Uptime */}
              <Card>
                <CardContent className="p-3.5 space-y-2.5">
                  <div className="flex items-center justify-between">
                    <span className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                      {t.loadAvg}
                    </span>
                    <Badge variant="outline" className="font-mono text-[10.5px]">
                      {t.uptime} {formatDuration(snap.uptimeSecs)}
                    </Badge>
                  </div>
                  <div className="grid grid-cols-3 gap-2">
                    {(["1m", "5m", "15m"] as const).map((lbl, idx) => (
                      <div
                        key={lbl}
                        className="rounded-lg border border-border bg-muted/40 px-2.5 py-2 text-center"
                      >
                        <div className="text-[10px] text-muted-foreground">{lbl}</div>
                        <div className="font-mono text-sm font-semibold tabular-nums">
                          {snap.loadAvg[idx].toFixed(2)}
                        </div>
                      </div>
                    ))}
                  </div>
                </CardContent>
              </Card>

              {/* Network I/O */}
              {snap.netInterfaces.length > 0 && (
                <Card>
                  <CardContent className="p-3.5 space-y-2">
                    <div className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                      {t.network}
                    </div>
                    <div className="space-y-1.5">
                      {snap.netInterfaces.map((nic) => (
                        <div
                          key={nic.name}
                          className="flex items-center justify-between gap-2 font-mono text-[11px] tabular-nums"
                        >
                          <Badge variant="secondary" className="shrink-0 font-mono text-[10px]">
                            {nic.name}
                          </Badge>
                          <div className="flex shrink-0 items-center gap-2 whitespace-nowrap">
                            <span className="text-emerald-600 dark:text-emerald-400">
                              ↓ {formatBytes(nic.rxBytesPerSec)}/s
                            </span>
                            <span className="text-primary">
                              ↑ {formatBytes(nic.txBytesPerSec)}/s
                            </span>
                          </div>
                        </div>
                      ))}
                    </div>
                  </CardContent>
                </Card>
              )}

              {/* Disk Mounts */}
              <Card>
                <CardContent className="p-3.5 space-y-2.5">
                  <div className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                    {t.disks}
                  </div>
                  <div className="space-y-2.5">
                    {snap.disks.slice(0, 5).map((d) => {
                      const indicator =
                        d.usePercent >= 90
                          ? "bg-destructive"
                          : d.usePercent >= 75
                            ? "bg-amber-500"
                            : "bg-primary";
                      return (
                        <div key={d.mountPoint} className="space-y-1">
                          <div className="flex items-center justify-between font-mono text-[11px] tabular-nums">
                            <span className="truncate text-foreground">{d.mountPoint}</span>
                            <span className="text-muted-foreground">{Math.round(d.usePercent)}%</span>
                          </div>
                          <Progress value={d.usePercent} indicatorClassName={indicator} />
                        </div>
                      );
                    })}
                  </div>
                </CardContent>
              </Card>

              {/* Top Processes */}
              <Card>
                <CardContent className="p-3.5 space-y-2">
                  <div className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                    {t.processes}
                  </div>
                  <div className="space-y-1 font-mono text-[11px] tabular-nums">
                    <div className="flex justify-between border-b border-border pb-1 text-[10px] text-muted-foreground">
                      <span>PID · COMMAND</span>
                      <span>CPU / MEM</span>
                    </div>
                    {snap.topProcesses.slice(0, 7).map((p) => (
                      <div key={`${p.pid}-${p.command}`} className="flex items-center justify-between gap-2 py-0.5">
                        <div className="flex min-w-0 items-center gap-1.5">
                          <span className="w-10 shrink-0 text-right text-muted-foreground">{p.pid}</span>
                          <span className="truncate text-foreground">{p.command}</span>
                        </div>
                        <span className="shrink-0 text-muted-foreground">
                          {p.cpuPercent.toFixed(1)}% / {p.memPercent.toFixed(1)}%
                        </span>
                      </div>
                    ))}
                  </div>
                </CardContent>
              </Card>
            </>
          )}
        </div>
      </ScrollArea>
    </div>
  );
}
