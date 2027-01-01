"use client";

import { openUrl } from "@tauri-apps/plugin-opener";
import { AppUpdatePanel } from "./app-update-panel";
import { useCallback, useEffect, useState } from "react";

const API_BASE =
  process.env.NEXT_PUBLIC_FACTORY_API_URL?.replace(/\/+$/, "") ??
  "http://127.0.0.1:43821";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function openExternalUrl(url: string, popup?: Window | null): Promise<void> {
  if (isTauriRuntime()) {
    await openUrl(url);
    return;
  }
  if (popup && !popup.closed) {
    popup.location.href = url;
    return;
  }
  window.open(url, "_blank", "noopener,noreferrer");
}

type Provider = "github" | "cloudflare";
type ConnectionStatus = "pending_verification" | "connected" | "needs_attention";
type ResourceKind =
  | "github_installation"
  | "github_repository"
  | "cloudflare_account"
  | "cloudflare_zone"
  | "cloudflare_pages_project"
  | "cloudflare_worker";

type ProviderResource = {
  kind: ResourceKind;
  external_id: string;
  display_name: string;
  parent_id?: string | null;
};

type ProviderConnection = {
  id: string;
  provider: Provider;
  external_account_id: string;
  display_name: string;
  granted_scopes: string[];
  capabilities: string[];
  resources: ProviderResource[];
  status: ConnectionStatus;
  connected_at_unix: number;
  last_verified_at_unix?: number | null;
  expires_at_unix?: number | null;
  has_refresh_token: boolean;
  refresh_token_expires_at_unix?: number | null;
};

type IntegrationSnapshot = {
  providers: {
    github_configured: boolean;
    github_app_install_url?: string | null;
    cloudflare_configured: boolean;
  };
  connections: ProviderConnection[];
};

type DeviceFlow = {
  flow_id: string;
  user_code: string;
  verification_uri: string;
  interval_seconds: number;
  expires_at_unix: number;
};

type DevicePoll =
  | { status: "pending"; interval_seconds: number }
  | { status: "expired" }
  | { status: "denied" }
  | {
      status: "connected";
      connection: ProviderConnection;
      login: string;
      avatar_url?: string | null;
      installations: Installation[];
    };

type Installation = {
  id: string;
  account_login: string;
  account_name: string;
  account_type: string;
  repository_selection: string;
  permissions: [string, string][];
};

type Repository = {
  id: number;
  name: string;
  full_name: string;
  private: boolean;
  default_branch?: string | null;
  html_url: string;
  archived: boolean;
};

type CloudflareAccount = {
  id: string;
  name: string;
  account_type?: string | null;
};

type CloudflareZone = {
  id: string;
  name: string;
  status: string;
  account?: { id: string; name: string } | null;
};

type PageResult<T> = {
  items: T[];
  page: number;
  total_count: number;
  total_pages?: number;
};

type LocalProject = {
  id: string;
  name: string;
  root_path: string;
  created_at_unix: number;
  manifest_status: "ready" | "unavailable";
  manifest_error?: string | null;
  components: { key: string; name: string }[];
};

type ExecutionProfile = "build" | "quick" | "full" | "lint" | "integration";

type PlannedExecution = {
  plan_id: string;
  project_id: string;
  project_name: string;
  component_key: string;
  component_name: string;
  profile: ExecutionProfile;
  manifest_digest: string;
  expires_at_unix: number;
  steps: {
    id: string;
    tool: string;
    program: string;
    arguments: string[];
    working_directory: string;
    timeout_seconds: number;
  }[];
};

type ExecutionResult = {
  manifest_digest: string;
  component_key: string;
  profile: ExecutionProfile;
  total_steps: number;
  successful: boolean;
  steps: {
    id: string;
    tool: string;
    outcome: "passed" | "failed" | "timed_out";
    exit_code?: number | null;
    elapsed_ms: number;
    stdout: string;
    stderr: string;
    output_truncated: boolean;
  }[];
};

type SessionBootstrap = {
  session_token: string;
};

// Kept only in this JavaScript module's memory. A service restart invalidates it.
let localSessionToken: string | null = null;
let localSessionPromise: Promise<string> | null = null;

async function getLocalSessionToken(): Promise<string> {
  if (localSessionToken) return localSessionToken;
  if (!localSessionPromise) {
    localSessionPromise = (async () => {
      const response = await fetch(API_BASE + "/api/v1/session/bootstrap", {
        method: "GET",
        cache: "no-store",
        credentials: "omit",
        headers: { accept: "application/json" },
      });
      if (!response.ok) {
        throw new Error("اتصال امن به سرویس محلی برقرار نشد (" + response.status + ").");
      }
      const payload = (await response.json()) as SessionBootstrap;
      if (
        typeof payload.session_token !== "string" ||
        payload.session_token.length < 32 ||
        payload.session_token.length > 128
      ) {
        throw new Error("پاسخ راه‌اندازی نشست محلی معتبر نیست.");
      }
      localSessionToken = payload.session_token;
      return payload.session_token;
    })();
  }

  try {
    return await localSessionPromise;
  } finally {
    if (!localSessionToken) localSessionPromise = null;
  }
}

