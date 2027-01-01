"use server";

import { randomUUID } from "node:crypto";

import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import {
  OPS_SESSION_COOKIE,
  getSessionToken,
  type ComponentImpactActionResult,
  type OpsComponentImpact,
} from "@/lib/ops-api";

function apiBaseUrl(): string {
  return (process.env.OPS_API_BASE_URL || "http://127.0.0.1:18080").replace(/\/+$/, "");
}

export async function loginAction(formData: FormData): Promise<void> {
  const email = String(formData.get("email") ?? "").trim().toLowerCase();
  const password = String(formData.get("password") ?? "");

  if (!email || !password || email.length > 254 || password.length > 256) {
    redirect("/login?error=invalid");
  }

  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/auth/login", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ email, password }),
      cache: "no-store",
    });
  } catch {
    redirect("/login?error=unavailable");
  }

  if (response.status === 429) redirect("/login?error=throttled");
  if (!response.ok) redirect("/login?error=credentials");

  let payload: { access_token?: unknown; expires_in?: unknown };
  try {
    payload = await response.json();
  } catch {
    redirect("/login?error=unavailable");
  }

  if (typeof payload.access_token !== "string" || !payload.access_token) {
    redirect("/login?error=unavailable");
  }

  const maxAge = typeof payload.expires_in === "number"
    ? Math.max(60, Math.min(payload.expires_in, 43_200))
    : 43_200;
  const secureCookie = process.env.OPS_COOKIE_SECURE
    ? process.env.OPS_COOKIE_SECURE === "true"
    : process.env.NODE_ENV === "production";

  const store = await cookies();
  store.set(OPS_SESSION_COOKIE, payload.access_token, {
    httpOnly: true,
    secure: secureCookie,
    sameSite: "strict",
    path: "/",
    maxAge,
  });

  redirect("/");
}

export async function logoutAction(): Promise<void> {
  const token = await getSessionToken();
  if (token) {
    try {
      await fetch(apiBaseUrl() + "/api/v1/auth/logout", {
        method: "POST",
        headers: { Authorization: "Bearer " + token },
        cache: "no-store",
      });
    } catch {
      // Remove the browser session even if the API is temporarily unavailable.
    }
  }

  const store = await cookies();
  store.delete(OPS_SESSION_COOKIE);
  store.set(OPS_RUNNER_ENROLLMENT_COOKIE, "", {
    httpOnly: true,
    sameSite: "strict",
    secure: process.env.OPS_COOKIE_SECURE === "true",
    path: "/runners",
    maxAge: 0,
  });
  redirect("/login?loggedOut=1");
}

export async function syncGitHubRepositoriesAction(): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");

  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/integrations/github/sync", {
      method: "POST",
      headers: { Authorization: "Bearer " + token },
      cache: "no-store",
    });
  } catch {
    redirect("/repositories?sync=unavailable");
  }

  if (response.status === 403) redirect("/repositories?sync=forbidden");
  if (response.status === 503) redirect("/repositories?sync=not-configured");
  if (response.status === 429) redirect("/repositories?sync=rate-limited");
  if (!response.ok) redirect("/repositories?sync=failed");

  let payload: { repositories_synced?: unknown };
  try {
    payload = await response.json();
  } catch {
    redirect("/repositories?sync=failed");
  }

  const count = typeof payload.repositories_synced === "number"
    ? Math.max(0, Math.min(Math.floor(payload.repositories_synced), 5_000))
    : 0;
  redirect("/repositories?sync=success&count=" + count);
}



function repositoryManifestPath(repositoryId: string, action: string, result: string): never {
  redirect(
    "/repositories/" + encodeURIComponent(repositoryId) + "/manifest?action="
      + encodeURIComponent(action) + "&result=" + encodeURIComponent(result),
  );
}

export async function discoverRepositoryManifestAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");

  const repositoryId = String(formData.get("repository_id") ?? "");
  if (!/^[0-9a-f-]{36}$/i.test(repositoryId)) redirect("/repositories?manifest=invalid");

  let response: Response;
  try {
    response = await fetch(
      apiBaseUrl() + "/api/v1/repositories/" + encodeURIComponent(repositoryId) + "/manifest/discover",
      {
        method: "POST",
        headers: { Authorization: "Bearer " + token },
        cache: "no-store",
      },
    );
  } catch {
    repositoryManifestPath(repositoryId, "discover", "unavailable");
  }

  if (response.ok) {
    const payload = await response.json().catch(() => ({})) as { status?: unknown };
    const status = typeof payload.status === "string" ? payload.status : "unknown";
    repositoryManifestPath(repositoryId, "discover", status);
  }

  if (response.status === 403) repositoryManifestPath(repositoryId, "discover", "forbidden");
  if (response.status === 404) repositoryManifestPath(repositoryId, "discover", "repository");
  if (response.status === 412) repositoryManifestPath(repositoryId, "discover", "contents-permission");
  if (response.status === 429) repositoryManifestPath(repositoryId, "discover", "rate-limited");
  if (response.status === 503) repositoryManifestPath(repositoryId, "discover", "not-configured");

  const payload = await response.json().catch(() => ({})) as { error?: { code?: unknown } };
  const code = typeof payload.error?.code === "string" ? payload.error.code : "failed";
  repositoryManifestPath(repositoryId, "discover", code);
}

