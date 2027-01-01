"use server";

import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import { OPS_SESSION_COOKIE, getSessionToken } from "@/lib/ops-api";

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
