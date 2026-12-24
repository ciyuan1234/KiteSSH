import { useEffect, useState } from "react";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import {
  AlertCircle,
  CheckCircle2,
  FileKey,
  Info,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  XCircle,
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
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import { api, isTauri } from "@/lib/api";
import { PROTOCOL_META, type Dict } from "@/lib/i18n";
import { validateHostForm, type HostFormErrors } from "@/lib/validation";
import type {
  ApiErrorShape,
  AuthKind,
  HostProfile,
  PlatformCapabilities,
  ProtocolKind,
  ProtocolProbeResult,
} from "@/types";

export interface HostPrefill {
  name?: string;
  hostname?: string;
  port?: number;
  username?: string;
  protocol?: ProtocolKind;
}

interface HostModalProps {
  open: boolean;
  existing: HostProfile | null;
  prefill?: HostPrefill | null;
  allHosts: HostProfile[];
  defaultRecordAudit: boolean;
  hasMasterPassword: boolean;
  capabilities: PlatformCapabilities;
  t: Dict;
  onOpenChange: (open: boolean) => void;
  onSaved: (saved?: HostProfile) => void;
}

const PROTOCOLS: ProtocolKind[] = ["ssh", "rdp", "vnc", "sftp", "telnet", "local"];

export function HostModal({
  open,
  existing,
  prefill,
  allHosts,
  defaultRecordAudit,
  hasMasterPassword,
  capabilities,
  t,
  onOpenChange,
  onSaved,
}: HostModalProps) {
  const [protocol, setProtocol] = useState<ProtocolKind>("ssh");
  const [name, setName] = useState("");
  const [groupName, setGroupName] = useState("Servers");
  const [hostname, setHostname] = useState("");
  const [port, setPort] = useState("22");
  const [username, setUsername] = useState("ops");
  const [authKind, setAuthKind] = useState<AuthKind>("password");
  const [password, setPassword] = useState("");
  const [privateKeyPem, setPrivateKeyPem] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [jumpHostId, setJumpHostId] = useState<string>("__direct__");
  const [recordAudit, setRecordAudit] = useState(defaultRecordAudit);
  const [saving, setSaving] = useState(false);
  const [probing, setProbing] = useState(false);
  const [probe, setProbe] = useState<ProtocolProbeResult | null>(null);
  const [errors, setErrors] = useState<HostFormErrors>({});
  const [submitError, setSubmitError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setProbe(null);
    setErrors({});
    setSubmitError(null);
    if (existing) {
      setProtocol(existing.protocol ?? "ssh");
      setName(existing.name);
      setGroupName(existing.groupName);
      setHostname(existing.hostname);
      setPort(String(existing.port));
      setUsername(existing.username);
      setAuthKind(existing.authKind);
      setPassword("");
      setPrivateKeyPem("");
      setPassphrase("");
      setJumpHostId(existing.jumpHostId ?? "__direct__");
      setRecordAudit(existing.recordAudit);
    } else {
      const p = prefill?.protocol ?? "ssh";
      setProtocol(p);
      setName(prefill?.name ?? "");
      setGroupName("Servers");
      setHostname(prefill?.hostname ?? "");
      setPort(String(prefill?.port ?? PROTOCOL_META[p].defaultPort));
      setUsername(prefill?.username ?? "ops");
      setAuthKind("password");
      setPassword("");
      setPrivateKeyPem("");
      setPassphrase("");
      setJumpHostId("__direct__");
      setRecordAudit(defaultRecordAudit);
    }
  }, [open, existing, prefill, defaultRecordAudit]);

  function handleProtocolChange(next: ProtocolKind) {
    setProtocol(next);
    setProbe(null);
    setErrors({});
    setSubmitError(null);
    if (!existing) {
      setPort(String(PROTOCOL_META[next].defaultPort));
      if (next === "rdp" && username === "ops") setUsername("Administrator");
      if (next === "vnc") setUsername("");
      if (next === "local") {
        setHostname("localhost");
        setUsername("");
      }
    }
  }

  async function handlePickKeyFile() {
    if (!isTauri()) {
      setPrivateKeyPem(await api.readLocalKeyFile("~/.ssh/id_ed25519"));
      setErrors((prev) => ({ ...prev, privateKeyPem: undefined }));
      return;
    }
    const picked = await openFileDialog({
      multiple: false,
      directory: false,
      title: t.pickKeyFile,
    });
    if (!picked || typeof picked !== "string") return;
    try {
      const pem = await api.readLocalKeyFile(picked);
      setPrivateKeyPem(pem);
      setErrors((prev) => ({ ...prev, privateKeyPem: undefined }));
      toast.success(picked.split(/[\\/]/).pop() ?? t.pickKeyFile);
    } catch (err) {
      const msg = (err as ApiErrorShape)?.message ?? String(err);
      setSubmitError(msg);
      toast.error(msg);
    }
  }

  async function handleTestConn() {
    const portNum = Number(port);
    if (!hostname.trim() || /\s/.test(hostname.trim())) {
      setErrors((prev) => ({ ...prev, hostname: hostname.trim() ? "invalid" : "required" }));
      return;
    }
    if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
      setErrors((prev) => ({ ...prev, port: "range" }));
      return;
    }
    setProbing(true);
    setProbe(null);
    try {
      const res = await api.protocolProbeRaw(
        hostname.trim(),
        portNum,
        jumpHostId === "__direct__" ? null : jumpHostId,
      );
      setProbe(res);
    } catch (err) {
      setProbe({
        reachable: false,
        latencyMs: 0,
        endpoint: `${hostname}:${port}`,
        detail: (err as ApiErrorShape)?.message ?? String(err),
      });
    } finally {
      setProbing(false);
    }
  }

  const jumpCandidates = allHosts.filter(
    (h) => h.id !== existing?.id && (h.protocol ?? "ssh") === "ssh",
  );
  const isSshLike = protocol === "ssh" || protocol === "sftp";
  const isLocal = protocol === "local";
  const localUnsupported = isLocal && !capabilities.localPty && isTauri();

  function fieldErrorText(field: keyof HostFormErrors): string | null {
    const code = errors[field];
    if (!code) return null;
    if (field === "name") return t.valNameReq;
    if (field === "hostname") return code === "invalid" ? t.valHostInvalid : t.valHostReq;
    if (field === "port") return t.valPortRange;
    if (field === "username") return t.valUserReq;
    if (field === "password") return t.valPassReq;
    if (field === "privateKeyPem") return code === "format" ? t.valKeyFormat : t.valKeyReq;
    return null;
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setSubmitError(null);

    const nextErrors = validateHostForm({
      protocol,
      name,
      hostname,
      port,
      username,
      authKind,
      password,
      privateKeyPem,
      isEditing: Boolean(existing),
    });
    if (Object.keys(nextErrors).length > 0) {
      setErrors(nextErrors);
      return;
    }
    setErrors({});
    setSaving(true);
    try {
      const payload = {
        name: name.trim(),
        groupName: groupName.trim() || "Default",
        tags: existing?.tags ?? [],
        protocol,
        hostname: isLocal ? "localhost" : hostname.trim(),
        port: isLocal ? 0 : Number.parseInt(port, 10) || PROTOCOL_META[protocol].defaultPort,
        username: isLocal ? "" : username.trim(),
        authKind: isSshLike ? authKind : ("password" as AuthKind),
        password: password ? password : null,
        privateKeyPem: isSshLike && privateKeyPem.trim() ? privateKeyPem : null,
        passphrase: isSshLike && passphrase ? passphrase : null,
        jumpHostId: isLocal || jumpHostId === "__direct__" ? null : jumpHostId,
        recordAudit: protocol === "ssh" ? recordAudit : false,
      };
      const saved = existing
        ? await api.hostUpdate({ id: existing.id, ...payload })
        : await api.hostCreate(payload);
      onSaved(saved);
      onOpenChange(false);
    } catch (err) {
      const msg = (err as ApiErrorShape)?.message ?? String(err);
      setSubmitError(msg);
      toast.error(msg);
    } finally {
      setSaving(false);
    }
  }

  const errorCount = Object.values(errors).filter(Boolean).length;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl max-h-[90vh] flex flex-col overflow-hidden">
        <DialogHeader className="shrink-0">
          <DialogTitle>
            {existing ? `${t.editServer} · ${existing.name}` : t.addServer}
          </DialogTitle>
        </DialogHeader>

        <form noValidate onSubmit={handleSubmit} className="flex min-h-0 flex-1 flex-col gap-3.5">
          <div className="min-h-0 flex-1 space-y-3.5 overflow-y-auto pr-1">
            {(errorCount > 0 || submitError) && (
              <div
                role="alert"
                className="flex items-start gap-2 rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2.5 text-xs text-destructive"
              >
                <AlertCircle className="mt-0.5 size-4 shrink-0" />
                <div className="space-y-0.5">
                  <div className="font-medium">{submitError ?? t.valFixErrors}</div>
                  {errorCount > 0 && (
                    <ul className="list-disc pl-4 space-y-0.5 text-[11.5px]">
                      {(Object.keys(errors) as (keyof HostFormErrors)[]).map((k) => {
                        const msg = fieldErrorText(k);
                        return msg ? <li key={k}>{msg}</li> : null;
                      })}
                    </ul>
                  )}
                </div>
              </div>
            )}

            {/* Protocol Picker */}
            <div className="space-y-1.5">
              <Label>{t.protocol}</Label>
              <div className="grid grid-cols-6 gap-1 rounded-lg bg-muted p-1" role="radiogroup">
                {PROTOCOLS.map((p) => {
                  const active = protocol === p;
                  return (
                    <button
                      key={p}
                      type="button"
                      role="radio"
                      aria-checked={active}
                      onClick={() => handleProtocolChange(p)}
                      className={`rounded-md py-1.5 text-xs font-medium transition-all cursor-pointer ${
                        active
                          ? "bg-card text-foreground shadow-xs ring-1 ring-border"
                          : "text-muted-foreground hover:text-foreground"
                      }`}
                    >
                      {PROTOCOL_META[p].label}
                    </button>
                  );
                })}
              </div>
              {localUnsupported && (
                <p className="text-[11.5px] text-amber-700 dark:text-amber-400">
                  {t.platformUnavailableLocal}
                </p>
              )}
            </div>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div className="space-y-1.5">
                <Label htmlFor="host-name">{t.hostName}</Label>
                <Input
                  id="host-name"
                  aria-invalid={Boolean(errors.name)}
                  className={errors.name ? "border-destructive" : undefined}
                  placeholder={isLocal ? "MacBook zsh" : "prod-01"}
                  value={name}
                  onChange={(e) => {
                    setName(e.target.value);
                    if (errors.name) setErrors((p) => ({ ...p, name: undefined }));
                  }}
                />
                {fieldErrorText("name") && (
                  <p className="text-[11px] text-destructive">{fieldErrorText("name")}</p>
                )}
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="host-group">{t.hostGroup}</Label>
                <Input
                  id="host-group"
                  value={groupName}
                  onChange={(e) => setGroupName(e.target.value)}
                />
              </div>
            </div>

            {!isLocal && (
              <>
                <div className="grid grid-cols-4 gap-3">
                  <div className="col-span-3 space-y-1.5">
                    <Label htmlFor="host-addr">{t.hostAddr}</Label>
                    <Input
                      id="host-addr"
                      aria-invalid={Boolean(errors.hostname)}
                      className={`font-mono ${errors.hostname ? "border-destructive" : ""}`}
                      placeholder="10.0.1.24"
                      value={hostname}
                      onChange={(e) => {
                        setHostname(e.target.value);
                        if (errors.hostname) setErrors((p) => ({ ...p, hostname: undefined }));
                      }}
                    />
                    {fieldErrorText("hostname") && (
                      <p className="text-[11px] text-destructive">{fieldErrorText("hostname")}</p>
                    )}
                  </div>
                  <div className="space-y-1.5">
                    <Label htmlFor="host-port">{t.hostPort}</Label>
                    <Input
                      id="host-port"
                      type="number"
                      min={1}
                      max={65535}
                      aria-invalid={Boolean(errors.port)}
                      className={`font-mono ${errors.port ? "border-destructive" : ""}`}
                      value={port}
                      onChange={(e) => {
                        setPort(e.target.value);
                        if (errors.port) setErrors((p) => ({ ...p, port: undefined }));
                      }}
                    />
                    {fieldErrorText("port") && (
                      <p className="text-[11px] text-destructive">{fieldErrorText("port")}</p>
                    )}
                  </div>
                </div>

                <div className={`grid gap-3 ${isSshLike ? "grid-cols-1 sm:grid-cols-2" : "grid-cols-1"}`}>
                  {protocol !== "vnc" && (
                    <div className="space-y-1.5">
                      <Label htmlFor="host-user">{t.hostUser}</Label>
                      <Input
                        id="host-user"
                        aria-invalid={Boolean(errors.username)}
                        className={`font-mono ${errors.username ? "border-destructive" : ""}`}
                        placeholder={protocol === "rdp" ? "Administrator" : "ops"}
                        value={username}
                        onChange={(e) => {
                          setUsername(e.target.value);
                          if (errors.username) setErrors((p) => ({ ...p, username: undefined }));
                        }}
                      />
                      {fieldErrorText("username") && (
                        <p className="text-[11px] text-destructive">{fieldErrorText("username")}</p>
                      )}
                    </div>
                  )}
                  {isSshLike && (
                    <div className="space-y-1.5">
                      <Label>{t.hostAuth}</Label>
                      <Tabs
                        value={authKind}
                        onValueChange={(v) => {
                          setAuthKind(v as AuthKind);
                          setErrors((p) => ({ ...p, password: undefined, privateKeyPem: undefined }));
                        }}
                      >
                        <TabsList className="grid w-full grid-cols-2">
                          <TabsTrigger value="password">{t.authPassword}</TabsTrigger>
                          <TabsTrigger value="private_key">{t.authKey}</TabsTrigger>
                        </TabsList>
                      </Tabs>
                    </div>
                  )}
                </div>

                {!isSshLike || authKind === "password" ? (
                  <div className="space-y-1.5">
                    <Label htmlFor="host-pass">
                      {isSshLike ? t.password : t.optionalPassword}
                    </Label>
                    <Input
                      id="host-pass"
                      type="password"
                      aria-invalid={Boolean(errors.password)}
                      className={errors.password ? "border-destructive" : undefined}
                      placeholder={existing ? t.keepExistingSecretHint : "••••••••"}
                      value={password}
                      onChange={(e) => {
                        setPassword(e.target.value);
                        if (errors.password) setErrors((p) => ({ ...p, password: undefined }));
                      }}
                    />
                    {fieldErrorText("password") && (
                      <p className="text-[11px] text-destructive">{fieldErrorText("password")}</p>
                    )}
                  </div>
                ) : (
                  <div className="space-y-3">
                    <div className="space-y-1.5">
                      <div className="flex items-center justify-between">
                        <Label htmlFor="host-pem">{t.privateKey}</Label>
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          className="h-7 px-2.5 text-xs"
                          onClick={() => void handlePickKeyFile()}
                        >
                          <FileKey className="size-3.5" />
                          {t.pickKeyFile}
                        </Button>
                      </div>
                      <Textarea
                        id="host-pem"
                        aria-invalid={Boolean(errors.privateKeyPem)}
                        className={`font-mono text-xs min-h-[82px] ${
                          errors.privateKeyPem ? "border-destructive" : ""
                        }`}
                        placeholder={
                          existing
                            ? t.keepExistingSecretHint
                            : "-----BEGIN OPENSSH PRIVATE KEY-----"
                        }
                        value={privateKeyPem}
                        onChange={(e) => {
                          setPrivateKeyPem(e.target.value);
                          if (errors.privateKeyPem) {
                            setErrors((p) => ({ ...p, privateKeyPem: undefined }));
                          }
                        }}
                      />
                      {fieldErrorText("privateKeyPem") && (
                        <p className="text-[11px] text-destructive">
                          {fieldErrorText("privateKeyPem")}
                        </p>
                      )}
                    </div>
                    <div className="space-y-1.5">
                      <Label htmlFor="host-pp">{t.passphrase}</Label>
                      <Input
                        id="host-pp"
                        type="password"
                        value={passphrase}
                        onChange={(e) => setPassphrase(e.target.value)}
                      />
                    </div>
                  </div>
                )}

                {jumpCandidates.length > 0 && (
                  <div className="space-y-1.5">
                    <Label>{t.jumpHost}</Label>
                    <Select value={jumpHostId} onValueChange={setJumpHostId}>
                      <SelectTrigger>
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="__direct__">{t.directConn}</SelectItem>
                        {jumpCandidates.map((h) => (
                          <SelectItem key={h.id} value={h.id}>
                            {h.name} ({h.hostname}:{h.port})
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </div>
                )}

                {/* Honest Credential Storage & Host-Key Verification Notice */}
                <div
                  className={`space-y-1.5 rounded-lg border px-3 py-2.5 text-[11.5px] leading-relaxed ${
                    hasMasterPassword
                      ? "border-emerald-600/25 bg-emerald-500/8 text-foreground"
                      : "border-amber-600/30 bg-amber-500/10 text-foreground"
                  }`}
                >
                  <div className="flex items-start gap-2">
                    {hasMasterPassword ? (
                      <ShieldCheck className="mt-0.5 size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
                    ) : (
                      <ShieldAlert className="mt-0.5 size-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
                    )}
                    <span>
                      {hasMasterPassword ? t.credStatusProtected : t.credStatusPasswordless}
                    </span>
                  </div>
                  <div className="flex items-start gap-2 text-muted-foreground">
                    <Info className="mt-0.5 size-3.5 shrink-0" />
                    <span>{isSshLike ? t.hostKeyNoteSsh : t.hostKeyNoteNonSsh}</span>
                  </div>
                </div>

                {/* Opt-in Recording Toggle with Explicit Plaintext Disclosure */}
                {protocol === "ssh" && (
                  <div className="space-y-2 rounded-lg border border-border bg-muted/45 px-3 py-2.5">
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <span className="text-xs font-medium">{t.recordAudit}</span>
                        {!existing && !recordAudit && (
                          <Badge variant="outline" className="text-[10px]">
                            {t.recordAuditOffBadge}
                          </Badge>
                        )}
                      </div>
                      <Switch
                        aria-label={t.recordAudit}
                        checked={recordAudit}
                        onCheckedChange={setRecordAudit}
                      />
                    </div>
                    <p className="text-[11px] leading-relaxed text-muted-foreground">
                      {t.recordDisclosureBody}
                    </p>
                  </div>
                )}

                {probe && (
                  <div
                    role="status"
                    className="flex items-center justify-between gap-2 rounded-lg border border-border bg-muted/45 px-3 py-2 text-xs"
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      {probe.reachable ? (
                        <CheckCircle2 className="size-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
                      ) : (
                        <XCircle className="size-4 shrink-0 text-destructive" />
                      )}
                      <span className="truncate text-foreground">{probe.detail}</span>
                    </div>
                    <Badge
                      className="shrink-0"
                      variant={probe.reachable ? "success" : "destructive"}
                    >
                      {probe.reachable ? `${probe.latencyMs}ms` : t.rdpUnreachable}
                    </Badge>
                  </div>
                )}
              </>
            )}
          </div>

          <DialogFooter className="shrink-0 flex items-center justify-between border-t border-border pt-3 sm:justify-between">
            <div>
              {!isLocal && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={probing || !hostname.trim()}
                  onClick={() => void handleTestConn()}
                >
                  <RefreshCw className={`size-3.5 ${probing ? "animate-spin" : ""}`} />
                  {t.testConn}
                </Button>
              )}
            </div>
            <div className="flex gap-2">
              <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
                {t.cancel}
              </Button>
              <Button type="submit" disabled={saving || localUnsupported}>
                {t.save}
              </Button>
            </div>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
