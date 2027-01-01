"use server";

import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import { OPS_SESSION_COOKIE, getSessionToken, type OpsComponentImpact } from "@/lib/ops-api";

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
    response = await fetch(`${apiBaseUrl()}/api/v1/auth/login`, {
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
      await fetch(`${apiBaseUrl()}/api/v1/auth/logout`, {
        method: "POST",
        headers: { Authorization: `Bearer ${token}` },
        cache: "no-store",
      });
    } catch {
      // The browser session is still removed even when the API is unavailable.
    }
  }

  const store = await cookies();
  store.delete(OPS_SESSION_COOKIE);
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
    ? Math.max(0, Math.min(Math.floor(payload.repositories_synced), 5000))
    : 0;
  redirect("/repositories?sync=success&count=" + count);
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

  let payload: { component_count?: unknown; manifest_version?: unknown };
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

export type ComponentImpactActionResult =
  | { ok: true; plan: OpsComponentImpact }
  | { ok: false; message: string };

export async function analyzeComponentImpactAction(
  formData: FormData,
): Promise<ComponentImpactActionResult> {
  const token = await getSessionToken();
  if (!token) return { ok: false, message: "نشست معتبر نیست؛ دوباره وارد شو." };

  const repositoryFullName = String(formData.get("repository_full_name") ?? "").trim();
  const rawPaths = String(formData.get("changed_paths") ?? "");
  const changedPaths = Array.from(new Set(
    rawPaths.split(/\\r?\\n/).map((path) => path.trim()).filter(Boolean),
  ));

  if (!repositoryFullName || repositoryFullName.length > 255 || changedPaths.length === 0 || changedPaths.length > 500) {
    return { ok: false, message: "یک مخزن و حداقل یک مسیر تغییر‌یافته وارد کن؛ سقف مسیرها ۵۰۰ مورد است." };
  }
  if (changedPaths.some((path) => path.length > 1024)) {
    return { ok: false, message: "طول یکی از مسیرها بیش از حد مجاز است." };
  }

  try {
    const response = await fetch(apiBaseUrl() + "/api/v1/components/impact", {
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

    if (response.status === 401) return { ok: false, message: "نشست منقضی شده است؛ دوباره وارد شو." };
    if (response.status === 400) return { ok: false, message: "مخزن یا یکی از مسیرها معتبر نیست." };
    if (!response.ok) return { ok: false, message: "تحلیل اثر تغییرات در API ناموفق بود." };

    const plan = await response.json() as OpsComponentImpact;
    return { ok: true, plan };
  } catch {
    return { ok: false, message: "اتصال به سرویس تحلیل اثر تغییرات برقرار نشد." };
  }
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

  let payload: { component_count?: unknown; manifest_version?: unknown };
  try {
    payload = await response.json();
  } catch {
    redirect("/components?sync=failed");
  }

  const count = typeof payload.component_count === "number"
    ? Math.max(0, Math.min(Math.floor(payload.component_count), 500))
    : 0;
  redirect("/components?sync=success&count=" + count);
}

export async function analyzeComponentImpactAction(
  formData: FormData,
): Promise<import("@/lib/ops-api").ComponentImpactActionResult> {
  const token = await getSessionToken();
  if (!token) return { ok: false, error: "نشست معتبر نیست؛ دوباره وارد شو." };

  const repositoryFullName = String(formData.get("repository_full_name") ?? "").trim();
  const rawPaths = String(formData.get("changed_paths") ?? "");
  const changedPaths = rawPaths
    .split(/\r?\n/)
    .map((path) => path.trim())
    .filter(Boolean);

  if (!repositoryFullName || repositoryFullName.length > 255) {
    return { ok: false, error: "مخزن معتبری انتخاب نشده است." };
  }
  if (changedPaths.length === 0 || changedPaths.length > 500) {
    return { ok: false, error: "بین ۱ تا ۵۰۰ مسیر تغییر‌یافته وارد کن." };
  }
  if (changedPaths.some((path) => path.length > 1_024)) {
    return { ok: false, error: "طول یکی از مسیرها بیش از حد مجاز است." };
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
    return { ok: false, error: "ارتباط با Ops API برقرار نشد." };
  }

  let payload: unknown;
  try {
    payload = await response.json();
  } catch {
    return { ok: false, error: "پاسخ API قابل‌خواندن نیست." };
  }

  if (!response.ok) {
    const message = (payload as { error?: { message?: unknown } })?.error?.message;
    return {
      ok: false,
      error: typeof message === "string" ? message : "تحلیل اثر تغییرات انجام نشد.",
    };
  }

  return { ok: true, plan: payload as import("@/lib/ops-api").OpsImpactPlan };
}
