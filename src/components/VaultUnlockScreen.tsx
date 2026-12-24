import { useState } from "react";
import { KeyRound, Lock, Terminal } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { api } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import type { ApiErrorShape, VaultOverview } from "@/types";

interface VaultUnlockScreenProps {
  keychainAvailable: boolean;
  t: Dict;
  onUnlocked: (overview: VaultOverview) => void;
}

export function VaultUnlockScreen({ keychainAvailable, t, onUnlocked }: VaultUnlockScreenProps) {
  const [password, setPassword] = useState("");
  const [loading, setLoading] = useState(false);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setLoading(true);
    try {
      const ov = await api.vaultUnlock(password);
      onUnlocked(ov);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleKeychain() {
    setLoading(true);
    try {
      const ov = await api.vaultUnlockKeychain();
      onUnlocked(ov);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setLoading(false);
    }
  }

  return (
    <div className="flex h-full w-full flex-col items-center justify-center p-8">
      <div
        data-tauri-drag-region
        className="fixed inset-x-0 top-0 h-10"
      />
      <div className="mb-6 flex flex-col items-center gap-3 text-center">
        <div className="flex size-12 items-center justify-center rounded-2xl border border-primary/30 bg-primary/12 text-primary shadow-sm">
          <Terminal className="size-6" />
        </div>
        <div>
          <h1 className="text-xl font-semibold tracking-tight">{t.unlockTitle}</h1>
          <p className="mt-1 max-w-sm text-xs text-muted-foreground">{t.unlockDesc}</p>
        </div>
      </div>

      <Card className="w-full max-w-sm shadow-xl">
        <CardContent className="pt-5 space-y-4">
          {keychainAvailable && (
            <>
              <Button className="w-full" disabled={loading} onClick={handleKeychain}>
                <KeyRound className="size-4" />
                {t.unlockKeychain}
              </Button>
              <div className="flex items-center gap-3 text-[11px] text-muted-foreground">
                <div className="h-px flex-1 bg-border" />
                <span>OR</span>
                <div className="h-px flex-1 bg-border" />
              </div>
            </>
          )}
          <form onSubmit={handleSubmit} className="space-y-3">
            <div className="space-y-1.5">
              <Label>{t.masterPassword}</Label>
              <Input
                type="password"
                autoFocus
                placeholder="••••••••"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </div>
            <Button
              type="submit"
              variant={keychainAvailable ? "secondary" : "default"}
              className="w-full"
              disabled={loading || !password}
            >
              <Lock className="size-3.5" />
              {t.unlockBtn}
            </Button>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
