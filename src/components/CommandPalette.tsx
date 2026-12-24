import { useMemo, useState } from "react";
import {
  ArrowRight,
  Film,
  FolderOpen,
  Languages,
  Laptop,
  Monitor,
  Moon,
  Network,
  Plus,
  Radio,
  Settings,
  Shield,
  Sun,
  Terminal,
  Zap,
} from "lucide-react";
import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
  CommandShortcut,
} from "@/components/ui/command";
import type { HostPrefill } from "@/components/HostModal";
import { PROTOCOL_META, type Dict } from "@/lib/i18n";
import { parseQuickConnect } from "@/lib/validation";
import type { HostProfile, ProtocolKind } from "@/types";

export type NavPage = "terminal" | "tunnels" | "batch" | "audit" | "known_hosts" | "settings";

interface CommandPaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  hosts: HostProfile[];
  onlineHostIds: Set<string>;
  isDark: boolean;
  t: Dict;
  onConnectHost: (host: HostProfile) => void;
  onQuickConnect: (prefill: HostPrefill) => void;
  onOpenLocalShell: () => void;
  onNavigate: (page: NavPage) => void;
  onNewHost: () => void;
  onToggleTheme: () => void;
  onToggleLocale: () => void;
}

function CmdProtoIcon({ proto }: { proto: ProtocolKind }) {
  switch (proto) {
    case "rdp":
    case "vnc":
      return <Monitor />;
    case "sftp":
      return <FolderOpen />;
    case "telnet":
      return <Radio />;
    case "local":
      return <Laptop />;
    default:
      return <Terminal />;
  }
}

export function CommandPalette({
  open,
  onOpenChange,
  hosts,
  onlineHostIds,
  isDark,
  t,
  onConnectHost,
  onQuickConnect,
  onOpenLocalShell,
  onNavigate,
  onNewHost,
  onToggleTheme,
  onToggleLocale,
}: CommandPaletteProps) {
  const [search, setSearch] = useState("");
  const quickTarget = useMemo(() => parseQuickConnect(search), [search]);

  function run(fn: () => void) {
    onOpenChange(false);
    setSearch("");
    fn();
  }

  return (
    <CommandDialog
      open={open}
      onOpenChange={(v) => {
        onOpenChange(v);
        if (!v) setSearch("");
      }}
    >
      <CommandInput
        placeholder={t.quickConnectHint}
        value={search}
        onValueChange={setSearch}
      />
      <CommandList>
        <CommandEmpty>—</CommandEmpty>

        {quickTarget && (
          <>
            <CommandGroup heading={t.quickConnect}>
              <CommandItem
                value={`quick ${search}`}
                onSelect={() => run(() => onQuickConnect(quickTarget))}
              >
                <ArrowRight className="text-primary" />
                <div className="flex flex-1 items-center justify-between gap-2 min-w-0">
                  <span className="truncate font-mono text-xs font-medium">
                    {(quickTarget.protocol ?? "ssh").toUpperCase()} ·{" "}
                    {quickTarget.username ? `${quickTarget.username}@` : ""}
                    {quickTarget.hostname}:{quickTarget.port}
                  </span>
                  <span className="text-[11px] text-muted-foreground">{t.addServer}</span>
                </div>
              </CommandItem>
            </CommandGroup>
            <CommandSeparator />
          </>
        )}

        {hosts.length > 0 && (
          <CommandGroup heading={t.servers}>
            {hosts.map((host) => {
              const proto = host.protocol ?? "ssh";
              const online = onlineHostIds.has(host.id);
              const meta = PROTOCOL_META[proto];
              return (
                <CommandItem
                  key={host.id}
                  value={`${host.name} ${host.hostname} ${proto} ${host.groupName}`}
                  onSelect={() => run(() => onConnectHost(host))}
                >
                  <CmdProtoIcon proto={proto} />
                  <div className="flex flex-1 items-center justify-between gap-2 min-w-0">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="truncate font-medium">{host.name}</span>
                      <span className={`rounded border px-1.5 py-px text-[10px] font-medium ${meta.badgeClass}`}>
                        {meta.label}
                      </span>
                      {online && <span className="size-1.5 rounded-full bg-emerald-500" />}
                    </div>
                    <span className="font-mono text-xs text-muted-foreground">
                      {proto === "local" ? "localhost" : `${host.hostname}:${host.port}`}
                    </span>
                  </div>
                </CommandItem>
              );
            })}
          </CommandGroup>
        )}

        <CommandSeparator />

        <CommandGroup>
          <CommandItem onSelect={() => run(onNewHost)}>
            <Plus />
            <span>{t.addServer}</span>
            <CommandShortcut>⌘N</CommandShortcut>
          </CommandItem>
          <CommandItem onSelect={() => run(onOpenLocalShell)}>
            <Laptop />
            <span>{t.localShell}</span>
            <CommandShortcut>⌘T</CommandShortcut>
          </CommandItem>
          <CommandItem onSelect={() => run(() => onNavigate("tunnels"))}>
            <Network />
            <span>{t.navTunnels}</span>
          </CommandItem>
          <CommandItem onSelect={() => run(() => onNavigate("batch"))}>
            <Zap />
            <span>{t.navBatch}</span>
          </CommandItem>
          <CommandItem onSelect={() => run(() => onNavigate("audit"))}>
            <Film />
            <span>{t.navAudit}</span>
          </CommandItem>
          <CommandItem onSelect={() => run(() => onNavigate("known_hosts"))}>
            <Shield />
            <span>{t.navKnownHosts}</span>
          </CommandItem>
          <CommandItem onSelect={() => run(() => onNavigate("settings"))}>
            <Settings />
            <span>{t.navSettings}</span>
            <CommandShortcut>⌘,</CommandShortcut>
          </CommandItem>
          <CommandItem onSelect={() => run(onToggleTheme)}>
            {isDark ? <Sun /> : <Moon />}
            <span>{t.setTheme}</span>
          </CommandItem>
          <CommandItem onSelect={() => run(onToggleLocale)}>
            <Languages />
            <span>{t.setLang}</span>
          </CommandItem>
        </CommandGroup>
      </CommandList>
    </CommandDialog>
  );
}
