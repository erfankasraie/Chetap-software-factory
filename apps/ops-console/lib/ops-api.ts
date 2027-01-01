import { cookies } from "next/headers";
import { redirect } from "next/navigation";

export const OPS_SESSION_COOKIE = "chetap_ops_session";

export type OpsUser = {
  id: string;
  email: string;
  display_name: string;
  roles: string[];
};

export type OpsHeartbeat = {
  sequence: number;
  received_at: string;
  metrics: Record<string, unknown>;
};

export type OpsHost = {
  id: string;
  name: string;
  hostname: string;
  platform: string;
  architecture: string;
  status: string;
  last_heartbeat_at: string | null;
  last_heartbeat: OpsHeartbeat | null;
  freshness: "never" | "fresh" | "delayed" | "stale" | string;
  agent_count: number;
  labels: Record<string, unknown>;
  capacity: Record<string, unknown>;
};

export type OpsSystem = {
  mode: string;
  data_source: string;
  integrations: {
    github: { configured: boolean };
    cloudflare: { configured: boolean };
    host_agents: { registered: number };
    job_runners: { registered: number };
  };
  inventory: {
    hosts: number;
    agents: number;
    repositories: number;
    components: number;
    jobs: number;
    runners: number;
  };
  capabilities: Record<string, boolean>;
};

export type OpsRepository = {
  id: string;
  provider_id: string;
  full_name: string;
  default_branch: string;
  visibility: "public" | "private" | "internal" | string;
  archived: boolean;
  is_private: boolean;
  is_fork: boolean;
  html_url: string | null;
  clone_url: string | null;
  pushed_at: string | null;
  provider_updated_at: string | null;
  synced_at: string | null;
};

export type OpsRepositoryPage = {
  repositories: OpsRepository[];
  total: number;
  limit: number;
  offset: number;
};

export type OpsManifestValidationIssue = {
  code: string;
  path: string;
  message: string;
};

export type OpsRepositoryManifestSnapshot = {
  snapshot_id: string;
  commit_sha: string;
  git_blob_sha: string | null;
  canonical_digest: string | null;
  schema_version: number | null;
  project: { key: string; name: string; version: string | null } | null;
  discovery_status: "valid" | "invalid" | "missing" | string;
  manifest: Record<string, unknown> | null;
  validation_errors: OpsManifestValidationIssue[];
  validator_version: string;
  discovered_at: string;
};

export type OpsApprovedManifestSnapshot = {
  snapshot_id: string;
  commit_sha: string;
  git_blob_sha: string;
  canonical_digest: string;
  schema_version: number;
  project: { key: string; name: string; version: string | null } | null;
  discovered_at: string;
};

export type OpsRepositoryManifestState = {
  status: "never_discovered" | "valid" | "invalid" | "missing" | "provider_error" | string;
  approval_state: "none" | "pending" | "approved" | "blocked" | string;
  approved_at: string | null;
  approved_by: string | null;
  last_attempt_at: string | null;
  last_discovered_at: string | null;
  last_error_code: string | null;
  latest: OpsRepositoryManifestSnapshot | null;
  approved: OpsApprovedManifestSnapshot | null;
};

export type OpsRepositoryManifestResponse = {
  repository: {
    id: string;
    full_name: string;
    default_branch: string;
    available: boolean;
  };
  state: OpsRepositoryManifestState | null;
  history: Array<{
    snapshot_id: string;
    commit_sha: string;
    git_blob_sha: string | null;
    canonical_digest: string | null;
    schema_version: number | null;
    discovery_status: string;
    discovered_at: string;
  }>;
};

export type OpsRepositoryManifestComponent = {
  repository_id: string;
  repository: string;
  default_branch: string;
  component_key: string;
  name: string;
  type: string;
  root: string;
  triggers: string[];
  exclude_paths: string[];
  depends_on: string[];
  build: unknown[] | null;
  tests: Record<string, unknown>;
  contracts: Record<string, unknown> | null;
  snapshot_id: string;
  commit_sha: string;
  git_blob_sha: string;
  canonical_digest: string;
  approved_at: string | null;
  approved_by: string | null;
  latest_status: string;
  approval_state: string;
  repository_available: boolean;
  is_current: boolean | null;
};

export type OpsRepositoryManifestCatalog = {
  repository_count: number;
  component_count: number;
  components: OpsRepositoryManifestComponent[];
};

