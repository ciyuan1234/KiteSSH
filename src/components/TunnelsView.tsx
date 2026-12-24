import { useEffect, useState } from "react";
import { ArrowRight, Copy, Network, Play, Plus, Square, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { api } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import { formatBytes } from "@/lib/utils";
import type { ApiErrorShape, HostProfile, TunnelStatus } from "@/types";

interface TunnelsViewProps {
  hosts: HostProfile[];
  t: Dict;
}

export function TunnelsView({ hosts, t }: TunnelsViewProps) {
  const [tunnels, setTunnels] = useState<TunnelStatus[]>([]);
  const [hostId, setHostId] = useState<string>(hosts[0]?.id ?? "");
  const [name, setName] = useState("internal-http");
  const [localAddr, setLocalAddr] = useState("127.0.0.1");
  const [localPort, setLocalPort] = useState("18080");
  const [remoteHost, setRemoteHost] = useState("127.0.0.1");
  const [remotePort, setRemotePort] = useState("8080");

  useEffect(() => {
    if (!hostId && hosts[0]) setHostId(hosts[0].id);
  }, [hosts, hostId]);

  async function refresh() {
    try {
      setTunnels(await api.tunnelList());
    } catch {
      // Ignore transient poll errors
    }
  }

  useEffect(() => {
    void refresh();
    const id = window.setInterval(() => void refresh(), 2500);
    return () => window.clearInterval(id);
  }, []);

  async function handleAdd(e: React.FormEvent) {
    e.preventDefault();
    if (!hostId) return;
    try {
      await api.tunnelSave({
        id: crypto.randomUUID(),
        hostId,
        name: name.trim() || "tunnel",
        localAddr: localAddr.trim() || "127.0.0.1",
        localPort: Number.parseInt(localPort, 10) || 0,
        remoteHost: remoteHost.trim() || "127.0.0.1",
        remotePort: Number.parseInt(remotePort, 10) || 80,
      });
      toast.success("Forwarding rule saved");
      await refresh();
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function toggleTunnel(st: TunnelStatus) {
    try {
      if (st.active) {
        await api.tunnelStop(st.spec.id);
      } else {
        await api.tunnelStart(st.spec);
      }
      await refresh();
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function handleDelete(id: string) {
    await api.tunnelDelete(id);
    await refresh();
  }

  const activeCount = tunnels.filter((x) => x.active).length;

  return (
    <ScrollArea className="h-full">
      <div className="mx-auto max-w-5xl space-y-6 p-6">
        <div className="flex items-center justify-between">
          <h1 className="text-base font-semibold tracking-tight">{t.tunnelsTitle}</h1>
          <Badge variant={activeCount > 0 ? "success" : "secondary"}>
            {activeCount} {t.tunnelActive}
          </Badge>
        </div>

        <Card>
          <CardContent className="p-4">
            <form onSubmit={handleAdd} className="grid grid-cols-12 items-end gap-3">
              <div className="col-span-2 space-y-1.5">
                <Label>{t.tunnelVia}</Label>
                <Select value={hostId} onValueChange={setHostId}>
                  <SelectTrigger>
                    <SelectValue placeholder="Select server" />
                  </SelectTrigger>
                  <SelectContent>
                    {hosts.map((h) => (
                      <SelectItem key={h.id} value={h.id}>
                        {h.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              <div className="col-span-2 space-y-1.5">
                <Label>{t.tunnelName}</Label>
                <Input value={name} onChange={(e) => setName(e.target.value)} />
              </div>
              <div className="col-span-3 space-y-1.5">
                <Label>{t.tunnelLocal}</Label>
                <div className="flex gap-1.5">
                  <Input
                    className="flex-1 min-w-0 font-mono text-xs"
                    value={localAddr}
                    onChange={(e) => setLocalAddr(e.target.value)}
                  />
                  <Input
                    className="w-[74px] shrink-0 font-mono text-xs"
                    value={localPort}
                    onChange={(e) => setLocalPort(e.target.value)}
                  />
                </div>
              </div>
              <div className="col-span-3 space-y-1.5">
                <Label>{t.tunnelRemote}</Label>
                <div className="flex gap-1.5">
                  <Input
                    className="flex-1 min-w-0 font-mono text-xs"
                    value={remoteHost}
                    onChange={(e) => setRemoteHost(e.target.value)}
                  />
                  <Input
                    className="w-[74px] shrink-0 font-mono text-xs"
                    value={remotePort}
                    onChange={(e) => setRemotePort(e.target.value)}
                  />
                </div>
              </div>
              <div className="col-span-2">
                <Button type="submit" className="w-full" disabled={!hostId}>
                  <Plus className="size-3.5" />
                  {t.tunnelAdd}
                </Button>
              </div>
            </form>
          </CardContent>
        </Card>

        {tunnels.length === 0 ? (
          <Card>
            <CardContent className="flex flex-col items-center justify-center gap-2 py-12 text-center text-xs text-muted-foreground">
              <Network className="size-6 opacity-50" />
              <span>{t.tunnelEmpty}</span>
            </CardContent>
          </Card>
        ) : (
          <div className="space-y-2.5">
            {tunnels.map((st) => {
              const hostName = hosts.find((h) => h.id === st.spec.hostId)?.name ?? st.spec.hostId;
              const localEp = `${st.spec.localAddr}:${st.boundPort ?? st.spec.localPort}`;
              const remoteEp = `${st.spec.remoteHost}:${st.spec.remotePort}`;
              return (
                <Card key={st.spec.id} className={st.active ? "border-emerald-500/35" : undefined}>
                  <CardContent className="flex items-center justify-between gap-4 p-4">
                    <div className="space-y-2">
                      <div className="flex items-center gap-2">
                        <span className="text-sm font-semibold">{st.spec.name}</span>
                        <Badge variant={st.active ? "success" : "secondary"}>
                          <span
                            className={`size-1.5 rounded-full ${st.active ? "bg-emerald-500" : "bg-muted-foreground"}`}
                          />
                          {st.active ? t.tunnelActive : t.tunnelStopped}
                        </Badge>
                        <Badge variant="outline">{hostName}</Badge>
                      </div>
                      <div className="flex items-center gap-3 font-mono text-xs tabular-nums">
                        <span className="inline-flex items-center gap-2 rounded-md border border-border bg-muted/40 px-2.5 py-0.5">
                          <span>{localEp}</span>
                          <ArrowRight className="size-3 text-primary" />
                          <span>{remoteEp}</span>
                        </span>
                        <span className="text-muted-foreground">{st.activeConnections} conns</span>
                        <span className="text-primary">↑ {formatBytes(st.bytesUp)}</span>
                        <span className="text-emerald-500">↓ {formatBytes(st.bytesDown)}</span>
                      </div>
                    </div>

                    <div className="flex items-center gap-1.5">
                      <Button
                        size="icon-sm"
                        variant="ghost"
                        onClick={() => {
                          void navigator.clipboard.writeText(localEp);
                          toast.success(`Copied ${localEp}`);
                        }}
                      >
                        <Copy className="size-3.5" />
                      </Button>
                      <Button
                        size="sm"
                        variant={st.active ? "destructive" : "default"}
                        onClick={() => void toggleTunnel(st)}
                      >
                        {st.active ? <Square className="size-3" /> : <Play className="size-3" />}
                        {st.active ? t.tunnelStop : t.tunnelStart}
                      </Button>
                      <Button
                        size="icon-sm"
                        variant="ghost"
                        className="hover:text-destructive"
                        onClick={() => void handleDelete(st.spec.id)}
                      >
                        <Trash2 className="size-3.5" />
                      </Button>
                    </div>
                  </CardContent>
                </Card>
              );
            })}
          </div>
        )}
      </div>
    </ScrollArea>
  );
}
