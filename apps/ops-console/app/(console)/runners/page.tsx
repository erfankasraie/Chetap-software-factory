import { cookies } from "next/headers";
import {
  clearRunnerEnrollmentTokenAction,
  createRunnerEnrollmentTokenAction,
  revokeRunnerAction,
} from "@/app/actions";
import { EmptyState, StatusPill } from "@/components/ops-ui";
import { formatTimestamp, getOpsHosts, getOpsRunners, getOpsUser } from "@/lib/ops-api";

export const metadata = { title: "Runnerها" };
export const dynamic = "force-dynamic";

type PageProps = {
  searchParams: Promise<{ request?: string }>;
};

function requestMessage(value?: string): string | null {
  switch (value) {
    case "token-created": return "توکن یک‌بارمصرف ساخته شد؛ آن را فقط در فرایند Enrollment روی همان Host استفاده کن.";
    case "revoked": return "هویت Runner لغو شد. Leaseهای فعال در تمدید بعدی رد می‌شوند و پس از انقضا جمع‌آوری خواهند شد.";
    case "host-not-ready": return "Host باید Agent فعال و Heartbeat تازه داشته باشد.";
    case "forbidden": return "نقش کاربری اجازهٔ مدیریت Runner را ندارد.";
    case "invalid": return "اطلاعات ورودی معتبر نیست.";
    case "unavailable": return "ارتباط با Ops API برقرار نشد.";
    case "revoke-failed": return "لغو Runner ناموفق بود.";
    case "failed": return "ساخت توکن Enrollment ناموفق بود.";
    default: return null;
  }
}

function runnerStateLabel(state: string) {
  switch (state) {
    case "ready": return { label: "آماده", tone: "positive" as const };
    case "busy": return { label: "مشغول", tone: "warning" as const };
    case "draining": return { label: "در حال تخلیه", tone: "muted" as const };
    default: return { label: state, tone: "muted" as const };
  }
}

