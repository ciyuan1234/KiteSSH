import { useEffect, useState } from "react";
import { Copy, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { api } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import type { ApiErrorShape, KnownHostRecord } from "@/types";

interface KnownHostsViewProps {
  t: Dict;
}

export function KnownHostsView({ t }: KnownHostsViewProps) {
  const [records, setRecords] = useState<KnownHostRecord[]>([]);

  async function refresh() {
    try {
      setRecords(await api.knownHostsList());
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  useEffect(() => {
    void refresh();
  }, []);

  async function handleRevoke(r: KnownHostRecord) {
    await api.knownHostsRemove(r.host, r.port, r.keyType);
    toast.success(`Revoked ${r.host}:${r.port}`);
    await refresh();
  }

  return (
    <ScrollArea className="h-full">
      <div className="mx-auto max-w-5xl space-y-6 p-6">
        <div className="flex items-center justify-between">
          <h1 className="text-base font-semibold tracking-tight">{t.knownHostsTitle}</h1>
          <div className="flex items-center gap-2">
            <Badge variant="secondary" className="font-mono">
              {records.length}
            </Badge>
            <Button size="sm" variant="outline" onClick={() => void refresh()}>
              <RefreshCw className="size-3.5" />
              {t.refresh}
            </Button>
          </div>
        </div>

        <Card>
          {records.length === 0 ? (
            <CardContent className="flex flex-col items-center justify-center gap-2 py-12 text-center text-xs text-muted-foreground">
              <ShieldCheck className="size-6 opacity-50" />
              <span>{t.knownHostsEmpty}</span>
            </CardContent>
          ) : (
            <Table>
              <TableHeader>
                <TableRow className="hover:bg-transparent">
                  <TableHead>{t.endpoint}</TableHead>
                  <TableHead>{t.algorithm}</TableHead>
                  <TableHead>SHA-256 Fingerprint</TableHead>
                  <TableHead className="w-28 text-right">{t.colActions}</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {records.map((r) => (
                  <TableRow key={`${r.host}:${r.port}:${r.keyType}`}>
                    <TableCell className="font-mono font-medium">
                      <div className="flex items-center gap-2">
                        <ShieldCheck className="size-3.5 text-emerald-500" />
                        <span>
                          {r.host}:{r.port}
                        </span>
                      </div>
                    </TableCell>
                    <TableCell>
                      <Badge variant="outline" className="font-mono text-[10.5px]">
                        {r.keyType}
                      </Badge>
                    </TableCell>
                    <TableCell className="font-mono text-[11px] text-muted-foreground">
                      {r.fingerprint}
                    </TableCell>
                    <TableCell className="text-right">
                      <div className="flex justify-end gap-1">
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          onClick={() => {
                            void navigator.clipboard.writeText(r.fingerprint);
                            toast.success("Fingerprint copied");
                          }}
                        >
                          <Copy className="size-3.5" />
                        </Button>
                        <Button
                          size="sm"
                          variant="destructive"
                          className="h-6 px-2 text-[11px]"
                          onClick={() => void handleRevoke(r)}
                        >
                          <Trash2 className="size-3" />
                          {t.revoke}
                        </Button>
                      </div>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>
      </div>
    </ScrollArea>
  );
}
