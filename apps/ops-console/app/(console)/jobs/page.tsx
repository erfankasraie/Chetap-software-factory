import {
  cancelValidationJobAction,
  requestValidationJobAction,
  retryValidationJobAction,
} from "@/app/actions";
import { EmptyState, StatusPill } from "@/components/ops-ui";
import {
  formatTimestamp,
  getOpsComponentCatalog,
  getOpsJobs,
  getOpsUser,
} from "@/lib/ops-api";

export const metadata = { title: "درخواست‌های اعتبارسنجی" };
export const dynamic = "force-dynamic";

type PageProps = {
  searchParams: Promise<{ request?: string; job?: string }>;
};

function statusLabel(status: string): { label: string; tone: "positive" | "warning" | "danger" | "muted" | "info" } {
  switch (status) {
    case "queued": return { label: "در صف", tone: "info" };
    case "scheduled": return { label: "زمان‌بندی‌شده", tone: "info" };
    case "running": return { label: "در حال اجرا", tone: "warning" };
    case "succeeded": return { label: "موفق", tone: "positive" };
    case "failed": return { label: "ناموفق", tone: "danger" };
    case "cancelled": return { label: "لغوشده", tone: "muted" };
    case "expired": return { label: "منقضی‌شده", tone: "danger" };
    default: return { label: status, tone: "muted" };
  }
}

function requestMessage(value?: string): string | null {
  switch (value) {
    case "created": return "درخواست اعتبارسنجی به‌صورت پایدار ثبت شد.";
    case "cancelled": return "درخواست لغو ثبت شد.";
    case "requeued": return "Job دوباره به صف پایدار برگشت.";
    case "not-cancellable": return "این Job در وضعیت فعلی قابل لغو نیست.";
    case "not-retryable": return "این Job هنوز تلاش ناموفق قابل‌تکرار ندارد یا سقف تلاش‌ها تمام شده است.";
    case "catalog": return "کاتالوگ باید همگام باشد و commit به مخزن انتخاب‌شده متصل باشد.";
    case "repository": return "مخزن در موجودی Chetap Ops ثبت نشده است.";
    case "forbidden": return "نقش کاربری اجازه این عملیات را ندارد.";
    case "invalid": return "مقادیر ورودی معتبر نیستند.";
    case "unavailable": return "ارتباط با Ops API برقرار نشد.";
    case "failed": return "ثبت یا تغییر وضعیت Job ناموفق بود.";
    default: return null;
  }
}