export type OpsGithubIntegration = {
  configured: boolean;
  repository_count: number;
  repositories_seen: number;
  last_attempt_at: string | null;
  last_success_at: string | null;
  last_error_code: string | null;
  required_permissions: string[];
};

export type OpsDeliverySpec = {
  release_unit: string;
  artifact_key: string;
  strategy: string;
  compose_files: string[];
  services: string[];
  compose_profiles: string[];
  release_paths: string[];
  rollback_mode: string;
};

export type OpsComponent = {
  id: string;
  key: string;
  name: string;
  description: string;
  root_path: string;
  kind: string;
  operational_status: string;
  manifest_version: string;
  trigger_paths: string[];
  profiles: string[];
  build_step_count: number;
  manual_gates: string[];
  repository: string;
  default_branch: string;
  repository_available: boolean;
  dependencies: string[];
  delivery: OpsDeliverySpec | null;
};

export type OpsDeclaredRepository = {
  full_name: string;
  default_branch: string;
  component_count: number;
};

export type OpsComponentCatalogState = {
  manifest_version: string;
  manifest_sha256: string;
  repository_count: number;
  component_count: number;
  synced_at: string;
};

export type OpsComponentCatalog = {
  catalog: OpsComponentCatalogState | null;
  source_manifest: {
    version: string;
    sha256: string;
  };
  components: OpsComponent[];
  declared_repositories: OpsDeclaredRepository[];
};

export type OpsImpactComponent = {
  key: string;
  name: string;
  repository: string;
  kind: string;
  operational_status: string;
  recommended_profile: string;
  manual: boolean;
  manual_gates: string[];
  delivery: OpsDeliverySpec | null;
};

export type OpsImpactReleaseUnit = {
  release_unit: string;
  artifact_key: string;
  strategy: string;
  compose_files: string[];
  services: string[];
  compose_profiles: string[];
  rollback_mode: string;
  changed_components: string[];
};

export type OpsComponentImpact = {
  repository: string;
  changed_paths: string[];
  matched_components: string[];
  unmatched_paths: string[];
  conservative_fallback_paths: string[];
  requires_full_validation: boolean;
  recommended_profile: string;
  affected_components: OpsImpactComponent[];
  required_components: OpsImpactComponent[];
  release_units: OpsImpactReleaseUnit[];
  manual_gates: string[];
};

export type ComponentImpactActionResult =
  | { ok: true; plan: OpsComponentImpact }
  | { ok: false; message: string };

export type OpsJob = {
  id: string;
  repository: string | null;
  commit_sha: string | null;
  kind: string;
  profile: string;
  status: string;
  attempt_count: number;
  max_attempts: number;
  retry_count: number;
  created_at: string;
  next_attempt_at: string | null;
  started_at: string | null;
  finished_at: string | null;
  cancel_requested_at: string | null;
  failure_code: string | null;
  affected_component_count: number;
  manual_gates: string[];
};

export type OpsJobPage = {
  jobs: OpsJob[];
  total: number;
  limit: number;
  offset: number;
  execution_enabled: boolean;
};

export type OpsRunner = {
  id: string;
  name: string;
  host_id: string;
  host_name: string;
  status: "active" | "revoked" | string;
  runner_state: "ready" | "busy" | "draining" | string;
  allowed_profiles: string[];
  max_parallel_jobs: number;
  active_attempts: number;
  last_seen_at: string | null;
  last_sequence: number;
  created_at: string;
  revoked_at: string | null;
};

export type OpsAuditEvent = {
  id: number;
  actor_type: string;
  action: string;
  target_type: string;
  target_id: string | null;
  outcome: string;
  occurred_at: string;
};

function apiBaseUrl(): string {
  return (process.env.OPS_API_BASE_URL || "http://127.0.0.1:18080").replace(/\/+$/, "");
}

export async function getSessionToken(): Promise<string | null> {
  const store = await cookies();
  return store.get(OPS_SESSION_COOKIE)?.value ?? null;
}

async function authenticatedGet<T>(path: string, redirectOnUnauthorized = false): Promise<T | null> {
  const token = await getSessionToken();
  if (!token) return null;

  let response: Response;
  try {
    response = await fetch(`${apiBaseUrl()}${path}`, {
      method: "GET",
      headers: { Authorization: `Bearer ${token}` },
      cache: "no-store",
    });
  } catch {
    return null;
  }

  if (response.status === 401 && redirectOnUnauthorized) redirect("/login?error=session");
  if (!response.ok) return null;

  try {
    return (await response.json()) as T;
  } catch {
    return null;
  }
}

