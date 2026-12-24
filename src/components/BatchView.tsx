import { useEffect, useState } from "react";
import { Check, Play, Server, ShieldAlert, ShieldCheck } from "lucide-react";
import { toast } from "sonner";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button, buttonVariants } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Textarea } from "@/components/ui/textarea";
import { api } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import type {
  ApiErrorShape,
  AppSettings,
  BatchHostResult,
  CommandAssessment,
  HostProfile,
} from "@/types";

interface BatchViewProps {
  hosts: HostProfile[];
  sshSettings: AppSettings["ssh"];
  t: Dict;
}

interface GuardBlock {
  command: string;
  reason: string;
  confirmToken: string;
}

export function BatchView({ hosts, sshSettings, t }: BatchViewProps) {
  const [selected, setSelected] = useState<Set<string>>(() => new Set(hosts.slice(0, 2).map((h) => h.id)));
  const [command, setCommand] = useState("uname -a && uptime");
  const [concurrency, setConcurrency] = useState(String(sshSettings.defaultBatchConcurrency));
  const [timeoutSecs, setTimeoutSecs] = useState(String(sshSettings.defaultBatchTimeoutSecs));
  const [assessment, setAssessment] = useState<CommandAssessment>({
    level: "safe",
    reason: null,
    confirmToken: null,
  });
  const [running, setRunning] = useState(false);
  const [results, setResults] = useState<BatchHostResult[]>([]);
  const [guardBlock, setGuardBlock] = useState<GuardBlock | null>(null);

  useEffect(() => {
    let active = true;
    void api.batchAssess(command).then((a) => {
      if (active) setAssessment(a);
    });
    return () => {
      active = false;
    };
  }, [command]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void api.onBatchProgress((item) => {
      setResults((prev) => [...prev.filter((r) => r.hostId !== item.hostId), item]);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, []);

  function toggleHost(id: string) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  async function execute(confirmToken: string | null) {
    setRunning(true);
    setGuardBlock(null);
    setResults([]);
    try {
      const list = await api.batchRun({
        hostIds: Array.from(selected),
        command,
        maxConcurrency: Number.parseInt(concurrency, 10) || 5,
        timeoutSecs: Number.parseInt(timeoutSecs, 10) || 15,
        confirmToken,
      });
      setResults(list);
    } catch (err) {
      const e = err as ApiErrorShape;
      if (e?.code === "DANGEROUS_COMMAND_BLOCKED" && e.details) {
        setGuardBlock({
          command: String(e.details.command ?? command),
          reason: String(e.details.reason ?? "Dangerous command"),
          confirmToken: String(e.details.confirmToken ?? ""),
        });
      } else {
        toast.error(e?.message ?? String(err));
      }
    } finally {
      setRunning(false);
    }
  }

  const riskVariant =
    assessment.level === "safe"
      ? "success"
      : assessment.level === "caution"
        ? "warning"
        : "destructive";

  return (
    <div className="flex h-full flex-col p-6 gap-5">
      <div className="flex items-center justify-between">
        <h1 className="text-base font-semibold tracking-tight">{t.batchTitle}</h1>
        <Badge variant={riskVariant}>
          {assessment.level === "safe" ? (
            <ShieldCheck className="size-3.5" />
          ) : (
            <ShieldAlert className="size-3.5" />
          )}
          {assessment.level.toUpperCase()}
          {assessment.reason ? ` · ${assessment.reason}` : ""}
        </Badge>
      </div>

      <div className="flex min-h-0 flex-1 gap-4">
        {/* Left Target Host Picker */}
        <Card className="flex w-72 shrink-0 flex-col overflow-hidden">
          <div className="flex items-center justify-between border-b border-border px-3.5 py-2.5">
            <div className="flex items-center gap-2">
              <span className="text-xs font-semibold">{t.batchTargets}</span>
              <Badge variant="secondary" className="font-mono text-[10px]">
                {selected.size}/{hosts.length}
              </Badge>
            </div>
            <Button
              size="sm"
              variant="ghost"
              className="h-6 px-2 text-[11px]"
              onClick={() =>
                setSelected(
                  selected.size === hosts.length ? new Set() : new Set(hosts.map((h) => h.id)),
                )
              }
            >
              {selected.size === hosts.length && hosts.length > 0 ? t.batchClear : t.batchSelectAll}
            </Button>
          </div>
          <ScrollArea className="flex-1 p-2">
            <div className="space-y-1">
              {hosts.map((h) => {
                const checked = selected.has(h.id);
                return (
                  <button
                    key={h.id}
                    type="button"
                    onClick={() => toggleHost(h.id)}
                    className={`flex w-full items-center gap-2.5 rounded-lg border px-2.5 py-2 text-left transition-colors cursor-pointer ${
                      checked
                        ? "border-primary/35 bg-primary/10"
                        : "border-transparent hover:bg-accent"
                    }`}
                  >
                    <div
                      className={`flex size-5 shrink-0 items-center justify-center rounded-md ${
                        checked ? "bg-primary text-primary-foreground" : "bg-secondary text-muted-foreground"
                      }`}
                    >
                      {checked ? <Check className="size-3" /> : <Server className="size-3" />}
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-xs font-medium">{h.name}</div>
                      <div className="truncate font-mono text-[10.5px] text-muted-foreground">
                        {h.username}@{h.hostname}:{h.port}
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>
          </ScrollArea>
        </Card>

        {/* Right Command + Live Output */}
        <div className="flex min-h-0 flex-1 flex-col gap-4">
          <Card>
            <CardContent className="p-4 space-y-3">
              <div className="space-y-1.5">
                <Label>{t.batchCommand}</Label>
                <Textarea
                  className="font-mono text-xs min-h-[76px]"
                  value={command}
                  onChange={(e) => setCommand(e.target.value)}
                />
              </div>
              <div className="flex items-end justify-between gap-3">
                <div className="flex items-end gap-3">
                  <div className="w-28 space-y-1">
                    <Label>{t.batchConcurrency}</Label>
                    <Input
                      type="number"
                      className="font-mono"
                      value={concurrency}
                      onChange={(e) => setConcurrency(e.target.value)}
                    />
                  </div>
                  <div className="w-28 space-y-1">
                    <Label>{t.batchTimeout}</Label>
                    <Input
                      type="number"
                      className="font-mono"
                      value={timeoutSecs}
                      onChange={(e) => setTimeoutSecs(e.target.value)}
                    />
                  </div>
                </div>
                <Button
                  disabled={running || selected.size === 0 || !command.trim()}
                  onClick={() => void execute(null)}
                >
                  <Play className="size-3.5" />
                  {running ? t.batchRunning : t.batchRun}
                </Button>
              </div>
            </CardContent>
          </Card>

          <ScrollArea className="flex-1">
            {results.length === 0 ? (
              <Card>
                <CardContent className="py-12 text-center text-xs text-muted-foreground">
                  {t.batchEmpty}
                </CardContent>
              </Card>
            ) : (
              <div className="space-y-2.5 pr-1">
                {results.map((r) => (
                  <Card key={r.hostId}>
                    <CardContent className="p-3.5 space-y-2">
                      <div className="flex items-center justify-between">
                        <div className="flex items-center gap-2">
                          <span className="text-xs font-semibold">{r.hostName}</span>
                          <Badge
                            variant={
                              r.status === "success"
                                ? "success"
                                : r.status === "timed_out"
                                  ? "warning"
                                  : r.status === "failed"
                                    ? "destructive"
                                    : "default"
                            }
                          >
                            {r.status.toUpperCase()}
                          </Badge>
                        </div>
                        <span className="font-mono text-[11px] text-muted-foreground tabular-nums">
                          exit={r.exitCode ?? "—"} · {r.durationMs}ms
                        </span>
                      </div>
                      {r.error && (
                        <div className="rounded-md bg-destructive/10 px-2.5 py-1.5 text-xs text-destructive">
                          {r.error}
                        </div>
                      )}
                      {r.stdout && (
                        <pre className="overflow-x-auto rounded-lg border border-border bg-background/80 p-3 font-mono text-[11.5px] leading-relaxed text-foreground">
                          {r.stdout}
                        </pre>
                      )}
                      {r.stderr && (
                        <pre className="overflow-x-auto rounded-lg border border-destructive/25 bg-destructive/8 p-3 font-mono text-[11.5px] leading-relaxed text-destructive">
                          {r.stderr}
                        </pre>
                      )}
                    </CardContent>
                  </Card>
                ))}
              </div>
            )}
          </ScrollArea>
        </div>
      </div>

      {/* Backend CommandGuard Override AlertDialog */}
      <AlertDialog open={Boolean(guardBlock)} onOpenChange={(o) => !o && setGuardBlock(null)}>
        <AlertDialogContent className="border-destructive/50">
          <AlertDialogHeader>
            <div className="flex items-center gap-3">
              <div className="flex size-10 items-center justify-center rounded-xl border border-destructive/30 bg-destructive/12 text-destructive">
                <ShieldAlert className="size-5" />
              </div>
              <div>
                <AlertDialogTitle className="text-destructive">{t.guardTitle}</AlertDialogTitle>
                <AlertDialogDescription>{t.guardDesc}</AlertDialogDescription>
              </div>
            </div>
          </AlertDialogHeader>
          {guardBlock && (
            <div className="space-y-2">
              <div className="text-xs font-medium text-destructive">{guardBlock.reason}</div>
              <pre className="rounded-lg border border-border bg-muted/50 p-3 font-mono text-xs text-destructive">
                {guardBlock.command}
              </pre>
            </div>
          )}
          <AlertDialogFooter>
            <AlertDialogCancel>{t.cancel}</AlertDialogCancel>
            <AlertDialogAction
              className={buttonVariants({ variant: "destructive" })}
              onClick={() => guardBlock && void execute(guardBlock.confirmToken)}
            >
              {t.guardConfirm}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}
