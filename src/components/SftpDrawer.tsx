import { useEffect, useState } from "react";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import {
  ArrowUp,
  Check,
  ChevronRight,
  Compass,
  Download,
  File,
  FilePenLine,
  Folder,
  FolderOpen,
  FolderPlus,
  Pencil,
  RefreshCw,
  Save,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Progress } from "@/components/ui/progress";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Switch } from "@/components/ui/switch";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { api, isTauri } from "@/lib/api";
import type { Dict } from "@/lib/i18n";
import { formatBytes } from "@/lib/utils";
import type { ApiErrorShape, AppSettings, SftpEntry, TransferProgress } from "@/types";

interface SftpDrawerProps {
  hostId: string;
  settings: AppSettings["sftp"];
  t: Dict;
}

const QUICK_PATHS = [
  { label: "~ (Home)", path: "." },
  { label: "/ (Root)", path: "/" },
  { label: "/etc", path: "/etc" },
  { label: "/var/log", path: "/var/log" },
  { label: "/tmp", path: "/tmp" },
];

function joinRemote(base: string, name: string): string {
  return base === "/" ? `/${name}` : `${base.replace(/\/+$/, "")}/${name}`;
}

function parentRemote(path: string): string {
  if (path === "/" || path === ".") return "/";
  const trimmed = path.replace(/\/+$/, "");
  const idx = trimmed.lastIndexOf("/");
  return idx <= 0 ? "/" : trimmed.slice(0, idx);
}