export async function getOpsUser(): Promise<OpsUser | null> {
  const user = await authenticatedGet<OpsUser>("/api/v1/auth/me");
  if (!user || !user.id || !user.email || !Array.isArray(user.roles)) return null;
  return user;
}

export async function getOpsSystem(): Promise<OpsSystem | null> {
  const system = await authenticatedGet<OpsSystem>("/api/v1/system", true);
  if (!system || !system.inventory || typeof system.inventory.hosts !== "number") return null;
  return system;
}

export async function getOpsHosts(): Promise<OpsHost[] | null> {
  const hosts = await authenticatedGet<OpsHost[]>("/api/v1/hosts", true);
  if (!Array.isArray(hosts)) return null;
  return hosts;
}

export async function getOpsAuditEvents(limit = 20): Promise<OpsAuditEvent[] | null> {
  const safeLimit = Math.max(1, Math.min(Math.floor(limit), 50));
  const response = await authenticatedGet<{ events: OpsAuditEvent[] }>(
    `/api/v1/audit?limit=${safeLimit}`,
    true,
  );
  if (!response || !Array.isArray(response.events)) return null;
  return response.events;
}

export async function getOpsComponentCatalog(): Promise<OpsComponentCatalog | null> {
  const response = await authenticatedGet<OpsComponentCatalog>("/api/v1/components", true);
  if (!response || !Array.isArray(response.components) || !Array.isArray(response.declared_repositories) || !response.source_manifest?.version || !response.source_manifest?.sha256) return null;
  return response;
}

export async function getOpsRepositoryManifest(repositoryId: string): Promise<OpsRepositoryManifestResponse | null> {
  if (!/^[0-9a-f-]{36}$/i.test(repositoryId)) return null;
  const response = await authenticatedGet<OpsRepositoryManifestResponse>(
    "/api/v1/repositories/" + encodeURIComponent(repositoryId) + "/manifest",
    true,
  );
  if (!response || !response.repository?.id || !Array.isArray(response.history)) return null;
  return response;
}

export async function getOpsRepositoryManifestCatalog(): Promise<OpsRepositoryManifestCatalog | null> {
  const response = await authenticatedGet<OpsRepositoryManifestCatalog>(
    "/api/v1/components/repository-manifests",
    true,
  );
  if (!response || !Array.isArray(response.components)
      || typeof response.repository_count !== "number"
      || typeof response.component_count !== "number") return null;
  return response;
}

export async function getOpsRepositories(offset = 0): Promise<OpsRepositoryPage | null> {
  const safeOffset = Math.max(0, Math.min(Math.floor(offset), 4900));
  const response = await authenticatedGet<OpsRepositoryPage>(
    `/api/v1/repositories?limit=100&offset=${safeOffset}`,
    true,
  );
  if (!response || !Array.isArray(response.repositories) || typeof response.total !== "number") return null;
  return response;
}

export async function getOpsJobs(limit = 50, status?: string): Promise<OpsJobPage | null> {
  const safeLimit = Math.max(1, Math.min(Math.floor(limit), 100));
  const query = new URLSearchParams({ limit: String(safeLimit), offset: "0" });
  if (status) query.set("status", status);
  const response = await authenticatedGet<OpsJobPage>("/api/v1/jobs?" + query.toString(), true);
  if (!response || !Array.isArray(response.jobs) || typeof response.total !== "number") return null;
  return response;
}

export async function getOpsRunners(): Promise<OpsRunner[] | null> {
  const response = await authenticatedGet<{ runners: OpsRunner[] }>("/api/v1/runners", true);
  if (!response || !Array.isArray(response.runners)) return null;
  return response.runners;
}

export async function getOpsGithubIntegration(): Promise<OpsGithubIntegration | null> {
  const integration = await authenticatedGet<OpsGithubIntegration>("/api/v1/integrations/github", true);
  if (!integration || typeof integration.configured !== "boolean") return null;
  return integration;
}

export function formatBytes(value: number): string {
  if (!Number.isFinite(value) || value < 0) return "—";
  if (value < 1024) return `${Math.round(value)} B`;
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let amount = value;
  let unit = -1;
  do {
    amount /= 1024;
    unit += 1;
  } while (amount >= 1024 && unit < units.length - 1);
  return `${amount.toFixed(1)} ${units[unit]}`;
}

