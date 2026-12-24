import { useState } from "react";
import {
  AlertCircle,
  CheckCircle2,
  Download,
  ExternalLink,
  RefreshCw,
  ShieldCheck,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Progress } from "@/components/ui/progress";
import { ScrollArea } from "@/components/ui/scroll-area";
import { api } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import {
  downloadAndInstallUpdate,
  relaunchApp,
  type UpdateCandidate,
  type UpdateDownloadProgress,
} from "@/lib/updater";
import { formatBytes } from "@/lib/utils";

interface UpdateDialogProps {
  open: boolean;
  candidate: UpdateCandidate | null;
  t: Dict;
  onOpenChange: (open: boolean) => void;
  onSkipVersion: (version: string) => void;
}

export function UpdateDialog({
  open,
  candidate,
  t,
  onOpenChange,
  onSkipVersion,
}: UpdateDialogProps) {
  const [phase, setPhase] = useState<"idle" | "downloading" | "installed" | "error">("idle");
  const [progress, setProgress] = useState<UpdateDownloadProgress>({
    downloadedBytes: 0,
    totalBytes: null,
    percent: null,
  });
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  if (!candidate) return null;

  async function handleAutoInstall() {
    if (!candidate) return;
    setPhase("downloading");
    setErrorMsg(null);
    setProgress({ downloadedBytes: 0, totalBytes: null, percent: 0 });
    try {
      await downloadAndInstallUpdate(candidate, setProgress);
      setPhase("installed");
    } catch (err) {
      setPhase("error");
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (phase === "downloading") return;
        onOpenChange(next);
      }}
    >
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-3">
            <img src="/app-icon.png" alt="KiteSSH" className="size-9 rounded-xl shadow-xs" />
            <div className="space-y-0.5">
              <div className="flex items-center gap-2">
                <span>{t.updateAvailable}</span>
                <Badge variant="default" className="font-mono">
                  v{candidate.version}
                </Badge>
              </div>
              <div className="flex items-center gap-2 text-xs font-normal text-muted-foreground">
                <span className="font-mono">
                  v{candidate.currentVersion} → v{candidate.version}
                </span>
                <Badge
                  variant={candidate.canAutoInstall ? "success" : "outline"}
                  className="text-[10px]"
                >
                  {candidate.canAutoInstall ? (
                    <>
                      <ShieldCheck className="mr-1 size-3" />
                      {t.updateSignedBadge}
                    </>
                  ) : (
                    t.updateManualBadge
                  )}
                </Badge>
              </div>
            </div>
          </DialogTitle>
        </DialogHeader>

        <div className="space-y-3">
          <div className="space-y-1.5">
            <div className="text-xs font-medium text-muted-foreground">{t.updateNotesTitle}</div>
            <ScrollArea className="max-h-48 rounded-lg border border-border bg-muted/40 p-3">
              <pre className="whitespace-pre-wrap font-sans text-xs leading-relaxed text-foreground">
                {candidate.notes.trim() || t.updateNoNotes}
              </pre>
            </ScrollArea>
          </div>

          {phase === "downloading" && (
            <div className="space-y-2 rounded-lg border border-border bg-muted/40 p-3 text-xs">
              <div className="flex items-center justify-between">
                <span className="font-medium">{t.updateDownloading}</span>
                <span className="font-mono text-muted-foreground tabular-nums">
                  {progress.percent !== null ? `${progress.percent}%` : formatBytes(progress.downloadedBytes)}
                </span>
              </div>
              <Progress value={progress.percent ?? 35} />
              {progress.totalBytes && (
                <div className="font-mono text-[11px] text-muted-foreground tabular-nums">
                  {formatBytes(progress.downloadedBytes)} / {formatBytes(progress.totalBytes)}
                </div>
              )}
            </div>
          )}

          {phase === "installed" && (
            <div
              role="status"
              className="flex items-center gap-2 rounded-lg border border-emerald-600/30 bg-emerald-500/10 p-3 text-xs font-medium text-emerald-700 dark:text-emerald-400"
            >
              <CheckCircle2 className="size-4 shrink-0" />
              <span>{t.updateReadyRestart}</span>
            </div>
          )}

          {phase === "error" && errorMsg && (
            <div
              role="alert"
              className="flex items-start gap-2 rounded-lg border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive"
            >
              <AlertCircle className="mt-0.5 size-4 shrink-0" />
              <span className="break-all">{errorMsg}</span>
            </div>
          )}
        </div>

        <DialogFooter className="flex flex-wrap items-center justify-between gap-2 sm:justify-between">
          <div>
            {phase !== "downloading" && phase !== "installed" && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="text-muted-foreground"
                onClick={() => {
                  onSkipVersion(candidate.version);
                  onOpenChange(false);
                }}
              >
                {t.updateSkipVersion}
              </Button>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {phase !== "downloading" && phase !== "installed" && (
              <Button type="button" variant="outline" size="sm" onClick={() => onOpenChange(false)}>
                {t.updateLater}
              </Button>
            )}

            <Button
              type="button"
              variant={candidate.canAutoInstall && phase !== "error" ? "outline" : "default"}
              size="sm"
              onClick={() => void api.openReleaseUrl(candidate.releaseUrl)}
            >
              <ExternalLink className="size-3.5" />
              {t.updateOpenGithub}
            </Button>

            {candidate.canAutoInstall && phase !== "installed" && (
              <Button
                type="button"
                size="sm"
                disabled={phase === "downloading"}
                onClick={() => void handleAutoInstall()}
              >
                <Download className="size-3.5" />
                {t.updateDownloadInstall}
              </Button>
            )}

            {phase === "installed" && (
              <Button type="button" size="sm" onClick={() => void relaunchApp()}>
                <RefreshCw className="size-3.5" />
                {t.updateRestartNow}
              </Button>
            )}
          </div>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