export default async function JobsPage({ searchParams }: PageProps) {
  const [user, catalog, jobs, query] = await Promise.all([
    getOpsUser(),
    getOpsComponentCatalog(),
    getOpsJobs(50),
    searchParams,
  ]);
  const canRequest = Boolean(user?.roles.some((role) =>
    ["owner", "admin", "operator", "developer"].includes(role)
  ));
  const canOperate = Boolean(user?.roles.some((role) =>
    ["owner", "admin", "operator"].includes(role)
  ));
  const message = requestMessage(query.request);

  return (
    <>
      <div className="page-intro">
        <div>
          <span className="page-kicker">Durable CI Request Queue</span>
          <h1>درخواست‌های اعتبارسنجی</h1>
          <p>درخواست‌ها به commit ثابت و نسخهٔ Component Catalog متصل می‌شوند و سابقهٔ آن‌ها در PostgreSQL باقی می‌ماند.</p>
        </div>
        <span className="subtle-tag">Execution disabled</span>
      </div>

      <section className="job-execution-notice" role="status">
        <span className="job-notice-mark">i</span>
        <div>
          <strong>صف پایدار فعال است؛ اجرای CI هنوز غیرفعال است.</strong>
          <p>در این مرحله فقط درخواست، لغو، تلاش مجدد مجاز و تاریخچه ثبت می‌شود. هیچ Runner، Docker، Shell یا فرمانی از طریق این صفحه اجرا نمی‌شود. SHA توسط فرم pin می‌شود؛ تأیید وجود commit از Provider تا اتصال مجوز خواندن GitHub انجام نخواهد شد.</p>
        </div>
      </section>

      {message ? (
        <div className={query.request === "created" || query.request === "cancelled" || query.request === "requeued" ? "job-feedback success" : "job-feedback"} role="status">
          {message}
          {query.job ? <code dir="ltr">{query.job}</code> : null}
        </div>
      ) : null}

      {canRequest ? (
        <section className="panel job-request-panel">
          <div className="job-section-heading">
            <div><span className="page-kicker">New validation request</span><h2>ثبت درخواست جدید</h2></div>
            <span className="subtle-tag">Commit-pinned</span>
          </div>
          {catalog?.catalog ? (
            <form action={requestValidationJobAction} className="job-request-form">
              <label>
                مخزن
                <select name="repository_full_name" required defaultValue="">
                  <option value="" disabled>انتخاب مخزن</option>
                  {catalog.declared_repositories.map((repository) => (
                    <option key={repository.full_name} value={repository.full_name}>{repository.full_name}</option>
                  ))}
                </select>
              </label>
              <label>
                Commit SHA کامل
                <input name="commit_sha" dir="ltr" minLength={40} maxLength={64} pattern="[A-Fa-f0-9]{40}([A-Fa-f0-9]{24})?" placeholder="40 یا 64 کاراکتر hexadecimal" required />
              </label>
              <label className="job-paths-field">
                مسیرهای تغییر‌یافته؛ هر مسیر در یک خط
                <textarea name="changed_paths" dir="ltr" rows={5} placeholder={"app/api/v1/customer_orders.py\ncustomer-portal/app/page.tsx"} required />
              </label>
              <div className="job-form-footer">
                <small>پروفایل Quick یا Full از روی Impact سمت API انتخاب می‌شود؛ امکان کاهش Full اجباری وجود ندارد.</small>
                <button className="component-primary-button" type="submit">ثبت درخواست اعتبارسنجی</button>
              </div>
            </form>
          ) : (
            <EmptyState title="کاتالوگ هنوز همگام نشده" description="ابتدا Component Catalog را همگام کن تا مخزن‌ها و پروفایل‌های معتبر در دسترس باشند." />
          )}
        </section>
      ) : (
        <section className="panel job-request-panel">
          <EmptyState title="مجوز ثبت درخواست نداری" description="ثبت Job برای نقش‌های Developer، Operator، Admin و Owner مجاز است." />
        </section>
      )}

      <section className="panel jobs-list-panel">
        <div className="job-section-heading">
          <div><span className="page-kicker">Persistent queue</span><h2>تاریخچه Jobها</h2></div>
          <span className="subtle-tag">{jobs ? jobs.total + " درخواست" : "داده در دسترس نیست"}</span>
        </div>
        {jobs === null ? (
          <EmptyState title="صف Job در دسترس نیست" description="ارتباط API یا مجوز خواندن صف برقرار نشد." />
        ) : jobs.jobs.length === 0 ? (
          <EmptyState title="هنوز درخواستی ثبت نشده" description="پس از ثبت درخواست، وضعیت و commit مربوطه اینجا نمایش داده می‌شود." />
        ) : (
          <div className="jobs-table-scroll">
            <table className="data-table jobs-table">
              <thead><tr><th>مخزن و Commit</th><th>پروفایل</th><th>وضعیت</th><th>تلاش</th><th>ثبت</th><th>عملیات</th></tr></thead>
              <tbody>
                {jobs.jobs.map((job) => {
                  const status = statusLabel(job.status);
                  return (
                    <tr key={job.id}>
                      <td>
                        <div className="job-repository-cell">
                          <strong dir="ltr">{job.repository ?? "Repository unavailable"}</strong>
                          <code dir="ltr">{job.commit_sha ?? "—"}</code>
                          <small dir="ltr">{job.id}</small>
                        </div>
                      </td>
                      <td><span className="job-profile-tag">{job.profile}</span><small className="job-component-count">{job.affected_component_count} component</small></td>
                      <td><StatusPill label={status.label} tone={status.tone} />{job.cancel_requested_at ? <small className="job-cancel-pending">لغو در انتظار Worker</small> : null}</td>
                      <td>{job.attempt_count} / {job.max_attempts}</td>
                      <td>{formatTimestamp(job.created_at)}</td>
                      <td>
                        <div className="job-row-actions">
                          {(job.status === "queued" || job.status === "scheduled" || job.status === "running") ? (
                            <form action={cancelValidationJobAction}>
                              <input type="hidden" name="job_id" value={job.id} />
                              <button className="job-action-button" type="submit">لغو</button>
                            </form>
                          ) : null}
                          {canOperate && (job.status === "failed" || job.status === "expired") ? (
                            <form action={retryValidationJobAction}>
                              <input type="hidden" name="job_id" value={job.id} />
                              <button className="job-action-button" type="submit">تلاش مجدد</button>
                            </form>
                          ) : null}
                          {!canOperate && job.status === "failed" ? <span className="job-operator-only">تلاش مجدد نیازمند Operator</span> : null}
                        </div>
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
