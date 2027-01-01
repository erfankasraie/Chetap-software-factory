"use client";

import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check } from "@tauri-apps/plugin-updater";
import { useCallback, useEffect, useState } from "react";

type AvailableUpdate = NonNullable<Awaited<ReturnType<typeof check>>>;

const UPDATER_ENABLED = process.env.NEXT_PUBLIC_FACTORY_UPDATER_ENABLED === "true";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function AppUpdatePanel() {
  const [update, setUpdate] = useState<AvailableUpdate | null>(null);
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [message, setMessage] = useState("برای دریافت وضعیت نسخه، بررسی را اجرا کنید.");
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<number | null>(null);
  const [runtimeSupported, setRuntimeSupported] = useState<boolean | null>(null);

  const checkForUpdates = useCallback(async () => {
    if (!UPDATER_ENABLED || !isTauriRuntime()) return;
    setChecking(true);
    setError(null);
    setProgress(null);
    try {
      const available = await check({ timeout: 30_000 });
      setUpdate(available);
      setMessage(
        available
          ? "نسخه " + available.version + " آماده دریافت است. نصب فقط با تأیید شما آغاز می‌شود."
          : "این نسخه به‌روز است."
      );
    } catch (cause) {
      setUpdate(null);
      setError(
        cause instanceof Error
          ? cause.message
          : "بررسی به‌روزرسانی ناموفق بود."
      );
      setMessage("ارتباط با سرویس انتشار یا اعتبارسنجی امضای به‌روزرسانی ناموفق بود.");
    } finally {
      setChecking(false);
    }
  }, []);

  useEffect(() => {
    if (!UPDATER_ENABLED || !isTauriRuntime()) return;
    let active = true;
    void invoke<boolean>("supports_in_app_updates")
      .then((supported) => {
        if (!active) return;
        setRuntimeSupported(supported);
        if (supported) {
          void checkForUpdates();
        } else {
          setMessage("به‌روزرسانی درون‌برنامه‌ای Linux فقط برای AppImage فعال است؛ نسخه‌های DEB و RPM را باید با بسته جدید جایگزین کنید.");
        }
      })
      .catch((cause: unknown) => {
        if (!active) return;
        setRuntimeSupported(false);
        setError(cause instanceof Error ? cause.message : "بررسی نوع نصب ناموفق بود.");
      });
    return () => {
      active = false;
    };
  }, [checkForUpdates]);

  const installUpdate = async () => {
    if (!update || installing) return;
    setInstalling(true);
    setError(null);
    setProgress(0);
    let downloaded = 0;
    let contentLength: number | null = null;
    try {
      await update.downloadAndInstall((event) => {
        if (event.event === "Started") {
          contentLength = event.data.contentLength ?? null;
          setProgress(contentLength ? 0 : null);
        } else if (event.event === "Progress") {
          downloaded += event.data.chunkLength;
          if (contentLength && contentLength > 0) {
            setProgress(Math.min(100, Math.round((downloaded / contentLength) * 100)));
          }
        } else if (event.event === "Finished") {
          setProgress(100);
          setMessage("دریافت کامل شد؛ برنامه در حال راه‌اندازی مجدد است.");
        }
      });
      await relaunch();
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : "نصب به‌روزرسانی ناموفق بود."
      );
      setMessage("نسخه فعلی حفظ شده است؛ می‌توانید بعداً دوباره تلاش کنید.");
      setInstalling(false);
    }
  };

  if (!UPDATER_ENABLED || !isTauriRuntime()) return null;
  if (runtimeSupported === null) {
    return (
      <section className="update-panel" aria-live="polite">
        <div className="update-copy">
          <span className="update-icon" aria-hidden="true">↻</span>
          <div><strong>به‌روزرسانی Chetap Factory</strong><p>در حال بررسی پشتیبانی به‌روزرسانی برای نوع نصب…</p></div>
        </div>
      </section>
    );
  }

  return (
    <section className="update-panel" aria-live="polite">
      <div className="update-copy">
        <span className="update-icon" aria-hidden="true">↻</span>
        <div>
          <strong>به‌روزرسانی Chetap Factory</strong>
          <p>{message}</p>
          {error && <small className="update-error" role="alert">{error}</small>}
          {progress !== null && installing && (
            <div className="update-progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={progress}>
              <span style={{ width: progress + "%" }} />
            </div>
          )}
        </div>
      </div>
      {runtimeSupported && (
        <div className="update-actions">
          {update ? (
            <button className="button button-primary" onClick={() => void installUpdate()} disabled={checking || installing}>
              {installing ? "در حال نصب…" : "دریافت و نصب نسخه " + update.version}
            </button>
          ) : (
            <button className="button button-quiet" onClick={() => void checkForUpdates()} disabled={checking || installing}>
              {checking ? "در حال بررسی…" : "بررسی دوباره"}
            </button>
          )}
        </div>
      )}
    </section>
  );
}
