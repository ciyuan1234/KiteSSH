const GITHUB_LATEST_API = "https://api.github.com/repos/ciyuan1234/KiteSSH/releases/latest";
const GITHUB_RELEASES_BASE = "https://github.com/ciyuan1234/KiteSSH/releases";

export interface UpdateDownloadProgress {
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number | null;
}

export interface NativeUpdateHandle {
  version: string;
  date?: string;
  body?: string;
  downloadAndInstall: (
    onEvent?: (event: {
      event: string;
      data?: { contentLength?: number; chunkLength?: number };
    }) => void,
  ) => Promise<void>;
}

export interface UpdateCandidate {
  currentVersion: string;
  version: string;
  date?: string;
  notes: string;
  releaseUrl: string;
  canAutoInstall: boolean;
  nativeUpdate?: NativeUpdateHandle;
}

function parseSemver(raw: string): [number, number, number, string] | null {
  const cleaned = raw.trim().replace(/^v/i, "");
  const [core, pre = ""] = cleaned.split("-", 2);
  const parts = core.split(".");
  if (parts.length < 2 || parts.length > 3) return null;
  const major = Number(parts[0]);
  const minor = Number(parts[1]);
  const patch = parts.length === 3 ? Number(parts[2]) : 0;
  if (![major, minor, patch].every((n) => Number.isInteger(n) && n >= 0)) return null;
  return [major, minor, patch, pre];
}

/** Returns true strictly when `candidate` is a newer semantic version than `current`. */
export function isNewerVersion(candidate: string, current: string): boolean {
  const a = parseSemver(candidate);
  const b = parseSemver(current);
  if (!a || !b) return false;
  for (let i = 0; i < 3; i++) {
    if (a[i] !== b[i]) return (a[i] as number) > (b[i] as number);
  }
  // Stable release (empty prerelease) is newer than same-core prerelease (e.g. 0.2.0 > 0.2.0-rc.1)
  if (a[3] === "" && b[3] !== "") return true;
  if (a[3] !== "" && b[3] === "") return false;
  return a[3] > b[3];
}

export function buildReleaseTagUrl(version: string): string {
  const tag = version.startsWith("v") ? version : `v${version}`;
  return `${GITHUB_RELEASES_BASE}/tag/${encodeURIComponent(tag)}`;
}

/**
 * Checks for signed Tauri updates first (when running inside native Tauri desktop),
 * then falls back to anonymous GitHub Releases latest tag check for manual download alerts.
 */
export async function checkForUpdates(
  currentVersion: string,
  runningInTauri: boolean,
): Promise<UpdateCandidate | null> {
  if (runningInTauri) {
    try {
      const { check } = await import("@tauri-apps/plugin-updater");
      const found = await check();
      if (found) {
        return {
          currentVersion,
          version: found.version,
          date: found.date,
          notes: found.body ?? "",
          releaseUrl: buildReleaseTagUrl(found.version),
          canAutoInstall: true,
          nativeUpdate: found as unknown as NativeUpdateHandle,
        };
      }
      return null;
    } catch {
      // Fall through cleanly to GitHub Releases API check (e.g. Linux .deb or unsigned dev binary)
    }
  }

  const controller = new AbortController();
  const timer = globalThis.setTimeout(() => controller.abort(), 8000);
  try {
    const resp = await fetch(GITHUB_LATEST_API, {
      headers: { Accept: "application/vnd.github+json" },
      signal: controller.signal,
    });
    if (!resp.ok) {
      throw new Error(`GitHub Releases returned HTTP ${resp.status}`);
    }
    const data = (await resp.json()) as {
      tag_name?: string;
      published_at?: string;
      body?: string;
      html_url?: string;
    };
    const tag = data.tag_name?.trim();
    if (!tag || !isNewerVersion(tag, currentVersion)) {
      return null;
    }
    const normalized = tag.replace(/^v/i, "");
    return {
      currentVersion,
      version: normalized,
      date: data.published_at,
      notes: data.body ?? "",
      releaseUrl:
        data.html_url && data.html_url.startsWith(GITHUB_RELEASES_BASE)
          ? data.html_url
          : buildReleaseTagUrl(normalized),
      canAutoInstall: false,
    };
  } finally {
    globalThis.clearTimeout(timer);
  }
}

/** Downloads, Ed25519-verifies, and installs a signed native update. */
export async function downloadAndInstallUpdate(
  candidate: UpdateCandidate,
  onProgress: (progress: UpdateDownloadProgress) => void,
): Promise<void> {
  if (!candidate.canAutoInstall || !candidate.nativeUpdate) {
    throw new Error("In-place auto-update is unavailable for this build format");
  }
  let totalBytes: number | null = null;
  let downloadedBytes = 0;

  await candidate.nativeUpdate.downloadAndInstall((event) => {
    if (event.event === "Started") {
      totalBytes = event.data?.contentLength ?? null;
      downloadedBytes = 0;
      onProgress({ downloadedBytes: 0, totalBytes, percent: totalBytes ? 0 : null });
    } else if (event.event === "Progress") {
      downloadedBytes += event.data?.chunkLength ?? 0;
      const percent =
        totalBytes && totalBytes > 0
          ? Math.min(100, Math.round((downloadedBytes / totalBytes) * 100))
          : null;
      onProgress({ downloadedBytes, totalBytes, percent });
    } else if (event.event === "Finished") {
      onProgress({
        downloadedBytes: totalBytes ?? downloadedBytes,
        totalBytes,
        percent: 100,
      });
    }
  });
}

export async function relaunchApp(): Promise<void> {
  const { relaunch } = await import("@tauri-apps/plugin-process");
  await relaunch();
}
