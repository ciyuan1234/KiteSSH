import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { Film, Pause, Play, RefreshCw, RotateCcw, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Slider } from "@/components/ui/slider";
import { api } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import { TERMINAL_THEMES } from "@/lib/terminal-themes";
import { formatBytes, formatDuration } from "@/lib/utils";
import type { ApiErrorShape, AppSettings, AuditSessionMeta, CastRecording } from "@/types";

interface AuditViewProps {
  terminalSettings: AppSettings["terminal"];
  t: Dict;
}

export function AuditView({ terminalSettings, t }: AuditViewProps) {
  const [sessions, setSessions] = useState<AuditSessionMeta[]>([]);
  const [selected, setSelected] = useState<AuditSessionMeta | null>(null);
  const [recording, setRecording] = useState<CastRecording | null>(null);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [currentTime, setCurrentTime] = useState(0);

  const termBoxRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const cursorIdxRef = useRef(0);
  const timeRef = useRef(0);

  async function refresh() {
    try {
      setSessions(await api.auditList());
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  useEffect(() => {
    void refresh();
  }, []);

  // Mount replay xterm when recording selected
  useEffect(() => {
    if (!recording || !termBoxRef.current) return;
    const term = new Terminal({
      disableStdin: true,
      fontFamily: `"${terminalSettings.fontFamily}", "SF Mono", Menlo, monospace`,
      fontSize: terminalSettings.fontSize,
      lineHeight: terminalSettings.lineHeight,
      theme: TERMINAL_THEMES[terminalSettings.colorScheme],
      cols: recording.header.width || 120,
      rows: recording.header.height || 32,
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(termBoxRef.current);
    fit.fit();
    termRef.current = term;
    fitRef.current = fit;

    const ro = new ResizeObserver(() => fit.fit());
    ro.observe(termBoxRef.current);

    return () => {
      ro.disconnect();
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
    };
  }, [recording, terminalSettings]);

  const totalDuration = Math.max(
    0.1,
    recording?.events[recording.events.length - 1]?.time ?? selected?.durationSecs ?? 0.1,
  );

  // Playback loop
  useEffect(() => {
    if (!playing || !recording) return;
    const id = window.setInterval(() => {
      timeRef.current += 0.04 * speed;
      const term = termRef.current;
      if (term) {
        while (
          cursorIdxRef.current < recording.events.length &&
          recording.events[cursorIdxRef.current].time <= timeRef.current
        ) {
          const ev = recording.events[cursorIdxRef.current];
          if (ev.eventType === "o") term.write(ev.data);
          cursorIdxRef.current += 1;
        }
      }
      if (cursorIdxRef.current >= recording.events.length) {
        timeRef.current = totalDuration;
        setCurrentTime(totalDuration);
        setPlaying(false);
        return;
      }
      setCurrentTime(timeRef.current);
    }, 40);
    return () => window.clearInterval(id);
  }, [playing, recording, speed, totalDuration]);

  function seekTo(targetSec: number) {
    if (!recording || !termRef.current) return;
    termRef.current.reset();
    let idx = 0;
    while (idx < recording.events.length && recording.events[idx].time <= targetSec) {
      const ev = recording.events[idx];
      if (ev.eventType === "o") termRef.current.write(ev.data);
      idx += 1;
    }
    cursorIdxRef.current = idx;
    timeRef.current = targetSec;
    setCurrentTime(targetSec);
  }

  async function openRecording(meta: AuditSessionMeta) {
    setPlaying(false);
    try {
      const rec = await api.auditRead(meta.filePath);
      setSelected(meta);
      setRecording(rec);
      cursorIdxRef.current = 0;
      timeRef.current = 0;
      setCurrentTime(0);
      setTimeout(() => setPlaying(true), 60);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function deleteRecording(id: string) {
    await api.auditDelete(id);
    if (selected?.id === id) {
      setSelected(null);
      setRecording(null);
      setPlaying(false);
    }
    await refresh();
  }

  const bgColor = TERMINAL_THEMES[terminalSettings.colorScheme].background ?? "#0c0d10";

  return (
    <div className="flex h-full flex-col gap-5 p-6">
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0">
          <h1 className="text-base font-semibold tracking-tight">{t.auditTitle}</h1>
          <p className="mt-0.5 text-xs text-muted-foreground">{t.recordDisclosureBody}</p>
        </div>
        <Button size="sm" variant="outline" className="shrink-0" onClick={() => void refresh()}>
          <RefreshCw className="size-3.5" />
          {t.refresh}
        </Button>
      </div>

      <div className="flex min-h-0 flex-1 gap-4">
        <Card className="flex w-80 shrink-0 flex-col overflow-hidden">
          <ScrollArea className="flex-1 p-2.5">
            {sessions.length === 0 ? (
              <div className="flex flex-col items-center justify-center gap-2 py-12 text-center text-xs text-muted-foreground">
                <Film className="size-6 opacity-50" />
                <span>{t.auditEmpty}</span>
              </div>
            ) : (
              <div className="space-y-1.5">
                {sessions.map((s) => {
                  const active = selected?.id === s.id;
                  return (
                    <div
                      key={s.id}
                      onClick={() => void openRecording(s)}
                      className={`group flex items-center justify-between gap-2 rounded-lg border px-3 py-2.5 cursor-pointer transition-colors ${
                        active ? "border-primary/35 bg-primary/10" : "border-transparent hover:bg-accent"
                      }`}
                    >
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-xs font-semibold">{s.hostName}</span>
                          <Badge variant="secondary" className="font-mono text-[10px]">
                            {formatDuration(s.durationSecs)}
                          </Badge>
                        </div>
                        <div className="font-mono text-[10.5px] text-muted-foreground">
                          {new Date(s.startedAt).toLocaleString()} · {formatBytes(s.sizeBytes)}
                        </div>
                      </div>
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        className="opacity-0 group-hover:opacity-100 hover:text-destructive"
                        onClick={(e) => {
                          e.stopPropagation();
                          void deleteRecording(s.id);
                        }}
                      >
                        <Trash2 className="size-3.5" />
                      </Button>
                    </div>
                  );
                })}
              </div>
            )}
          </ScrollArea>
        </Card>

        <Card className="flex min-h-0 flex-1 flex-col overflow-hidden">
          {!recording ? (
            <CardContent className="flex flex-1 flex-col items-center justify-center gap-3 text-center">
              <div className="flex size-12 items-center justify-center rounded-2xl bg-primary/10 text-primary">
                <Play className="size-5" />
              </div>
              <p className="text-xs text-muted-foreground">{t.auditPrompt}</p>
            </CardContent>
          ) : (
            <div className="flex min-h-0 flex-1 flex-col gap-3 p-3.5">
              <div className="flex items-center gap-2.5">
                <Button
                  size="sm"
                  onClick={() => {
                    if (playing) setPlaying(false);
                    else {
                      if (cursorIdxRef.current >= recording.events.length) seekTo(0);
                      setPlaying(true);
                    }
                  }}
                >
                  {playing ? <Pause className="size-3.5" /> : <Play className="size-3.5" />}
                  {playing ? t.pause : t.play}
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => {
                    seekTo(0);
                    setPlaying(true);
                  }}
                >
                  <RotateCcw className="size-3.5" />
                  {t.restart}
                </Button>
                <div className="flex-1 px-2">
                  <Slider
                    min={0}
                    max={totalDuration}
                    step={0.1}
                    value={[Math.min(currentTime, totalDuration)]}
                    onValueChange={([v]) => seekTo(v)}
                  />
                </div>
                <span className="w-24 text-right font-mono text-[11px] text-muted-foreground tabular-nums">
                  {currentTime.toFixed(1)}s / {totalDuration.toFixed(1)}s
                </span>
                <div className="flex items-center rounded-lg border border-border bg-muted/50 p-0.5">
                  {[0.5, 1, 2, 4].map((spd) => (
                    <button
                      key={spd}
                      type="button"
                      onClick={() => setSpeed(spd)}
                      className={`rounded-md px-2 py-0.5 font-mono text-[11px] cursor-pointer transition-colors ${
                        speed === spd
                          ? "bg-primary text-primary-foreground font-medium"
                          : "text-muted-foreground hover:text-foreground"
                      }`}
                    >
                      {spd}x
                    </button>
                  ))}
                </div>
              </div>
              <div
                className="min-h-0 flex-1 overflow-hidden rounded-lg border border-border"
                style={{ backgroundColor: bgColor }}
              >
                <div ref={termBoxRef} className="h-full w-full" />
              </div>
            </div>
          )}
        </Card>
      </div>
    </div>
  );
}