export function getMemoryUsage(host: OpsHost): { percent: number; used: number; total: number } | null {
  const metrics = host.last_heartbeat?.metrics;
  if (!metrics || typeof metrics !== "object") return null;
  const memory = (metrics as Record<string, unknown>).memory;
  if (!memory || typeof memory !== "object") return null;

  const values = memory as Record<string, unknown>;
  const total = Number(values.total_bytes);
  const available = Number(values.available_bytes);
  if (!Number.isFinite(total) || !Number.isFinite(available) || total <= 0 || available < 0) return null;

  const used = Math.max(0, Math.min(total, total - available));
  return { percent: Math.round((used / total) * 100), used, total };
}

export function getLoadAverage(host: OpsHost): number[] | null {
  const metrics = host.last_heartbeat?.metrics;
  if (!metrics || typeof metrics !== "object") return null;
  const raw = (metrics as Record<string, unknown>).load_average;
  if (!Array.isArray(raw) || raw.length !== 3) return null;
  const values = raw.map(Number);
  return values.every(Number.isFinite) ? values : null;
}

export function getUptimeSeconds(host: OpsHost): number | null {
  const metrics = host.last_heartbeat?.metrics;
  if (!metrics || typeof metrics !== "object") return null;
  const uptime = Number((metrics as Record<string, unknown>).uptime_seconds);
  return Number.isFinite(uptime) && uptime >= 0 ? uptime : null;
}

export function formatDuration(seconds: number): string {
  const total = Math.floor(seconds);
  const days = Math.floor(total / 86_400);
  const hours = Math.floor((total % 86_400) / 3_600);
  const minutes = Math.floor((total % 3_600) / 60);
  if (days > 0) return `${days} روز و ${hours} ساعت`;
  if (hours > 0) return `${hours} ساعت و ${minutes} دقیقه`;
  return `${minutes} دقیقه`;
}

export function formatTimestamp(value: string | null): string {
  if (!value) return "دریافت نشده";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "زمان نامعتبر";
  return date.toLocaleString("fa-IR", { dateStyle: "short", timeStyle: "medium" });
}

export function freshnessPresentation(freshness: string): { label: string; tone: "positive" | "warning" | "danger" | "muted" } {
  switch (freshness) {
    case "fresh":
      return { label: "تازه و متصل", tone: "positive" };
    case "delayed":
      return { label: "با تأخیر", tone: "warning" };
    case "stale":
      return { label: "قدیمی", tone: "danger" };
    default:
      return { label: "بدون heartbeat", tone: "muted" };
  }
}

export type OpsReleaseTarget = {
  repository_full_name: string;
  component_key: string;
  release_unit: string;
  artifact_key: string;
  strategy: string;
  compose_files: string[];
  services: string[];
  compose_profiles: string[];
  broker_target_ready: boolean;
  observed_image_id: string | null;
  observed_state: string | null;
  observed_health: string | null;
  current_image_id: string | null;
  previous_image_id: string | null;
  current_artifact_id: string | null;
  previous_artifact_id: string | null;
  state_updated_at: string | null;
};
export type OpsReleaseArtifact = {
  id: string;
  repository_full_name: string;
  release_unit: string;
  artifact_key: string;
  image_id: string;
  source_commit_sha: string;
  manifest_version: string;
  validation_run_url: string;
  registered_at: string;
};
export type OpsReleaseOperation = {
  id: string;
  release_unit: string;
  operation: "promote" | "rollback" | string;
  target_image_id: string;
  expected_current_image_id: string;
  status: string;
  reason: string | null;
  result_code: string | null;
  result_summary: string | null;
  requested_by: string | null;
  approved_by: string | null;
  created_at: string;
  approved_at: string | null;
  finished_at: string | null;
};
export type OpsReleaseOverview = {
  executor: { configured: boolean; available: boolean };
  targets: OpsReleaseTarget[];
  artifacts: OpsReleaseArtifact[];
  operations: OpsReleaseOperation[];
};

export async function getOpsReleases(): Promise<OpsReleaseOverview | null> {
  const response = await authenticatedGet<OpsReleaseOverview>("/api/v1/releases", true);
  if (!response || !response.executor || !Array.isArray(response.targets)
      || !Array.isArray(response.artifacts) || !Array.isArray(response.operations)) return null;
  return response;
}