export default async function RunnersPage({ searchParams }: PageProps) {
  const [user, hosts, runners, query, cookieStore] = await Promise.all([
    getOpsUser(),
    getOpsHosts(),
    getOpsRunners(),
    searchParams,
    cookies(),
  ]);
  const canOperate = Boolean(user?.roles.some((role) =>
    ["owner", "admin", "operator"].includes(role)
  ));
  const token = canOperate ? cookieStore.get("chetap_ops_runner_enrollment")?.value ?? null : null;
  const message = requestMessage(query.request);
  const eligibleHosts = (hosts ?? []).filter((host) =>
    host.status === "online" && host.freshness === "fresh"
  );

  return (
    <>
      <div className="page-intro">
        <div>
          <span className="page-kicker">Authenticated Worker Identity</span>
          <h1>Runnerها</h1>
          <p>هویت مستقل Ed25519 روی Host ثبت‌شده، Heartbeat امضاشده، Claim اتمیک و Lease کوتاه‌عمر.</p>
        </div>
        <span className="subtle-tag">Command execution gated</span>
      </div>

      <section className="job-execution-notice" role="status">
        <span className="job-notice-mark">i</span>
        <div>
          <strong>Runner protocol فعال است؛ اجرای فرمان هنوز غیرفعال است.</strong>
          <p>Runner فقط Jobهایی را می‌بیند که هم commit آن‌ها توسط Provider تأیید شده باشد و هم اجرای آن‌ها صریحاً فعال شده باشد. درخواست‌های فعلی با وضعیت pending و execution_enabled=false قابل Claim نیستند. API هیچ آرایهٔ command یا argv به Runner برنمی‌گرداند.</p>
        </div>
      </section>

      {message ? (
        <div className={query.request === "token-created" || query.request === "revoked" ? "job-feedback success" : "job-feedback"} role="status">
          {message}
        </div>
      ) : null}

      {token ? (
        <section className="runner-token-panel">
          <strong>توکن Enrollment — فقط یک‌بار قابل مشاهده</strong>
          <p>این توکن ۱۵ دقیقه اعتبار دارد و به‌صورت plaintext در پایگاه داده ذخیره نشده است. آن را به‌صورت امن روی Host هدف مصرف کن؛ پس از کپی، دکمهٔ زیر را بزن تا از مرورگر حذف شود.</p>
          <code className="runner-token-value" dir="ltr">{token}</code>
          <form action={clearRunnerEnrollmentTokenAction}>
            <button className="job-action-button" type="submit">توکن را کپی کردم؛ پنهان کن</button>
          </form>
        </section>
      ) : null}

      {canOperate ? (
        <section className="panel job-request-panel">
          <div className="job-section-heading">
            <div><span className="page-kicker">One-time enrollment</span><h2>ثبت Runner جدید</h2></div>
            <span className="subtle-tag">15-minute token</span>
          </div>
          {eligibleHosts.length > 0 ? (
            <form action={createRunnerEnrollmentTokenAction} className="runner-enroll-grid">
              <label>
                Host آماده
                <select name="host_id" required defaultValue="">
                  <option value="" disabled>انتخاب Host دارای Heartbeat تازه</option>
                  {eligibleHosts.map((host) => (
                    <option key={host.id} value={host.id}>{host.name} · {host.hostname}</option>
                  ))}
                </select>
              </label>
              <label>
                نام Runner
                <input name="runner_name" dir="ltr" maxLength={120} pattern="[A-Za-z0-9][A-Za-z0-9_.-]{0,119}" placeholder="redlab-quick-01" required />
              </label>
              <label>
                حداکثر Job هم‌زمان
                <select name="max_parallel_jobs" defaultValue="1">
                  <option value="1">1</option>
                  <option value="2">2</option>
                  <option value="4">4</option>
                </select>
              </label>
              <div className="runner-profile-options">
                <label><input type="checkbox" name="allowed_profiles" value="quick" defaultChecked /> Quick</label>
                <label><input type="checkbox" name="allowed_profiles" value="full" defaultChecked /> Full</label>
              </div>
              <div className="runner-form-footer">
                <small>Integration و Manual Gate در این نسخه قابل واگذاری به Runner نیستند.</small>
                <button className="component-primary-button" type="submit">ساخت توکن Enrollment</button>
              </div>
            </form>
          ) : (
            <EmptyState title="Host آماده‌ای وجود ندارد" description="برای ثبت Runner ابتدا Host Agent را روی یک Host نصب کن و Heartbeat تازه بفرست." />
          )}
        </section>
      ) : null}

      <section className="panel jobs-list-panel">
        <div className="job-section-heading">
          <div><span className="page-kicker">Runner inventory</span><h2>هویت‌های ثبت‌شده</h2></div>
          <span className="subtle-tag">{runners ? runners.length + " Runner" : "داده در دسترس نیست"}</span>
        </div>
        {runners === null ? (
          <EmptyState title="موجودی Runner در دسترس نیست" description="ارتباط API یا مجوز Operator را بررسی کن." />
        ) : runners.length === 0 ? (
          <EmptyState title="هنوز Runner ثبت نشده" description="پس از آماده‌شدن Host Agent می‌توانی یک هویت Runner مستقل بسازی." />
        ) : (
          <div className="jobs-table-scroll">
            <table className="data-table">
              <thead><tr><th>Runner / Host</th><th>وضعیت</th><th>پروفایل‌ها</th><th>ظرفیت</th><th>آخرین Heartbeat</th><th>عملیات</th></tr></thead>
              <tbody>
                {runners.map((runner) => {
                  const state = runnerStateLabel(runner.runner_state);
                  return (
                    <tr key={runner.id}>
                      <td><div className="runner-row-primary"><strong>{runner.name}</strong><small>{runner.host_name}</small><code dir="ltr">{runner.id}</code></div></td>
                      <td>
                        <StatusPill label={runner.status === "active" ? state.label : "لغوشده"} tone={runner.status === "active" ? state.tone : "danger"} />
                        <small className="runner-state">{runner.active_attempts} / {runner.max_parallel_jobs} active · seq {runner.last_sequence}</small>
                      </td>
                      <td><div className="runner-profiles">{runner.allowed_profiles.map((profile) => <span className="runner-profile-chip" key={profile}>{profile}</span>)}</div></td>
                      <td>{runner.max_parallel_jobs}</td>
                      <td>{formatTimestamp(runner.last_seen_at)}</td>
                      <td>
                        {canOperate && runner.status === "active" ? (
                          <form action={revokeRunnerAction}>
                            <input type="hidden" name="runner_id" value={runner.id} />
                            <button className="runner-revoke-button" type="submit">لغو هویت</button>
                          </form>
                        ) : <span className="runner-disabled-note">—</span>}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </section>
    </>
  );
}
