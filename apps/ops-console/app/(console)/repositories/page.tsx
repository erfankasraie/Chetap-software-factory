import Link from "next/link";
import { syncGitHubRepositoriesAction } from "@/app/actions";
import { EmptyState, StatusPill } from "@/components/ops-ui";
import {
  formatTimestamp,
  getOpsGithubIntegration,
  getOpsRepositories,
  getOpsUser,
} from "@/lib/ops-api";

export const metadata = { title: "مخازن" };
export const dynamic = "force-dynamic";

type PageProps = {
  searchParams: Promise<{ sync?: string; count?: string; page?: string }>;
};

const visibilityLabel = (visibility: string) => {
  switch (visibility) {
    case "public": return "عمومی";
    case "private": return "خصوصی";
    case "internal": return "داخلی";
    default: return "نامشخص";
  }
};

export default async function RepositoriesPage({ searchParams }: PageProps) {
  const [integration, user, query] = await Promise.all([
    getOpsGithubIntegration(),
    getOpsUser(),
    searchParams,
  ]);
  const page = Math.max(1, Math.min(50, Number.parseInt(query.page ?? "1", 10) || 1));
  const repositories = await getOpsRepositories((page - 1) * 100);
  const canSync = Boolean(user?.roles.some((role) => ["owner", "admin", "operator"].includes(role)));
  const syncMessage = query.sync === "success"
    ? "موجودی با موفقیت همگام شد؛ " + (query.count ?? "0") + " مخزن دریافت شد."
    : query.sync === "not-configured"
      ? "GitHub App هنوز پیکربندی نشده است."
      : query.sync === "rate-limited"
        ? "در پنج دقیقهٔ اخیر تلاش همگام‌سازی انجام شده است؛ کمی بعد دوباره امتحان کن."
        : query.sync === "forbidden"
          ? "نقش کاربری اجازه همگام‌سازی موجودی را ندارد."
        : query.sync
          ? "همگام‌سازی انجام نشد؛ موجودی قبلی حفظ شده است."
          : null;

  return (
    <>
      <div className="page-intro">
        <div>
          <span className="page-kicker">GitHub · Repository Inventory</span>
          <h1>مخازن متصل</h1>
          <p>فهرست مخازن قابل‌دسترسی برای GitHub App؛ فقط metadata و بدون دریافت کد یا اجرای workflow.</p>
        </div>
        {canSync && integration?.configured ? (
          <form action={syncGitHubRepositoriesAction}>
            <button className="repository-sync-button" type="submit">همگام‌سازی موجودی</button>
          </form>
        ) : (
          <span className="subtle-tag">فقط‌خواندنی</span>
        )}
      </div>

      {syncMessage ? <div className={query.sync === "success" ? "repository-notice success" : "repository-notice"} role="status">{syncMessage}</div> : null}

      {integration === null ? (
        <section className="panel"><EmptyState title="وضعیت GitHub در دسترس نیست" description="پاسخ معتبر از API یکپارچه‌سازی دریافت نشد؛ داده‌ای به‌عنوان موجودی زنده نمایش داده نمی‌شود." /></section>
      ) : (
        <section className="repository-summary-grid">
          <article className="panel repository-summary">
            <span className="page-kicker">وضعیت اتصال</span>
            <strong>{integration.configured ? "GitHub App پیکربندی شده" : "GitHub App متصل نیست"}</strong>
            <small>{integration.required_permissions.join(" · ") || "بدون مجوز"}</small>
          </article>
          <article className="panel repository-summary">
            <span className="page-kicker">مخازن در دسترس</span>
            <strong>{new Intl.NumberFormat("fa-IR").format(integration.repository_count)}</strong>
            <small>آخرین تعداد ثبت‌شده در موجودی</small>
          </article>
          <article className="panel repository-summary">
            <span className="page-kicker">آخرین همگام‌سازی موفق</span>
            <strong>{integration.last_success_at ? formatTimestamp(integration.last_success_at) : "هنوز انجام نشده"}</strong>
            <small>{integration.last_error_code ? "آخرین تلاش با خطا روبه‌رو شده است." : "وضعیت دریافت از GitHub"}</small>
          </article>
        </section>
      )}

      {integration === null ? (
        <section className="panel"><EmptyState title="وضعیت مخازن قابل نمایش نیست" description="ابتدا اتصال API و پایگاه داده را بررسی کن." /></section>
      ) : !integration.configured ? (
        <section className="panel">
          <EmptyState
            title="اتصال GitHub هنوز آماده نیست"
            description="برای فعال‌سازی، GitHub App را با مجوزهای Metadata: Read-only و Contents: Read-only نصب کن و App ID، Installation ID و مسیر فایل کلید خصوصی را در API تنظیم کن. تا آن زمان لیست خالی می‌ماند و داده ساختگی نشان داده نمی‌شود."
          />
        </section>
      ) : repositories === null ? (
        <section className="panel"><EmptyState title="موجودی مخازن قابل دریافت نیست" description="ارتباط API یا نشست کاربر را بررسی کن؛ همگام‌سازی قبلی تغییر نکرده است." /></section>
      ) : repositories.repositories.length === 0 ? (
        <section className="panel"><EmptyState title="هنوز مخزنی همگام نشده" description="برای دریافت فهرست مخازن نصب GitHub App، همگام‌سازی موجودی را اجرا کن." /></section>
      ) : (
        <section className="panel repository-table-panel">
          <div className="repository-table-heading">
            <div><span className="page-kicker">Installed repositories</span><h2>فهرست مخازن</h2></div>
            <span className="subtle-tag">Repository metadata · {new Intl.NumberFormat("fa-IR").format(repositories.total)} مورد</span>
          </div>
          <div className="repository-list">
            {repositories.repositories.map((repository) => (
              <article className="repository-row" key={repository.id}>
                <div className="repository-main">
                  <div className="repository-name">
                    {repository.html_url ? (
                      <a href={repository.html_url} target="_blank" rel="noreferrer">{repository.full_name}</a>
                    ) : <strong>{repository.full_name}</strong>}
                    {repository.archived ? <StatusPill label="آرشیو" tone="muted" /> : null}
                    {repository.is_fork ? <span className="subtle-tag">Fork</span> : null}
                  </div>
                  <small>شاخه پیش‌فرض: <bdi dir="ltr">{repository.default_branch}</bdi> · به‌روزرسانی: {formatTimestamp(repository.provider_updated_at)}</small>
                </div>
                <div className="repository-row-actions">
                  <span className={"repository-visibility " + repository.visibility}>{visibilityLabel(repository.visibility)}</span>
                  <Link className="subtle-tag" href={"/repositories/" + repository.id + "/manifest"}>Manifest و اجزا</Link>
                </div>
              </article>
            ))}
          </div>
          <div className="repository-pagination">
            <span>صفحه {new Intl.NumberFormat("fa-IR").format(page)} از {new Intl.NumberFormat("fa-IR").format(Math.max(1, Math.ceil(repositories.total / 100)))}</span>
            <div>
              {page > 1 ? <Link href={"/repositories?page=" + (page - 1)}>قبلی</Link> : <span className="disabled">قبلی</span>}
              {page * 100 < repositories.total ? <Link href={"/repositories?page=" + (page + 1)}>بعدی</Link> : <span className="disabled">بعدی</span>}
            </div>
          </div>
          <p className="repository-footnote">موجودی با دریافت کامل صفحه‌بندی‌شده از GitHub جایگزین می‌شود؛ مخازنی که از نصب خارج شده‌اند حذف فیزیکی نمی‌شوند و صرفاً از فهرست در دسترس کنار می‌روند.</p>
        </section>
      )}
    </>
  );
}