async function api<T>(
  path: string,
  init?: RequestInit,
  retryAfterSessionReset = true,
): Promise<T> {
  const sessionToken = await getLocalSessionToken();
  const response = await fetch(API_BASE + path, {
    ...init,
    cache: "no-store",
    credentials: "omit",
    headers: {
      accept: "application/json",
      "x-chetap-session": sessionToken,
      ...(init?.body ? { "content-type": "application/json" } : {}),
      ...init?.headers,
    },
  });

  // A service restart rotates its in-memory secret. Bootstrap once and retry
  // the original request; provider-level 401 responses remain 401 afterwards.
  if (response.status === 401 && retryAfterSessionReset) {
    localSessionToken = null;
    localSessionPromise = null;
    return api<T>(path, init, false);
  }

  if (!response.ok) {
    let message = "درخواست ناموفق بود (" + response.status + ")";
    try {
      const body = (await response.json()) as { error?: string };
      if (body.error) message = body.error;
    } catch {
      // Keep the bounded, non-sensitive HTTP status message.
    }
    throw new Error(message);
  }

  return (await response.json()) as T;
}

function resourceKey(resource: ProviderResource): string {
  return resource.kind + ":" + resource.external_id;
}

function formatDate(timestamp?: number | null): string {
  if (!timestamp) return "نامشخص";
  return new Intl.DateTimeFormat("fa-IR", {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(new Date(timestamp * 1000));
}

function statusLabel(status: ConnectionStatus): string {
  switch (status) {
    case "connected":
      return "متصل";
    case "pending_verification":
      return "در انتظار تأیید";
    case "needs_attention":
      return "نیازمند ورود مجدد";
  }
}

export function IntegrationsPanel() {
  const [snapshot, setSnapshot] = useState<IntegrationSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [deviceFlow, setDeviceFlow] = useState<DeviceFlow | null>(null);
  const [cloudflareWaitingSince, setCloudflareWaitingSince] = useState<number | null>(null);
  const [cloudflareAuthorizationUrl, setCloudflareAuthorizationUrl] = useState<string | null>(null);
  const [cloudflareScopes, setCloudflareScopes] = useState<string[]>([
    "user-details.read",
    "account-settings.read",
    "zone.read",
  ]);
  const [selections, setSelections] = useState<Record<string, ProviderResource[]>>({});
  const [installations, setInstallations] = useState<Record<string, Installation[]>>({});
  const [repositories, setRepositories] = useState<Record<string, Repository[]>>({});
  const [accounts, setAccounts] = useState<Record<string, CloudflareAccount[]>>({});
  const [zones, setZones] = useState<Record<string, CloudflareZone[]>>({});
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [projects, setProjects] = useState<LocalProject[]>([]);
  const [projectsLoading, setProjectsLoading] = useState(false);
  const [selectedProjectId, setSelectedProjectId] = useState("");
  const [selectedComponentKey, setSelectedComponentKey] = useState("");
  const [selectedExecutionProfile, setSelectedExecutionProfile] = useState<ExecutionProfile>("quick");
  const [executionPlan, setExecutionPlan] = useState<PlannedExecution | null>(null);
  const [executionResult, setExecutionResult] = useState<ExecutionResult | null>(null);
  const [executionConfirmed, setExecutionConfirmed] = useState(false);
  const [executionBusy, setExecutionBusy] = useState<"plan" | "run" | null>(null);

  const connections = snapshot?.connections ?? [];
  const selectedProject = projects.find((project) => project.id === selectedProjectId);
  const selectedComponent = selectedProject?.components.find(
    (component) => component.key === selectedComponentKey,
  ) ?? selectedProject?.components[0];
  const loadProjects = useCallback(async () => {
    setProjectsLoading(true);
    try {
      const data = await api<{ projects: LocalProject[] }>("/api/v1/projects");
      setProjects(data.projects);
      setSelectedProjectId((current) =>
        current && data.projects.some((project) => project.id === current)
          ? current
          : data.projects[0]?.id ?? "",
      );
      setSelectedComponentKey("");
      setExecutionPlan(null);
      setExecutionResult(null);
      setExecutionConfirmed(false);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "دریافت فهرست پروژه‌های محلی ناموفق بود.");
    } finally {
      setProjectsLoading(false);
    }
  }, []);

  const refresh = useCallback(async (showSpinner = false) => {
    if (showSpinner) setLoading(true);
    try {
      const data = await api<IntegrationSnapshot>("/api/v1/integrations");
      setSnapshot(data);
      setSelections((current) => {
        const next = { ...current };
        for (const connection of data.connections) {
          if (!next[connection.id]) next[connection.id] = connection.resources;
        }
        return next;
      });
      setError(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "ارتباط با سرویس محلی برقرار نشد.");
    } finally {
      if (showSpinner) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh(true);
    void loadProjects();
  }, [refresh, loadProjects]);

  useEffect(() => {
    if (!deviceFlow) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const poll = async () => {
      if (stopped) return;
      if (Date.now() >= deviceFlow.expires_at_unix * 1000) {
        setNotice("مهلت تأیید GitHub تمام شد. دوباره اتصال را آغاز کنید.");
        setDeviceFlow(null);
        return;
      }

      try {
        const result = await api<DevicePoll>(
          "/api/v1/integrations/github/device/" + encodeURIComponent(deviceFlow.flow_id) + "/poll",
          { method: "POST" },
        );

        if (stopped) return;
        if (result.status === "pending") {
          timer = setTimeout(poll, Math.max(1, result.interval_seconds) * 1000);
          return;
        }
        if (result.status === "connected") {
          setNotice("حساب GitHub با نام " + result.login + " متصل شد.");
          setDeviceFlow(null);
          setSelections((current) => ({
            ...current,
            [result.connection.id]: result.connection.resources,
          }));
          await refresh();
          return;
        }
        setNotice(
          result.status === "denied"
            ? "اجازه اتصال GitHub رد شد."
            : "کد تأیید GitHub منقضی شده است.",
        );
        setDeviceFlow(null);
      } catch (cause) {
        if (stopped) return;
        setError(cause instanceof Error ? cause.message : "بررسی وضعیت GitHub ناموفق بود.");
        timer = setTimeout(poll, Math.max(5, deviceFlow.interval_seconds) * 1000);
      }
    };

    timer = setTimeout(poll, Math.max(1, deviceFlow.interval_seconds) * 1000);
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
    };
  }, [deviceFlow, refresh]);

  useEffect(() => {
    if (cloudflareWaitingSince === null) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const check = async () => {
      if (stopped) return;
      if (Date.now() - cloudflareWaitingSince > 5 * 60 * 1000) {
        setCloudflareWaitingSince(null);
        setNotice("پنجره تأیید Cloudflare بسته شد یا مهلت اتصال تمام شد. وضعیت را دوباره بررسی کنید.");
        return;
      }
      try {
        const data = await api<IntegrationSnapshot>("/api/v1/integrations");
        if (stopped) return;
        setSnapshot(data);
        const completed = data.connections.some(
          (connection) =>
            connection.provider === "cloudflare" &&
            connection.status === "connected" &&
            connection.connected_at_unix >= Math.floor(cloudflareWaitingSince / 1000) - 2,
        );
        if (completed) {
          setCloudflareWaitingSince(null);
          setNotice("حساب Cloudflare با موفقیت متصل شد.");
          setSelections((current) => {
            const next = { ...current };
            for (const connection of data.connections) {
              const isNewCloudflareConnection =
                connection.provider === "cloudflare" &&
                connection.connected_at_unix >= Math.floor(cloudflareWaitingSince / 1000) - 2;
              if (isNewCloudflareConnection || !next[connection.id]) {
                next[connection.id] = connection.resources;
              }
            }
            return next;
          });
          return;
        }
      } catch {
        // Retry during the bounded authorization window.
      }
      timer = setTimeout(check, 2500);
    };

    timer = setTimeout(check, 2000);
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
    };
  }, [cloudflareWaitingSince]);

  const createExecutionPlan = async () => {
    if (!selectedProject || !selectedComponent) return;
    setExecutionBusy("plan");
    setError(null);
    setNotice(null);
    setExecutionResult(null);
    setExecutionConfirmed(false);
    try {
      const plan = await api<PlannedExecution>("/api/v1/execution/plans", {
        method: "POST",
        body: JSON.stringify({
          project_id: selectedProject.id,
          component: selectedComponent.key,
          profile: selectedExecutionProfile,
        }),
      });
      setExecutionPlan(plan);
      setNotice("Plan آماده شد. هیچ فرایندی هنوز اجرا نشده است.");
    } catch (cause) {
      setExecutionPlan(null);
      setError(cause instanceof Error ? cause.message : "ساخت Plan اجرا ناموفق بود.");
    } finally {
      setExecutionBusy(null);
    }
  };

  const runExecutionPlan = async () => {
    if (!executionPlan || !executionConfirmed) return;
    setExecutionBusy("run");
    setError(null);
    setNotice(null);
    try {
      const result = await api<ExecutionResult>(
        "/api/v1/execution/plans/" + encodeURIComponent(executionPlan.plan_id) + "/execute",
        {
          method: "POST",
          body: JSON.stringify({ confirmed: true }),
        },
      );
      setExecutionResult(result);
      setExecutionPlan(null);
      setExecutionConfirmed(false);
      setNotice(
        result.successful
          ? "اجرای محلی با موفقیت تمام شد."
          : "اجرا پایان یافت اما حداقل یک مرحله ناموفق بود.",
      );
    } catch (cause) {
      setExecutionPlan(null);
      setExecutionConfirmed(false);
      setError(cause instanceof Error ? cause.message : "اجرای محلی ناموفق بود.");
    } finally {
      setExecutionBusy(null);
    }
  };

  const startGitHub = async () => {
    setBusy("github");
    setError(null);
    setNotice(null);
    const popup = isTauriRuntime() ? null : window.open("about:blank", "_blank");
    if (popup) popup.opener = null;
    try {
      const flow = await api<DeviceFlow>("/api/v1/integrations/github/device/start", {
        method: "POST",
      });
      setDeviceFlow(flow);
      if (isTauriRuntime() || popup) {
        await openExternalUrl(flow.verification_uri, popup);
      }
      setNotice(
        isTauriRuntime() || popup
          ? "کد را در مرورگر سیستم وارد و دسترسی‌های درخواستی را تأیید کنید."
          : "مرورگر پنجره جدید را مسدود کرد؛ از لینک تأیید داخل پنل استفاده کن."
      );
    } catch (cause) {
      popup?.close();
      setError(cause instanceof Error ? cause.message : "شروع اتصال GitHub ناموفق بود.");
    } finally {
      setBusy(null);
    }
  };

  const startCloudflare = async () => {
    setBusy("cloudflare");
    setError(null);
    setNotice(null);
    const popup = isTauriRuntime() ? null : window.open("about:blank", "_blank");
    if (popup) popup.opener = null;

    try {
      const result = await api<{ authorization_url: string; expires_at_unix: number }>(
        "/api/v1/integrations/cloudflare/authorize",
        {
          method: "POST",
          body: JSON.stringify({ scopes: cloudflareScopes }),
        },
      );
      setCloudflareAuthorizationUrl(result.authorization_url);
      if (isTauriRuntime() || popup) {
        await openExternalUrl(result.authorization_url, popup);
        setCloudflareWaitingSince(Date.now());
        setNotice("در مرورگر سیستم وارد Cloudflare شو و دسترسی‌ها را تأیید کن.");
      } else {
        setNotice("مرورگر پنجره جدید را مسدود کرد؛ لینک ورود Cloudflare در همین پنل آماده است.");
      }
    } catch (cause) {
      popup?.close();
      setCloudflareAuthorizationUrl(null);
      setError(cause instanceof Error ? cause.message : "شروع اتصال Cloudflare ناموفق بود.");
    } finally {
      setBusy(null);
    }
  };

  const loadInstallations = async (connectionId: string) => {
    setBusy("installations:" + connectionId);
    setError(null);
    try {
      const data = await api<PageResult<Installation>>(
        "/api/v1/integrations/github/" + encodeURIComponent(connectionId) + "/installations",
      );
      setInstallations((current) => ({ ...current, [connectionId]: data.items }));
      setExpanded((current) => ({ ...current, [connectionId]: true }));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "دریافت Installationها ناموفق بود.");
    } finally {
      setBusy(null);
    }
  };

  const loadRepositories = async (connectionId: string, installationId: string) => {
    const key = connectionId + ":" + installationId;
    setBusy("repositories:" + key);
    setError(null);
    try {
      const data = await api<PageResult<Repository>>(
        "/api/v1/integrations/github/" + encodeURIComponent(connectionId) + "/installations/" +
          encodeURIComponent(installationId) + "/repositories",
      );
      setRepositories((current) => ({ ...current, [key]: data.items }));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "دریافت Repositoryها ناموفق بود.");
    } finally {
      setBusy(null);
    }
  };

  const loadAccounts = async (connectionId: string) => {
    setBusy("accounts:" + connectionId);
    setError(null);
    try {
      const data = await api<PageResult<CloudflareAccount>>(
        "/api/v1/integrations/cloudflare/" + encodeURIComponent(connectionId) + "/accounts",
      );
      setAccounts((current) => ({ ...current, [connectionId]: data.items }));
      setExpanded((current) => ({ ...current, [connectionId]: true }));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "دریافت Accountهای Cloudflare ناموفق بود.");
    } finally {
      setBusy(null);
    }
  };

  const loadZones = async (connectionId: string, accountId: string) => {
    const key = connectionId + ":" + accountId;
    setBusy("zones:" + key);
    setError(null);
    try {
      const data = await api<PageResult<CloudflareZone>>(
        "/api/v1/integrations/cloudflare/" + encodeURIComponent(connectionId) +
          "/accounts/" + encodeURIComponent(accountId) + "/zones",
      );
      setZones((current) => ({ ...current, [key]: data.items }));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "دریافت Zoneها ناموفق بود.");
    } finally {
      setBusy(null);
    }
  };

  const toggleResource = (connectionId: string, resource: ProviderResource) => {
    setSelections((current) => {
      const existing = current[connectionId] ?? [];
      const key = resourceKey(resource);
      const isPresent = existing.some((item) => resourceKey(item) === key);
      let next = isPresent
        ? existing.filter(
            (item) =>
              resourceKey(item) !== key &&
              item.parent_id !== resource.external_id,
          )
        : [...existing, resource];

      // Child resources always bring their parent into the selection.
      if (!isPresent && resource.parent_id) {
        const parentKind =
          resource.kind === "github_repository"
            ? "github_installation"
            : resource.kind === "cloudflare_zone" ||
                resource.kind === "cloudflare_pages_project" ||
                resource.kind === "cloudflare_worker"
              ? "cloudflare_account"
              : null;

        if (parentKind) {
          const parent = parentKind === "github_installation"
            ? (installations[connectionId] ?? []).find(
                (item) => item.id === resource.parent_id,
              )
            : (accounts[connectionId] ?? []).find(
                (item) => item.id === resource.parent_id,
              );
          const parentResource: ProviderResource | null = parent
            ? {
                kind: parentKind,
                external_id: resource.parent_id,
                display_name:
                  "account_login" in parent ? parent.account_login : parent.name,
                parent_id: null,
              }
            : null;
          if (
            parentResource &&
            !next.some((item) => resourceKey(item) === resourceKey(parentResource))
          ) {
            next = [...next, parentResource];
          }
        }
      }

      return { ...current, [connectionId]: next };
    });
  };

  const isSelected = (connectionId: string, resource: ProviderResource) =>
    (selections[connectionId] ?? []).some(
      (item) => resourceKey(item) === resourceKey(resource),
    );

  const saveResources = async (connectionId: string) => {
    setBusy("save:" + connectionId);
    setError(null);
    setNotice(null);
    try {
      await api<{ updated: boolean }>(
        "/api/v1/integrations/" + encodeURIComponent(connectionId) + "/resources",
        {
          method: "PUT",
          body: JSON.stringify({ resources: selections[connectionId] ?? [] }),
        },
      );
      await refresh();
      setNotice("منابع انتخاب‌شده ذخیره و با ارائه‌دهنده بررسی شدند.");
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "ذخیره منابع ناموفق بود.");
    } finally {
      setBusy(null);
    }
  };

  const disconnect = async (connection: ProviderConnection) => {
    const confirmed = window.confirm(
      "اتصال " + connection.display_name + " از " + connection.provider + " قطع شود؟",
    );
    if (!confirmed) return;
    setBusy("disconnect:" + connection.id);
    setError(null);
    try {
      await api("/api/v1/integrations/" + encodeURIComponent(connection.id), {
        method: "DELETE",
      });
      setSelections((current) => {
        const next = { ...current };
        delete next[connection.id];
        return next;
      });
      await refresh();
      setNotice("اتصال قطع شد و اعتبارنامه محلی حذف شد.");
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "قطع اتصال ناموفق بود.");
    } finally {
      setBusy(null);
    }
  };

  const addScope = (scope: string, checked: boolean) => {
    setCloudflareScopes((current) =>
      checked
        ? current.includes(scope) ? current : [...current, scope]
        : current.filter(
            (value) =>
              value !== scope &&
              value !== "user-details.read" &&
              value !== "account-settings.read",
          ),
    );
  };

  if (loading && !snapshot) {
    return <main className="console-loading"><span className="spinner" />در حال اتصال به Factory محلی…</main>;
  }

  return (
    <main className="console-wrap">
      <AppUpdatePanel />
      <header className="hero">
        <div className="hero-copy">
          <div className="eyebrow"><span className="eyebrow-dot" /> LOCAL-FIRST CONTROL PANEL</div>
          <h1>اتصال سرویس‌ها</h1>
          <p>
            حساب‌های GitHub و Cloudflare خودت را متصل کن، دسترسی‌ها و منابع موردنیاز
            Factory را انتخاب کن و هر زمان خواستی اتصال را لغو کن.
          </p>
        </div>
        <button className="button button-quiet" onClick={() => { void refresh(true); void loadProjects(); }} disabled={loading || projectsLoading}>
          <span aria-hidden="true">↻</span> تازه‌سازی وضعیت
        </button>
      </header>

      {error && <div className="notice notice-error" role="alert"><span>!</span>{error}</div>}
      {notice && <div className="notice notice-success" role="status"><span>✓</span>{notice}</div>}

      <section className="provider-grid">
        <article className="provider-card github-card">
          <div className="provider-top">
            <div className="provider-symbol github-symbol" aria-hidden="true">GH</div>
            <div className="provider-heading">
              <h2>GitHub</h2>
              <p>Repository، Branch و Pull Request</p>
            </div>
            <span className={snapshot?.providers.github_configured ? "config-state ready" : "config-state"}>
              {snapshot?.providers.github_configured ? "آماده اتصال" : "نیازمند تنظیم Chetap App"}
            </span>
          </div>
          <div className="provider-description">
            با GitHub App رسمی Chetap وارد شو. فقط Installationها و Repositoryهایی که
            خودت انتخاب می‌کنی در دسترس Factory قرار می‌گیرند.
          </div>
          <div className="provider-footer">
            <button className="button button-primary" onClick={() => void startGitHub()} disabled={!snapshot?.providers.github_configured || busy === "github" || !!deviceFlow}>
              {busy === "github" ? "در حال شروع…" : deviceFlow ? "منتظر تأیید GitHub…" : "اتصال GitHub"}
            </button>
            <span className="security-note">Device Flow · بدون کپی‌کردن توکن</span>
          </div>
          {snapshot?.providers.github_app_install_url && (
            <div className="install-hint">
              <span>برای دسترسی به مخزن‌ها، ممکن است لازم باشد GitHub App را جداگانه روی حساب یا سازمان نصب کنی.</span>
              <a
                href={snapshot.providers.github_app_install_url}
                target="_blank"
                rel="noreferrer"
                onClick={(event) => {
                  if (isTauriRuntime()) {
                    event.preventDefault();
                    void openExternalUrl(snapshot.providers.github_app_install_url!).catch((cause) =>
                      setError(cause instanceof Error ? cause.message : "بازکردن مرورگر سیستم ناموفق بود.")
                    );
                  }
                }}
              >
                نصب Chetap GitHub App ↗
              </a>
            </div>
          )}
          {deviceFlow && (
            <div className="device-code">
              <div>
                <span>کد تأیید GitHub</span>
                <strong dir="ltr">{deviceFlow.user_code}</strong>
              </div>
              <button className="button button-quiet" onClick={() => void navigator.clipboard.writeText(deviceFlow.user_code)}>
                کپی کد
              </button>
              <a
                href={deviceFlow.verification_uri}
                target="_blank"
                rel="noreferrer"
                onClick={(event) => {
                  if (isTauriRuntime()) {
                    event.preventDefault();
                    void openExternalUrl(deviceFlow.verification_uri).catch((cause) =>
                      setError(cause instanceof Error ? cause.message : "بازکردن مرورگر سیستم ناموفق بود.")
                    );
                  }
                }}
              >
                بازکردن صفحه تأیید ↗
              </a>
              <small>پس از تأیید، پنل به‌صورت خودکار وضعیت اتصال را بررسی می‌کند.</small>
            </div>
          )}
        </article>

        <article className="provider-card cloudflare-card">
          <div className="provider-top">
            <div className="provider-symbol cloudflare-symbol" aria-hidden="true">CF</div>
            <div className="provider-heading">
              <h2>Cloudflare</h2>
              <p>Account و Zone discovery</p>
            </div>
            <span className={snapshot?.providers.cloudflare_configured ? "config-state ready" : "config-state"}>
              {snapshot?.providers.cloudflare_configured ? "آماده اتصال" : "نیازمند OAuth Client"}
            </span>
          </div>
          <div className="provider-description">
            از طریق OAuth وارد Cloudflare شو و فقط دسترسی‌هایی را تأیید کن که برای
            امکانات انتخابی لازم هستند.
          </div>
          <div className="scope-picker">
            <span className="scope-title">دسترسی‌های درخواستی</span>
            <label className="scope-option">
              <input type="checkbox" checked disabled />
              <span><strong>user-details.read</strong><small>شناخت حساب Cloudflare متصل</small></span>
            </label>
            <label className="scope-option">
              <input type="checkbox" checked disabled />
              <span><strong>account-settings.read</strong><small>برای فهرست حساب‌ها و انتخاب Zone لازم است</small></span>
            </label>
            <label className="scope-option">
              <input type="checkbox" checked={cloudflareScopes.includes("zone.read")} onChange={(event) => addScope("zone.read", event.target.checked)} />
              <span><strong>zone.read</strong><small>مشاهده Zoneها</small></span>
            </label>
          </div>
          {cloudflareAuthorizationUrl && cloudflareWaitingSince === null && (
            <div className="install-hint">
              <span>برای ادامه، لینک مجوز Cloudflare را در یک پنجره جدید باز کن.</span>
              <a
                href={cloudflareAuthorizationUrl}
                target="_blank"
                rel="noreferrer"
                onClick={(event) => {
                  if (isTauriRuntime()) {
                    event.preventDefault();
                    void openExternalUrl(cloudflareAuthorizationUrl).then(() => {
                      setCloudflareWaitingSince(Date.now());
                      setNotice("پس از تأیید Cloudflare، اتصال به‌صورت خودکار بررسی می‌شود.");
                    }).catch((cause) => {
                      setError(cause instanceof Error ? cause.message : "بازکردن مرورگر سیستم ناموفق بود.");
                    });
                  } else {
                    setCloudflareWaitingSince(Date.now());
                    setNotice("پس از تأیید Cloudflare، اتصال به‌صورت خودکار بررسی می‌شود.");
                  }
                }}
              >
                بازکردن صفحه مجوز Cloudflare ↗
              </a>
            </div>
          )}
          <div className="provider-footer">
            <button className="button button-primary cloudflare-button" onClick={() => void startCloudflare()} disabled={!snapshot?.providers.cloudflare_configured || busy === "cloudflare" || cloudflareWaitingSince !== null}>
              {busy === "cloudflare" ? "در حال شروع…" : cloudflareWaitingSince !== null ? "منتظر تأیید Cloudflare…" : "اتصال Cloudflare"}
            </button>
            <span className="security-note">OAuth 2.0 · PKCE S256</span>
          </div>
        </article>
      </section>

      <section className="execution-section">
        <div className="section-heading">
          <div>
            <span className="eyebrow">LOCAL NATIVE EXECUTION</span>
            <h2>Build و Test محلی</h2>
          </div>
          <button
            className="button button-quiet"
            onClick={() => void loadProjects()}
            disabled={projectsLoading}
          >
            {projectsLoading ? "در حال دریافت…" : "تازه‌سازی پروژه‌ها"}
          </button>
        </div>

        <div className="execution-disclaimer">
          اجرای Native با دسترسی‌های کاربر فعلی سیستم انجام می‌شود و Sandbox نیست.
          فقط کد پروژه‌ای را اجرا کن که به آن اعتماد داری.
        </div>

        <div className="execution-controls">
          <label>
            <span>پروژه محلی</span>
            <select
              value={selectedProjectId}
              onChange={(event) => {
                setSelectedProjectId(event.target.value);
                setSelectedComponentKey("");
                setExecutionPlan(null);
                setExecutionResult(null);
                setExecutionConfirmed(false);
              }}
              disabled={projectsLoading || projects.length === 0}
            >
              {projects.length === 0 && <option value="">پروژه‌ای ثبت نشده</option>}
              {projects.map((project) => (
                <option key={project.id} value={project.id}>
                  {project.name}
                </option>
              ))}
            </select>
          </label>

          <label>
            <span>Component</span>
            <select
              value={selectedComponent?.key ?? ""}
              onChange={(event) => {
                setSelectedComponentKey(event.target.value);
                setExecutionPlan(null);
                setExecutionResult(null);
                setExecutionConfirmed(false);
              }}
              disabled={!selectedProject || selectedProject.components.length === 0}
            >
              {(selectedProject?.components ?? []).map((component) => (
                <option key={component.key} value={component.key}>
                  {component.name} · {component.key}
                </option>
              ))}
            </select>
          </label>

          <label>
            <span>Profile</span>
            <select
              value={selectedExecutionProfile}
              onChange={(event) => {
                setSelectedExecutionProfile(event.target.value as ExecutionProfile);
                setExecutionPlan(null);
                setExecutionConfirmed(false);
              }}
            >
              <option value="build">Build</option>
              <option value="quick">Quick tests</option>
              <option value="full">Full tests</option>
              <option value="lint">Lint</option>
              <option value="integration">Integration</option>
            </select>
          </label>

          <button
            className="button button-primary"
            onClick={() => void createExecutionPlan()}
            disabled={
              executionBusy !== null ||
              !selectedProject ||
              !selectedComponent ||
              selectedProject.manifest_status !== "ready"
            }
          >
            {executionBusy === "plan" ? "در حال ساخت Plan…" : "ساخت Plan"}
          </button>
        </div>

        {projects.length === 0 && (
          <div className="execution-empty">
            هنوز پروژه‌ای در Factory ثبت نشده است. ابتدا از CLI یک Git working tree را ثبت کن:
            <code>chetap-factory project add /path/to/repository</code>
          </div>
        )}

        {selectedProject && selectedProject.manifest_status !== "ready" && (
          <div className="execution-empty">
            Manifest معتبر برای این پروژه در دسترس نیست. فایل
            <code>.chetap/factory.yaml</code>
            را در ریشه پروژه اضافه و اعتبارسنجی کن.
          </div>
        )}

        {executionPlan && (
          <div className="execution-plan">
            <div className="execution-plan-heading">
              <div>
                <strong>{executionPlan.component_name} · {executionPlan.profile}</strong>
                <small>پروژه: {executionPlan.project_name}</small>
              </div>
              <span>مهلت Plan: {formatDate(executionPlan.expires_at_unix)}</span>
            </div>
            <div className="execution-digest">
              <span>Manifest SHA-256</span>
              <code>{executionPlan.manifest_digest}</code>
            </div>
            <ol className="execution-step-list">
              {executionPlan.steps.map((step) => (
                <li key={step.id}>
                  <div className="execution-step-title">
                    <strong>{step.id}</strong>
                    <small>{step.tool} · {step.timeout_seconds}s</small>
                  </div>
                  <code className="execution-command">
                    {step.program} {JSON.stringify(step.arguments)}
                  </code>
                  <small className="execution-cwd">Working directory: {step.working_directory}</small>
                </li>
              ))}
            </ol>
            <label className="execution-confirm">
              <input
                type="checkbox"
                checked={executionConfirmed}
                onChange={(event) => setExecutionConfirmed(event.target.checked)}
              />
              <span>
                فرمان‌ها و مسیرهای بالا را بررسی کرده‌ام و می‌پذیرم این کد با مجوزهای کاربر فعلی اجرا شود.
              </span>
            </label>
            <div className="execution-actions">
              <button
                className="button button-quiet"
                onClick={() => {
                  setExecutionPlan(null);
                  setExecutionConfirmed(false);
                }}
                disabled={executionBusy !== null}
              >
                لغو Plan
              </button>
              <button
                className="button button-primary"
                onClick={() => void runExecutionPlan()}
                disabled={
                  !executionConfirmed ||
                  executionBusy !== null ||
                  Date.now() >= executionPlan.expires_at_unix * 1000
                }
              >
                {executionBusy === "run" ? "در حال اجرا…" : "تأیید و اجرای محلی"}
              </button>
            </div>
          </div>
        )}

        {executionResult && (
          <div className="execution-result">
            <div className="execution-plan-heading">
              <div>
                <strong>{executionResult.successful ? "اجرای موفق" : "اجرای ناموفق"}</strong>
                <small>{executionResult.component_key} · {executionResult.profile} · {executionResult.total_steps} مرحله</small>
              </div>
              <span>{executionResult.manifest_digest.slice(0, 18)}…</span>
            </div>
            {executionResult.steps.map((step) => (
              <article className="execution-result-step" key={step.id}>
                <div className="execution-step-title">
                  <strong>{step.id}</strong>
                  <span className={"execution-outcome " + step.outcome}>
                    {step.outcome === "passed" ? "موفق" : step.outcome === "timed_out" ? "Timeout" : "ناموفق"}
                  </span>
                  <small>{step.elapsed_ms}ms · exit {step.exit_code ?? "—"}</small>
                </div>
                {step.stdout && <pre className="execution-log">{step.stdout}</pre>}
                {step.stderr && <pre className="execution-log execution-stderr">{step.stderr}</pre>}
                {step.output_truncated && <small className="execution-cwd">خروجی برای جلوگیری از پاسخ بیش‌ازحد بزرگ محدود شده است.</small>}
              </article>
            ))}
          </div>
        )}
      </section>

      <section className="connections-section">
        <div className="section-heading">
          <div><span className="eyebrow">CONNECTED ACCOUNTS</span><h2>اتصال‌های فعلی</h2></div>
          <span className="connection-count">{connections.length} اتصال</span>
        </div>

        {connections.length === 0 ? (
          <div className="empty-state">
            <span className="empty-icon">⌁</span>
            <strong>هنوز حسابی متصل نشده است</strong>
            <p>با اتصال GitHub یا Cloudflare، حساب‌ها و منابع مجاز اینجا نمایش داده می‌شوند.</p>
          </div>
        ) : (
          <div className="connection-list">
            {connections.map((connection) => (
              <article className="connection-card" key={connection.id}>
                <div className="connection-main">
                  <div className={connection.provider === "github" ? "mini-provider github-symbol" : "mini-provider cloudflare-symbol"}>
                    {connection.provider === "github" ? "GH" : "CF"}
                  </div>
                  <div className="connection-identity">
                    <strong>{connection.display_name}</strong>
                    <small>{connection.provider === "github" ? "GitHub" : "Cloudflare"} · {connection.external_account_id}</small>
                  </div>
                  <span className={"status-pill " + connection.status}>{statusLabel(connection.status)}</span>
                  <button className="button button-quiet" onClick={() => void disconnect(connection)} disabled={busy === "disconnect:" + connection.id}>
                    {busy === "disconnect:" + connection.id ? "در حال قطع…" : "قطع اتصال"}
                  </button>
                </div>
                <div className="connection-meta">
                  <span>آخرین بررسی: {formatDate(connection.last_verified_at_unix)}</span>
                  <span>انقضای Access Token: {formatDate(connection.expires_at_unix)}</span>
                  <span>{connection.has_refresh_token ? "تمدید خودکار فعال" : "بدون Refresh Token"}</span>
                </div>
                <div className="permissions">
                  <span className="permissions-label">قابلیت‌های تأییدشده</span>
                  {connection.capabilities.length ? connection.capabilities.map((capability) => (
                    <code key={capability}>{capability}</code>
                  )) : <small>هنوز قابلیتی از منابع انتخاب‌شده فعال نشده است.</small>}
                </div>

                {connection.status === "connected" && (
                  <div className="resource-manager">
                    <div className="resource-heading">
                      <div><strong>انتخاب منابع</strong><small>فقط منابع انتخاب‌شده در عملیات Factory استفاده می‌شوند.</small></div>
                      <button className="button button-quiet" onClick={() => void (connection.provider === "github" ? loadInstallations(connection.id) : loadAccounts(connection.id))} disabled={busy === "installations:" + connection.id || busy === "accounts:" + connection.id}>
                        {connection.provider === "github" ? "نمایش Installationها" : "نمایش Accountها"}
                      </button>
                    </div>

                    {connection.provider === "github" && (
                      <div className="resource-tree">
                        {(installations[connection.id] ?? []).map((installation) => {
                          const installationResource: ProviderResource = {
                            kind: "github_installation",
                            external_id: installation.id,
                            display_name: installation.account_login,
                            parent_id: null,
                          };
                          const repoKey = connection.id + ":" + installation.id;
                          const repoList = repositories[repoKey] ?? [];
                          return (
                            <div className="resource-group" key={installation.id}>
                              <label className="resource-option">
                                <input type="checkbox" checked={isSelected(connection.id, installationResource)} onChange={() => toggleResource(connection.id, installationResource)} />
                                <span><strong>{installation.account_login}</strong><small>{installation.account_type} · {installation.repository_selection} repositories</small></span>
                              </label>
                              <button className="text-action" onClick={() => void loadRepositories(connection.id, installation.id)} disabled={busy === "repositories:" + repoKey}>
                                {busy === "repositories:" + repoKey ? "در حال دریافت…" : "مشاهده Repositoryها (" + (repoList.length || "…") + ")"}
                              </button>
                              {repoList.map((repository) => {
                                const resource: ProviderResource = {
                                  kind: "github_repository",
                                  external_id: String(repository.id),
                                  display_name: repository.full_name,
                                  parent_id: installation.id,
                                };
                                return (
                                  <label className="resource-option nested" key={repository.id}>
                                    <input type="checkbox" checked={isSelected(connection.id, resource)} onChange={() => toggleResource(connection.id, resource)} />
                                    <span><strong>{repository.full_name}</strong><small>{repository.private ? "خصوصی" : "عمومی"} · {repository.default_branch ?? "بدون شاخه پیش‌فرض"}</small></span>
                                  </label>
                                );
                              })}
                            </div>
                          );
                        })}
                        {expanded[connection.id] && (installations[connection.id] ?? []).length === 0 && <small>Installation قابل دسترسی پیدا نشد.</small>}
                      </div>
                    )}

                    {connection.provider === "cloudflare" && (
                      <div className="resource-tree">
                        {(accounts[connection.id] ?? []).map((account) => {
                          const accountResource: ProviderResource = {
                            kind: "cloudflare_account",
                            external_id: account.id,
                            display_name: account.name,
                            parent_id: null,
                          };
                          const zoneKey = connection.id + ":" + account.id;
                          const zoneList = zones[zoneKey] ?? [];
                          return (
                            <div className="resource-group" key={account.id}>
                              <label className="resource-option">
                                <input type="checkbox" checked={isSelected(connection.id, accountResource)} onChange={() => toggleResource(connection.id, accountResource)} />
                                <span><strong>{account.name}</strong><small>{account.id}</small></span>
                              </label>
                              <button className="text-action" onClick={() => void loadZones(connection.id, account.id)} disabled={busy === "zones:" + zoneKey}>
                                {busy === "zones:" + zoneKey ? "در حال دریافت…" : "مشاهده Zoneها (" + (zoneList.length || "…") + ")"}
                              </button>
                              {zoneList.map((zone) => {
                                const resource: ProviderResource = {
                                  kind: "cloudflare_zone",
                                  external_id: zone.id,
                                  display_name: zone.name,
                                  parent_id: account.id,
                                };
                                return (
                                  <label className="resource-option nested" key={zone.id}>
                                    <input type="checkbox" checked={isSelected(connection.id, resource)} onChange={() => toggleResource(connection.id, resource)} />
                                    <span><strong>{zone.name}</strong><small>وضعیت: {zone.status}</small></span>
                                  </label>
                                );
                              })}
                            </div>
                          );
                        })}
                        {expanded[connection.id] && (accounts[connection.id] ?? []).length === 0 && <small>Account قابل دسترسی پیدا نشد.</small>}
                      </div>
                    )}

                    <div className="resource-save">
                      <span>{(selections[connection.id] ?? []).length} منبع انتخاب‌شده</span>
                      <button className="button button-primary" onClick={() => void saveResources(connection.id)} disabled={busy === "save:" + connection.id}>
                        {busy === "save:" + connection.id ? "در حال بررسی…" : "ذخیره منابع انتخاب‌شده"}
                      </button>
                    </div>
                  </div>
                )}
              </article>
            ))}
          </div>
        )}
      </section>

      <footer className="console-footer">
        <span>CHETAP SOFTWARE FACTORY</span>
        <span>توکن‌ها فقط در Credential Store سیستم ذخیره می‌شوند؛ این پنل هرگز مقدار آن‌ها را دریافت نمی‌کند.</span>
      </footer>
    </main>
  );
}