export async function approveRepositoryManifestAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");

  const repositoryId = String(formData.get("repository_id") ?? "");
  if (!/^[0-9a-f-]{36}$/i.test(repositoryId)) redirect("/repositories?manifest=invalid");

  let response: Response;
  try {
    response = await fetch(
      apiBaseUrl() + "/api/v1/repositories/" + encodeURIComponent(repositoryId) + "/manifest/approve",
      {
        method: "POST",
        headers: { Authorization: "Bearer " + token },
        cache: "no-store",
      },
    );
  } catch {
    repositoryManifestPath(repositoryId, "approve", "unavailable");
  }

  if (response.ok) repositoryManifestPath(repositoryId, "approve", "success");
  if (response.status === 403) repositoryManifestPath(repositoryId, "approve", "forbidden");
  if (response.status === 409) repositoryManifestPath(repositoryId, "approve", "stale-or-not-pending");
  if (response.status === 412) repositoryManifestPath(repositoryId, "approve", "contents-permission");
  if (response.status === 422) repositoryManifestPath(repositoryId, "approve", "contracts-invalid");
  if (response.status === 429) repositoryManifestPath(repositoryId, "approve", "rate-limited");

  const payload = await response.json().catch(() => ({})) as { error?: { code?: unknown } };
  const code = typeof payload.error?.code === "string" ? payload.error.code : "failed";
  repositoryManifestPath(repositoryId, "approve", code);
}

export async function syncComponentCatalogAction(): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");

  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/components/sync", {
      method: "POST",
      headers: { Authorization: "Bearer " + token },
      cache: "no-store",
    });
  } catch {
    redirect("/components?sync=unavailable");
  }

  if (response.status === 403) redirect("/components?sync=forbidden");
  if (!response.ok) redirect("/components?sync=failed");

  let payload: { component_count?: unknown };
  try {
    payload = await response.json();
  } catch {
    redirect("/components?sync=failed");
  }

  const count = typeof payload.component_count === "number"
    ? Math.max(0, Math.min(Math.floor(payload.component_count), 200))
    : 0;
  redirect("/components?sync=success&count=" + count);
}

export async function analyzeComponentImpactAction(
  formData: FormData,
): Promise<ComponentImpactActionResult> {
  const token = await getSessionToken();
  if (!token) return { ok: false, message: "نشست معتبر نیست؛ دوباره وارد شو." };

  const repositoryFullName = String(formData.get("repository_full_name") ?? "").trim();
  const rawPaths = String(formData.get("changed_paths") ?? "");
  const changedPaths = Array.from(new Set(
    rawPaths.split(/\r?\n/).map((path) => path.trim()).filter(Boolean),
  ));

  if (!repositoryFullName || repositoryFullName.length > 255) {
    return { ok: false, message: "مخزن معتبری انتخاب نشده است." };
  }
  if (changedPaths.length === 0 || changedPaths.length > 500) {
    return { ok: false, message: "بین ۱ تا ۵۰۰ مسیر تغییر‌یافته وارد کن." };
  }
  if (changedPaths.some((path) => path.length > 1_024)) {
    return { ok: false, message: "طول یکی از مسیرها بیش از حد مجاز است." };
  }

  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/components/impact", {
      method: "POST",
      headers: {
        Authorization: "Bearer " + token,
        "content-type": "application/json",
      },
      body: JSON.stringify({
        repository_full_name: repositoryFullName,
        changed_paths: changedPaths,
      }),
      cache: "no-store",
    });
  } catch {
    return { ok: false, message: "ارتباط با Ops API برقرار نشد." };
  }

  let payload: unknown;
  try {
    payload = await response.json();
  } catch {
    return { ok: false, message: "پاسخ API قابل‌خواندن نیست." };
  }

  if (!response.ok) {
    const message = (payload as { error?: { message?: unknown } })?.error?.message;
    return {
      ok: false,
      message: typeof message === "string" ? message : "تحلیل اثر تغییرات انجام نشد.",
    };
  }

  return { ok: true, plan: payload as OpsComponentImpact };
}


