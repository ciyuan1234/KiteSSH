import type { AuthKind, ProtocolKind } from "../types.ts";

export interface HostFormDraft {
  protocol: ProtocolKind;
  name: string;
  hostname: string;
  port: string;
  username: string;
  authKind: AuthKind;
  password: string;
  privateKeyPem: string;
  isEditing: boolean;
}

export interface HostFormErrors {
  name?: "required";
  hostname?: "required" | "invalid";
  port?: "range";
  username?: "required";
  password?: "required";
  privateKeyPem?: "required" | "format";
}

export interface QuickConnectTarget {
  protocol: ProtocolKind;
  name: string;
  hostname: string;
  port: number;
  username: string;
}

const DEFAULT_PORTS: Record<ProtocolKind, number> = {
  ssh: 22,
  sftp: 22,
  rdp: 3389,
  vnc: 5900,
  telnet: 23,
  local: 0,
};

/** Pure client-side validation mirroring Rust domain rules for immediate inline feedback. */
export function validateHostForm(draft: HostFormDraft): HostFormErrors {
  const errors: HostFormErrors = {};
  if (!draft.name.trim()) {
    errors.name = "required";
  }
  if (draft.protocol === "local") {
    return errors;
  }

  const host = draft.hostname.trim();
  if (!host) {
    errors.hostname = "required";
  } else if (/\s/.test(host) || host.includes("://")) {
    errors.hostname = "invalid";
  }

  const portNum = Number(draft.port);
  if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
    errors.port = "range";
  }

  const isSshLike = draft.protocol === "ssh" || draft.protocol === "sftp";
  if (isSshLike && !draft.username.trim()) {
    errors.username = "required";
  }

  if (isSshLike) {
    if (draft.authKind === "password") {
      if (!draft.isEditing && !draft.password) {
        errors.password = "required";
      }
    } else {
      const pem = draft.privateKeyPem.trim();
      if (!draft.isEditing && !pem) {
        errors.privateKeyPem = "required";
      } else if (pem && !/-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----/.test(pem)) {
        errors.privateKeyPem = "format";
      }
    }
  }

  return errors;
}

/** Parses `ssh user@host -p 2222`, `user@host:2222`, or `rdp://host:3389` into a Host prefill. */
export function parseQuickConnect(raw: string): QuickConnectTarget | null {
  const s = raw.trim();
  if (!s) return null;

  const sshMatch = s.match(
    /^(?:ssh\s+)?(?:-p\s*(\d+)\s+)?([a-zA-Z0-9._-]+)@([a-zA-Z0-9._-]+)(?::(\d+))?(?:\s+-p\s*(\d+))?$/i,
  );
  if (sshMatch) {
    const [, p1, user, host, p2, p3] = sshMatch;
    const port = Number(p1 || p2 || p3 || 22);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
    return {
      protocol: "ssh",
      name: host,
      username: user,
      hostname: host,
      port,
    };
  }

  const schemeMatch = s.match(
    /^(rdp|vnc|telnet|sftp):\/\/(?:([^@\s]+)@)?([a-zA-Z0-9._-]+)(?::(\d+))?$/i,
  );
  if (schemeMatch) {
    const proto = schemeMatch[1].toLowerCase() as ProtocolKind;
    const user = schemeMatch[2] ?? (proto === "rdp" ? "Administrator" : "");
    const host = schemeMatch[3];
    const port = Number(schemeMatch[4] || DEFAULT_PORTS[proto]);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
    return {
      protocol: proto,
      name: host,
      username: user,
      hostname: host,
      port,
    };
  }
  return null;
}

export type TouchAuxKey =
  | "ESC"
  | "TAB"
  | "UP"
  | "DOWN"
  | "LEFT"
  | "RIGHT"
  | "CTRL_C"
  | "CTRL_D"
  | "CTRL_Z"
  | "CTRL_L"
  | "PIPE"
  | "SLASH"
  | "DASH"
  | "TILDE";

/** Maps touch auxiliary toolbar keys (with optional sticky Ctrl) to VT100/ANSI sequences. */
export function resolveTouchKeyPayload(key: TouchAuxKey, ctrlSticky = false): string {
  switch (key) {
    case "ESC":
      return "\x1b";
    case "TAB":
      return "\t";
    case "UP":
      return "\x1b[A";
    case "DOWN":
      return "\x1b[B";
    case "RIGHT":
      return "\x1b[C";
    case "LEFT":
      return "\x1b[D";
    case "CTRL_C":
      return "\x03";
    case "CTRL_D":
      return "\x04";
    case "CTRL_Z":
      return "\x1a";
    case "CTRL_L":
      return "\x0c";
    case "PIPE":
      return ctrlSticky ? "\x1c" : "|";
    case "SLASH":
      return ctrlSticky ? "\x1f" : "/";
    case "DASH":
      return "-";
    case "TILDE":
      return "~";
  }
}

/** Converts a single typed ASCII letter into a Ctrl-modified control character when Ctrl is latched. */
export function applyStickyCtrl(input: string): string {
  if (input.length !== 1) return input;
  const code = input.toUpperCase().charCodeAt(0);
  if (code >= 65 && code <= 90) {
    return String.fromCharCode(code - 64);
  }
  return input;
}
