import { useEffect, useState } from "react";
import { ShieldAlert, ShieldCheck } from "lucide-react";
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
import { buttonVariants } from "@/components/ui/button";
import type { Dict } from "@/lib/i18n";
import type { HostKeyPrompt } from "@/types";

interface HostKeyDialogProps {
  prompt: HostKeyPrompt | null;
  t: Dict;
  onTrust: (prompt: HostKeyPrompt) => void;
  onCancel: () => void;
}

export function HostKeyDialog({ prompt, t, onTrust, onCancel }: HostKeyDialogProps) {
  const [mitmConfirmed, setMitmConfirmed] = useState(false);

  useEffect(() => {
    setMitmConfirmed(false);
  }, [prompt]);

  if (!prompt) return null;
  const isMitm = prompt.isMismatch;

  return (
    <AlertDialog open={Boolean(prompt)} onOpenChange={(o) => !o && onCancel()}>
      <AlertDialogContent className={isMitm ? "border-destructive/60" : undefined}>
        <AlertDialogHeader>
          <div className="flex items-center gap-3">
            <div
              className={`flex size-10 shrink-0 items-center justify-center rounded-xl border ${
                isMitm
                  ? "border-destructive/40 bg-destructive/12 text-destructive"
                  : "border-primary/30 bg-primary/12 text-primary"
              }`}
            >
              {isMitm ? <ShieldAlert className="size-5" /> : <ShieldCheck className="size-5" />}
            </div>
            <div>
              <AlertDialogTitle className={isMitm ? "text-destructive" : undefined}>
                {isMitm ? t.mitmTitle : t.tofuTitle}
              </AlertDialogTitle>
              <AlertDialogDescription>
                {isMitm ? t.mitmDesc : t.tofuDesc}
              </AlertDialogDescription>
            </div>
          </div>
        </AlertDialogHeader>

        <div className="space-y-2 rounded-lg border border-border bg-muted/45 p-3.5 text-xs">
          <div className="flex items-center justify-between gap-4">
            <span className="text-muted-foreground">{t.endpoint}</span>
            <span className="font-mono font-medium">
              {prompt.host}:{prompt.port}
            </span>
          </div>
          <div className="flex items-center justify-between gap-4">
            <span className="text-muted-foreground">{t.algorithm}</span>
            <span className="font-mono">{prompt.keyType}</span>
          </div>
          {prompt.expectedFingerprint && (
            <div className="flex flex-col gap-0.5 pt-1.5 border-t border-border">
              <span className="text-muted-foreground">{t.expectedFp}</span>
              <span className="font-mono text-emerald-700 dark:text-emerald-400 break-all">
                {prompt.expectedFingerprint}
              </span>
            </div>
          )}
          <div className="flex flex-col gap-0.5 pt-1.5 border-t border-border">
            <span className="text-muted-foreground">{t.receivedFp}</span>
            <span
              className={`font-mono break-all ${isMitm ? "text-destructive font-medium" : "text-primary"}`}
            >
              {prompt.fingerprint}
            </span>
          </div>
        </div>

        {isMitm && (
          <label className="flex items-start gap-2.5 rounded-lg border border-destructive/35 bg-destructive/8 p-3 text-xs text-foreground cursor-pointer">
            <input
              type="checkbox"
              checked={mitmConfirmed}
              onChange={(e) => setMitmConfirmed(e.target.checked)}
              className="mt-0.5 size-4 accent-destructive cursor-pointer"
            />
            <span className="leading-relaxed">{t.mitmConfirmCheck}</span>
          </label>
        )}

        <AlertDialogFooter>
          <AlertDialogCancel onClick={onCancel}>{t.abort}</AlertDialogCancel>
          <AlertDialogAction
            disabled={isMitm && !mitmConfirmed}
            className={isMitm ? buttonVariants({ variant: "destructive" }) : undefined}
            onClick={(e) => {
              if (isMitm && !mitmConfirmed) {
                e.preventDefault();
                return;
              }
              onTrust(prompt);
            }}
          >
            {isMitm ? t.replaceConnect : t.trustConnect}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