export async function requestValidationJobAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");

  const repositoryFullName = String(formData.get("repository_full_name") ?? "").trim();
  const commitSha = String(formData.get("commit_sha") ?? "").trim().toLowerCase();
  const rawPaths = String(formData.get("changed_paths") ?? "");
  const changedPaths = Array.from(new Set(
    rawPaths.split(/\r?\n/).map((path) => path.trim()).filter(Boolean),
  ));
  if (!repositoryFullName || !/^[0-9a-f]{40}(?:[0-9a-f]{24})?$/.test(commitSha)
      || changedPaths.length === 0 || changedPaths.length > 500
      || changedPaths.some((path) => path.length > 1_024)) {
    redirect("/jobs?request=invalid");
  }

  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/jobs", {
      method: "POST",
      headers: {
        Authorization: "Bearer " + token,
        "content-type": "application/json",
        "idempotency-key": randomUUID(),
      },
      body: JSON.stringify({
        repository_full_name: repositoryFullName,
        commit_sha: commitSha,
        changed_paths: changedPaths,
      }),
      cache: "no-store",
    });
  } catch {
    redirect("/jobs?request=unavailable");
  }
  if (response.status === 403) redirect("/jobs?request=forbidden");
  if (response.status === 404) redirect("/jobs?request=repository");
  if (response.status === 409) redirect("/jobs?request=catalog");
  if (!response.ok) redirect("/jobs?request=failed");

  let payload: { id?: unknown };
  try {
    payload = await response.json();
  } catch {
    redirect("/jobs?request=failed");
  }
  if (typeof payload.id !== "string") redirect("/jobs?request=failed");
  redirect("/jobs?request=created&job=" + encodeURIComponent(payload.id));
}

export async function cancelValidationJobAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");
  const jobId = String(formData.get("job_id") ?? "");
  if (!/^[0-9a-f-]{36}$/i.test(jobId)) redirect("/jobs?request=invalid");

  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/jobs/" + encodeURIComponent(jobId) + "/cancel", {
      method: "POST",
      headers: { Authorization: "Bearer " + token },
      cache: "no-store",
    });
  } catch {
    redirect("/jobs?request=unavailable");
  }
  if (response.status === 409) redirect("/jobs?request=not-cancellable");
  if (!response.ok) redirect("/jobs?request=failed");
  redirect("/jobs?request=cancelled");
}

export async function retryValidationJobAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");
  const jobId = String(formData.get("job_id") ?? "");
  if (!/^[0-9a-f-]{36}$/i.test(jobId)) redirect("/jobs?request=invalid");

  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/jobs/" + encodeURIComponent(jobId) + "/retry", {
      method: "POST",
      headers: { Authorization: "Bearer " + token },
      cache: "no-store",
    });
  } catch {
    redirect("/jobs?request=unavailable");
  }
  if (response.status === 403) redirect("/jobs?request=forbidden");
  if (response.status === 409) redirect("/jobs?request=not-retryable");
  if (!response.ok) redirect("/jobs?request=failed");
  redirect("/jobs?request=requeued");
}


const OPS_RUNNER_ENROLLMENT_COOKIE = "chetap_ops_runner_enrollment";

export async function createRunnerEnrollmentTokenAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");

  const hostId = String(formData.get("host_id") ?? "").trim();
  const runnerName = String(formData.get("runner_name") ?? "").trim();
  const allowedProfiles = Array.from(new Set(
    formData.getAll("allowed_profiles")
      .map((value) => String(value).trim())
      .filter((value): value is "quick" | "full" => value === "quick" || value === "full"),
  ));
  const maxParallelJobs = Number(formData.get("max_parallel_jobs") ?? "1");

  if (!/^[0-9a-f-]{36}$/i.test(hostId)
      || !/^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,119}$/.test(runnerName)
      || allowedProfiles.length === 0
      || !Number.isInteger(maxParallelJobs)
      || maxParallelJobs < 1 || maxParallelJobs > 4) {
    redirect("/runners?request=invalid");
  }

  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/runners/enrollment-tokens", {
      method: "POST",
      headers: {
        Authorization: "Bearer " + token,
        "content-type": "application/json",
      },
      body: JSON.stringify({
        host_id: hostId,
        runner_name: runnerName,
        allowed_profiles: allowedProfiles,
        max_parallel_jobs: maxParallelJobs,
      }),
      cache: "no-store",
    });
  } catch {
    redirect("/runners?request=unavailable");
  }

  if (response.status === 403) redirect("/runners?request=forbidden");
  if (response.status === 409) redirect("/runners?request=host-not-ready");
  if (!response.ok) redirect("/runners?request=failed");

  let payload: { enrollment_token?: unknown };
  try {
    payload = await response.json();
  } catch {
    redirect("/runners?request=failed");
  }
  if (typeof payload.enrollment_token !== "string" || payload.enrollment_token.length < 32) {
    redirect("/runners?request=failed");
  }

  const store = await cookies();
  store.set(OPS_RUNNER_ENROLLMENT_COOKIE, payload.enrollment_token, {
    httpOnly: true,
    sameSite: "strict",
    secure: process.env.OPS_COOKIE_SECURE === "true",
    path: "/runners",
    maxAge: 900,
  });
  redirect("/runners?request=token-created");
}