export function SftpDrawer({ hostId, settings, t }: SftpDrawerProps) {
  const [path, setPath] = useState(".");
  const [editingPath, setEditingPath] = useState(false);
  const [pathDraft, setPathDraft] = useState("");
  const [entries, setEntries] = useState<SftpEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [resume, setResume] = useState(settings.resumeByDefault);
  const [showMkdir, setShowMkdir] = useState(false);
  const [newDirName, setNewDirName] = useState("");
  const [renaming, setRenaming] = useState<SftpEntry | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [transfers, setTransfers] = useState<Record<string, TransferProgress>>({});

  // Inline Remote Text Editor State
  const [editorEntry, setEditorEntry] = useState<SftpEntry | null>(null);
  const [editorOriginal, setEditorOriginal] = useState("");
  const [editorContent, setEditorContent] = useState("");
  const [editorLoading, setEditorLoading] = useState(false);
  const [editorSaving, setEditorSaving] = useState(false);

  async function loadDir(target: string) {
    setLoading(true);
    try {
      const res = await api.sftpList(hostId, target);
      setPath(res.canonicalPath);
      setEntries(res.entries);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void loadDir(".");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hostId]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void api
      .onSftpProgress((p) => {
        if (p.hostId !== hostId) return;
        setTransfers((prev) => ({ ...prev, [p.transferId]: p }));
        if (p.state.status === "completed") {
          void loadDir(path);
        }
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => unlisten?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hostId, path]);

  async function handleMkdir(e: React.FormEvent) {
    e.preventDefault();
    if (!newDirName.trim()) return;
    try {
      await api.sftpMkdir(hostId, joinRemote(path, newDirName.trim()));
      setNewDirName("");
      setShowMkdir(false);
      await loadDir(path);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function handleRenameSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!renaming || !renameDraft.trim()) return;
    const nextName = renameDraft.trim();
    if (nextName === renaming.name) {
      setRenaming(null);
      return;
    }
    try {
      await api.sftpRename(hostId, renaming.path, joinRemote(parentRemote(renaming.path), nextName));
      toast.success(`${renaming.name} → ${nextName}`);
      setRenaming(null);
      await loadDir(path);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function openTextEditor(entry: SftpEntry) {
    setEditorEntry(entry);
    setEditorLoading(true);
    setEditorOriginal("");
    setEditorContent("");
    try {
      const content = await api.sftpReadText(hostId, entry.path);
      setEditorOriginal(content);
      setEditorContent(content);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
      setEditorEntry(null);
    } finally {
      setEditorLoading(false);
    }
  }

  async function saveTextEditor() {
    if (!editorEntry) return;
    setEditorSaving(true);
    try {
      await api.sftpWriteText(hostId, editorEntry.path, editorContent);
      setEditorOriginal(editorContent);
      toast.success(`Saved ${editorEntry.name}`);
      await loadDir(path);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    } finally {
      setEditorSaving(false);
    }
  }

  async function handleUpload() {
    if (!isTauri()) {
      toast.info("Upload uses native OS file picker in desktop app");
      return;
    }
    const picked = await openFileDialog({ multiple: false, directory: false });
    if (!picked || typeof picked !== "string") return;
    const filename = picked.split(/[\\/]/).pop() ?? "upload.bin";
    try {
      await api.sftpUpload(hostId, picked, joinRemote(path, filename), resume);
      toast.success(`Uploaded ${filename}`);
      await loadDir(path);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function handleDownload(entry: SftpEntry) {
    if (!isTauri()) {
      toast.info(`Preview: download ${entry.name}`);
      return;
    }
    const dir = settings.defaultDownloadDir.replace(/\/+$/, "");
    const dest = `${dir}/${entry.name}`;
    try {
      await api.sftpDownload(hostId, entry.path, dest, resume);
      toast.success(`Saved to ${dest}`, {
        action: {
          label: t.sftpOpenFolder,
          onClick: () => void api.revealLocalPath(dir),
        },
      });
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  async function handleDelete(entry: SftpEntry) {
    try {
      await api.sftpRemove(hostId, entry.path, entry.isDir);
      toast.success(`Removed ${entry.name}`);
      await loadDir(path);
    } catch (err) {
      toast.error((err as ApiErrorShape)?.message ?? String(err));
    }
  }

  const visibleEntries = entries.filter((e) => settings.showHiddenFiles || !e.name.startsWith("."));
  const transferList = Object.values(transfers);
  const segments = path === "/" ? [] : path.split("/").filter(Boolean);
  const editorDirty = editorContent !== editorOriginal;

  return (
    <div className="flex h-full flex-col bg-sidebar border-t border-sidebar-border">
      {/* Toolbar with Quick Paths + Editable Breadcrumb Bar */}
      <div className="flex h-10 shrink-0 items-center justify-between gap-2 overflow-x-auto border-b border-sidebar-border px-3">
        <div className="flex min-w-0 flex-1 items-center gap-1.5">
          <FolderOpen className="size-3.5 shrink-0 text-primary" />
          <span className="text-xs font-semibold shrink-0 whitespace-nowrap">{t.sftpTitle}</span>

          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button size="icon-xs" variant="ghost" className="shrink-0" title={t.sftpQuickJump}>
                <Compass className="size-3.5" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start">
              {QUICK_PATHS.map((qp) => (
                <DropdownMenuItem key={qp.path} onClick={() => void loadDir(qp.path)}>
                  <span className="font-mono text-xs">{qp.label}</span>
                </DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>

          <Button
            size="icon-xs"
            variant="ghost"
            className="shrink-0"
            onClick={() => void loadDir(parentRemote(path))}
          >
            <ArrowUp className="size-3.5" />
          </Button>

          {editingPath ? (
            <form
              className="flex min-w-0 flex-1 items-center gap-1"
              onSubmit={(e) => {
                e.preventDefault();
                setEditingPath(false);
                if (pathDraft.trim()) void loadDir(pathDraft.trim());
              }}
            >
              <Input
                autoFocus
                className="h-6 flex-1 font-mono text-[11px]"
                value={pathDraft}
                onChange={(e) => setPathDraft(e.target.value)}
                onBlur={() => setEditingPath(false)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") setEditingPath(false);
                }}
              />
            </form>
          ) : (
            <div
              onDoubleClick={() => {
                setPathDraft(path);
                setEditingPath(true);
              }}
              className="flex min-w-0 flex-1 items-center gap-0.5 overflow-x-auto rounded-md border border-border bg-card/60 px-2 py-0.5 font-mono text-[11px]"
            >
              <button
                type="button"
                className="hover:text-primary cursor-pointer"
                onClick={() => void loadDir("/")}
              >
                /
              </button>
              {segments.map((seg, i) => {
                const segPath = "/" + segments.slice(0, i + 1).join("/");
                return (
                  <span key={segPath} className="flex items-center gap-0.5 shrink-0">
                    <ChevronRight className="size-3 text-muted-foreground" />
                    <button
                      type="button"
                      className="hover:text-primary cursor-pointer"
                      onClick={() => void loadDir(segPath)}
                    >
                      {seg}
                    </button>
                  </span>
                );
              })}
              <button
                type="button"
                className="ml-auto pl-2 text-muted-foreground/60 hover:text-foreground cursor-pointer"
                onClick={() => {
                  setPathDraft(path);
                  setEditingPath(true);
                }}
                title="Edit path"
              >
                <Pencil className="size-2.5" />
              </button>
            </div>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-2">
          <label className="flex items-center gap-1.5 text-[11px] text-muted-foreground cursor-pointer">
            <Switch checked={resume} onCheckedChange={setResume} />
            <span>{t.sftpResume}</span>
          </label>
          <Button size="sm" onClick={() => void handleUpload()}>
            <Upload className="size-3.5" />
            {t.sftpUpload}
          </Button>
          <Button size="sm" variant="outline" onClick={() => setShowMkdir((v) => !v)}>
            <FolderPlus className="size-3.5" />
            {t.sftpMkdir}
          </Button>
          <Button size="icon-sm" variant="ghost" disabled={loading} onClick={() => void loadDir(path)}>
            <RefreshCw className={`size-3.5 ${loading ? "animate-spin" : ""}`} />
          </Button>
        </div>
      </div>

      {showMkdir && (
        <form
          onSubmit={handleMkdir}
          className="flex items-center gap-2 border-b border-border bg-muted/40 px-3 py-1.5"
        >
          <Input
            autoFocus
            className="h-7 max-w-xs font-mono text-xs"
            placeholder="new-folder"
            value={newDirName}
            onChange={(e) => setNewDirName(e.target.value)}
          />
          <Button type="submit" size="sm">
            <Check className="size-3.5" />
            {t.save}
          </Button>
        </form>
      )}

      {renaming && (
        <form
          onSubmit={handleRenameSubmit}
          className="flex items-center gap-2 border-b border-border bg-muted/40 px-3 py-1.5"
        >
          <span className="text-xs text-muted-foreground shrink-0">{t.sftpRename}:</span>
          <Input
            autoFocus
            className="h-7 max-w-xs font-mono text-xs"
            value={renameDraft}
            onChange={(e) => setRenameDraft(e.target.value)}
          />
          <Button type="submit" size="sm">
            <Check className="size-3.5" />
            {t.save}
          </Button>
          <Button type="button" size="sm" variant="ghost" onClick={() => setRenaming(null)}>
            {t.cancel}
          </Button>
        </form>
      )}

      <div className="flex min-h-0 flex-1">
        <ScrollArea className="flex-1">
          <Table>
            <TableHeader>
              <TableRow className="hover:bg-transparent">
                <TableHead>{t.colName}</TableHead>
                <TableHead className="w-28">{t.colPerms}</TableHead>
                <TableHead className="w-24 text-right">{t.colSize}</TableHead>
                <TableHead className="w-28 text-right">{t.colActions}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {visibleEntries.map((entry) => (
                <TableRow key={entry.path}>
                  <TableCell>
                    <button
                      type="button"
                      className="flex items-center gap-2 text-left hover:text-primary cursor-pointer"
                      onClick={() => (entry.isDir ? void loadDir(entry.path) : void openTextEditor(entry))}
                    >
                      {entry.isDir ? (
                        <Folder className="size-3.5 text-primary shrink-0" />
                      ) : (
                        <File className="size-3.5 text-muted-foreground shrink-0" />
                      )}
                      <span className={entry.isDir ? "font-medium text-primary" : "text-foreground"}>
                        {entry.name}
                      </span>
                    </button>
                  </TableCell>
                  <TableCell className="font-mono text-[11px] text-muted-foreground">
                    {entry.modeDisplay}
                  </TableCell>
                  <TableCell className="text-right font-mono text-[11px] text-muted-foreground tabular-nums">
                    {entry.isDir ? "—" : formatBytes(entry.size)}
                  </TableCell>
                  <TableCell className="text-right">
                    <div className="flex justify-end gap-0.5">
                      {!entry.isDir && (
                        <>
                          <Tooltip>
                            <TooltipTrigger asChild>
                              <Button
                                size="icon-xs"
                                variant="ghost"
                                onClick={() => void openTextEditor(entry)}
                              >
                                <FilePenLine className="size-3.5" />
                              </Button>
                            </TooltipTrigger>
                            <TooltipContent>{t.sftpEdit}</TooltipContent>
                          </Tooltip>
                          <Tooltip>
                            <TooltipTrigger asChild>
                              <Button
                                size="icon-xs"
                                variant="ghost"
                                onClick={() => void handleDownload(entry)}
                              >
                                <Download className="size-3.5" />
                              </Button>
                            </TooltipTrigger>
                            <TooltipContent>{t.sftpDownload}</TooltipContent>
                          </Tooltip>
                        </>
                      )}
                      <Tooltip>
                        <TooltipTrigger asChild>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            onClick={() => {
                              setRenaming(entry);
                              setRenameDraft(entry.name);
                            }}
                          >
                            <Pencil className="size-3.5" />
                          </Button>
                        </TooltipTrigger>
                        <TooltipContent>{t.sftpRename}</TooltipContent>
                      </Tooltip>
                      <Tooltip>
                        <TooltipTrigger asChild>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            className="hover:text-destructive"
                            onClick={() => void handleDelete(entry)}
                          >
                            <Trash2 className="size-3.5" />
                          </Button>
                        </TooltipTrigger>
                        <TooltipContent>{t.delete}</TooltipContent>
                      </Tooltip>
                    </div>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollArea>

        {transferList.length > 0 && (
          <ScrollArea className="w-72 border-l border-sidebar-border p-3">
            <div className="space-y-2">
              <div className="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                {t.sftpTransfers}
              </div>
              {transferList.map((tr) => {
                const pct = tr.totalBytes > 0 ? (tr.bytesDone / tr.totalBytes) * 100 : 0;
                const fname = tr.remotePath.split("/").pop() ?? tr.remotePath;
                return (
                  <div
                    key={tr.transferId}
                    className="space-y-1.5 rounded-lg border border-border bg-card p-2.5 text-xs"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="truncate font-medium">
                        {tr.direction === "upload" ? "↑" : "↓"} {fname}
                      </span>
                      {tr.state.status === "running" && (
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          onClick={() => void api.sftpCancel(tr.transferId)}
                        >
                          <X className="size-3" />
                        </Button>
                      )}
                    </div>
                    <Progress value={pct} />
                    <div className="flex items-center justify-between font-mono text-[10.5px] text-muted-foreground">
                      <span>
                        {formatBytes(tr.bytesDone)} / {formatBytes(tr.totalBytes)}
                      </span>
                      <Badge
                        variant={
                          tr.state.status === "completed"
                            ? "success"
                            : tr.state.status === "failed"
                              ? "destructive"
                              : "default"
                        }
                      >
                        {tr.state.status === "running"
                          ? `${formatBytes(tr.speedBps)}/s`
                          : tr.state.status.toUpperCase()}
                      </Badge>
                    </div>
                  </div>
                );
              })}
            </div>
          </ScrollArea>
        )}
      </div>

      {/* Inline Remote Text File Editor Modal */}
      <Dialog open={Boolean(editorEntry)} onOpenChange={(o) => !o && setEditorEntry(null)}>
        <DialogContent className="max-w-3xl max-h-[85vh] flex flex-col">
          <DialogHeader>
            <DialogTitle className="flex items-center gap-2 pr-6 font-mono text-xs">
              <FilePenLine className="size-4 text-primary shrink-0" />
              <span className="truncate">{editorEntry?.path}</span>
              {editorDirty && (
                <Badge variant="warning" className="shrink-0">
                  {t.sftpUnsaved}
                </Badge>
              )}
            </DialogTitle>
          </DialogHeader>

          <textarea
            disabled={editorLoading}
            spellCheck={false}
            value={editorLoading ? "Loading..." : editorContent}
            onChange={(e) => setEditorContent(e.target.value)}
            onKeyDown={(e) => {
              if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
                e.preventDefault();
                void saveTextEditor();
              }
            }}
            className="min-h-[360px] flex-1 resize-none rounded-lg border border-input bg-card/80 p-3 font-mono text-xs leading-relaxed text-foreground outline-none focus:ring-2 focus:ring-ring"
          />

          <DialogFooter className="flex items-center justify-between sm:justify-between">
            <span className="text-[11px] text-muted-foreground font-mono">
              {editorContent.split("\n").length} lines · ⌘S to save
            </span>
            <div className="flex gap-2">
              <Button variant="outline" onClick={() => setEditorEntry(null)}>
                {t.cancel}
              </Button>
              <Button
                disabled={editorLoading || editorSaving || !editorDirty}
                onClick={() => void saveTextEditor()}
              >
                <Save className="size-3.5" />
                {t.save}
              </Button>
            </div>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
