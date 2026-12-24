import { useEffect, useMemo, useState } from "react";
import { CornerDownLeft, Play, Plus, Search, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Switch } from "@/components/ui/switch";
import { api } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import type { ApiErrorShape, CommandSnippet } from "@/types";

interface SnippetsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  t: Dict;
  onSend: (command: string, autoEnter: boolean) => void;
}

export function SnippetsDialog({ open, onOpenChange, t, onSend }: SnippetsDialogProps) {
  const [snippets, setSnippets] = useState<CommandSnippet[]>([]);
  const [query, setQuery] = useState("");
  const [adding, setAdding] = useState(false);
  const [name, setName] = useState("");
  const [command, setCommand] = useState("");
  const [category, setCategory] = useState("Ops");
  const [autoEnter, setAutoEnter] = useState(true);

  useEffect(() => {
    if (!open) return;
    void api
      .snippetsLoad()
      .then(setSnippets)
      .catch((err) => toast.error((err as ApiErrorShape)?.message ?? String(err)));
  }, [open]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return snippets;
    return snippets.filter(
      (s) =>
        s.name.toLowerCase().includes(q) ||
        s.command.toLowerCase().includes(q) ||
        s.category.toLowerCase().includes(q),
    );
  }, [snippets, query]);

  async function persist(next: CommandSnippet[]) {
    setSnippets(next);
    try {
      await api.snippetsSave(next);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function handleAdd(e: React.FormEvent) {
    e.preventDefault();
    if (!name.trim() || !command.trim()) return;
    const item: CommandSnippet = {
      id: crypto.randomUUID(),
      name: name.trim(),
      command: command.trim(),
      category: category.trim() || "Ops",
      autoEnter,
    };
    await persist([item, ...snippets]);
    setName("");
    setCommand("");
    setAdding(false);
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl max-h-[82vh] flex flex-col">
        <DialogHeader>
          <DialogTitle className="flex items-center justify-between pr-9">
            <span>{t.snippets}</span>
            <Button size="sm" variant={adding ? "secondary" : "outline"} onClick={() => setAdding((v) => !v)}>
              <Plus className="size-3.5" />
              {t.snippetAdd}
            </Button>
          </DialogTitle>
        </DialogHeader>

        {adding && (
          <form
            onSubmit={handleAdd}
            className="space-y-3 rounded-xl border border-border bg-muted/40 p-3.5"
          >
            <div className="grid grid-cols-3 gap-2.5">
              <div className="col-span-2 space-y-1">
                <Label>{t.snippetName}</Label>
                <Input
                  required
                  placeholder="Nginx Reload"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                />
              </div>
              <div className="space-y-1">
                <Label>{t.snippetCat}</Label>
                <Input
                  placeholder="Web"
                  value={category}
                  onChange={(e) => setCategory(e.target.value)}
                />
              </div>
            </div>
            <div className="space-y-1">
              <Label>{t.snippetCmd}</Label>
              <Input
                required
                className="font-mono text-xs"
                placeholder="sudo nginx -t && sudo systemctl reload nginx"
                value={command}
                onChange={(e) => setCommand(e.target.value)}
              />
            </div>
            <div className="flex items-center justify-between pt-0.5">
              <label className="flex items-center gap-2 text-xs text-muted-foreground cursor-pointer">
                <Switch checked={autoEnter} onCheckedChange={setAutoEnter} />
                <span>{t.snippetAutoEnter}</span>
              </label>
              <div className="flex gap-1.5">
                <Button type="button" size="sm" variant="ghost" onClick={() => setAdding(false)}>
                  {t.cancel}
                </Button>
                <Button type="submit" size="sm">
                  {t.save}
                </Button>
              </div>
            </div>
          </form>
        )}

        <div className="relative">
          <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
          <Input
            className="pl-8"
            placeholder={t.searchPlaceholder}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>

        <ScrollArea className="min-h-0 flex-1 max-h-[360px] pr-1">
          <div className="space-y-1.5">
            {filtered.map((s) => (
              <div
                key={s.id}
                className="group flex items-center justify-between gap-3 rounded-lg border border-border bg-card/70 px-3 py-2 transition-colors hover:bg-card"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-xs font-medium">{s.name}</span>
                    <Badge variant="outline" className="text-[10px] px-1.5 py-0">
                      {s.category}
                    </Badge>
                    {s.autoEnter && (
                      <CornerDownLeft className="size-3 text-muted-foreground" />
                    )}
                  </div>
                  <div className="truncate font-mono text-[11px] text-muted-foreground">
                    {s.command}
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-1">
                  <Button
                    size="sm"
                    variant="secondary"
                    className="h-7 px-2.5 text-[11px]"
                    onClick={() => {
                      onSend(s.command, s.autoEnter);
                      onOpenChange(false);
                    }}
                  >
                    <Play className="size-3" />
                    {t.snippetRun}
                  </Button>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    className="opacity-0 group-hover:opacity-100 hover:text-destructive"
                    onClick={() => void persist(snippets.filter((x) => x.id !== s.id))}
                  >
                    <Trash2 className="size-3.5" />
                  </Button>
                </div>
              </div>
            ))}
          </div>
        </ScrollArea>
      </DialogContent>
    </Dialog>
  );
}