export async function clearRunnerEnrollmentTokenAction(): Promise<void> {
  const store = await cookies();
  store.set(OPS_RUNNER_ENROLLMENT_COOKIE, "", {
    httpOnly: true,
    sameSite: "strict",
    secure: process.env.OPS_COOKIE_SECURE === "true",
    path: "/runners",
    maxAge: 0,
  });
  redirect("/runners");
}

export async function revokeRunnerAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");
  const runnerId = String(formData.get("runner_id") ?? "");
  if (!/^[0-9a-f-]{36}$/i.test(runnerId)) redirect("/runners?request=invalid");

  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/runners/" + encodeURIComponent(runnerId) + "/revoke", {
      method: "POST",
      headers: { Authorization: "Bearer " + token },
      cache: "no-store",
    });
  } catch {
    redirect("/runners?request=unavailable");
  }
  if (response.status === 403) redirect("/runners?request=forbidden");
  if (!response.ok) redirect("/runners?request=revoke-failed");
  redirect("/runners?request=revoked");
}


export async function requestReleaseOperationAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");
  const operation = String(formData.get("operation") ?? "");
  const repositoryFullName = String(formData.get("repository_full_name") ?? "");
  const releaseUnit = String(formData.get("release_unit") ?? "");
  const artifactId = String(formData.get("artifact_id") ?? "");
  const reason = String(formData.get("reason") ?? "").trim();
  if (!["promote", "rollback"].includes(operation)
      || repositoryFullName !== "erfankasraie/Chetap-print-server"
      || !/^[a-z][a-z0-9-]{0,79}$/.test(releaseUnit)
      || (operation === "promote" && !/^[0-9a-f-]{36}$/i.test(artifactId))
      || reason.length > 500) {
    redirect("/releases?request=invalid");
  }
  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/releases/operations", {
      method: "POST",
      headers: { Authorization: "Bearer " + token, "content-type": "application/json" },
      body: JSON.stringify({
        operation, repository_full_name: repositoryFullName, release_unit: releaseUnit,
        artifact_id: operation === "promote" ? artifactId : null, reason: reason || null,
      }),
      cache: "no-store",
    });
  } catch {
    redirect("/releases?request=unavailable");
  }
  if (!response.ok) {
    const payload = await response.json().catch(() => ({})) as { error?: { code?: unknown } };
    const code = typeof payload.error?.code === "string" ? payload.error.code : "failed";
    redirect("/releases?request=" + encodeURIComponent(code));
  }
  redirect("/releases?request=requested");
}

export async function approveReleaseOperationAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");
  const id = String(formData.get("operation_id") ?? "");
  if (!/^[0-9a-f-]{36}$/i.test(id)) redirect("/releases?request=invalid");
  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/releases/operations/" + encodeURIComponent(id) + "/approve", {
      method: "POST", headers: { Authorization: "Bearer " + token }, cache: "no-store",
    });
  } catch {
    redirect("/releases?request=unavailable");
  }
  if (!response.ok) redirect("/releases?request=approval-failed");
  redirect("/releases?request=approved");
}

export async function rejectReleaseOperationAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");
  const id = String(formData.get("operation_id") ?? "");
  const reason = String(formData.get("reason") ?? "").trim();
  if (!/^[0-9a-f-]{36}$/i.test(id) || !reason || reason.length > 500) {
    redirect("/releases?request=invalid");
  }
  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/releases/operations/" + encodeURIComponent(id) + "/reject", {
      method: "POST",
      headers: { Authorization: "Bearer " + token, "content-type": "application/json" },
      body: JSON.stringify({ reason }), cache: "no-store",
    });
  } catch {
    redirect("/releases?request=unavailable");
  }
  if (!response.ok) redirect("/releases?request=rejection-failed");
  redirect("/releases?request=rejected");
}

export async function reconcileReleaseStateAction(formData: FormData): Promise<void> {
  const token = await getSessionToken();
  if (!token) redirect("/login?error=session");
  const releaseUnit = String(formData.get("release_unit") ?? "");
  if (!/^[a-z][a-z0-9-]{0,79}$/.test(releaseUnit)) redirect("/releases?request=invalid");
  let response: Response;
  try {
    response = await fetch(apiBaseUrl() + "/api/v1/releases/reconcile", {
      method: "POST",
      headers: { Authorization: "Bearer " + token, "content-type": "application/json" },
      body: JSON.stringify({ release_unit: releaseUnit }), cache: "no-store",
    });
  } catch {
    redirect("/releases?request=unavailable");
  }
  if (!response.ok) redirect("/releases?request=reconcile-failed");
  redirect("/releases?request=reconciled");
}
