import Link from "next/link";
import {
  approveRepositoryManifestAction,
  discoverRepositoryManifestAction,
} from "@/app/actions";
import { EmptyState, StatusPill } from "@/components/ops-ui";
import {
  formatTimestamp,
  getOpsRepositoryManifest,
  getOpsUser,
} from "@/lib/ops-api";

export const dynamic = "force-dynamic";

type PageProps = {
  params: Promise<{ repositoryId: string }>;
  searchParams: Promise<{ action?: string; result?: string }>;
};

const discoveryPresentation = (status: string) => {
  switch (status) {
    case "valid": return { label: "Manifest معتبر", tone: "positive" as const };
    case "invalid": return { label: "Manifest نامعتبر", tone: "danger" as const };
    case "missing": return { label: "فایل Manifest وجود ندارد", tone: "warning" as const };
    case "provider_error": return { label: "خطای دریافت از GitHub", tone: "danger" as const };
    default: return { label: "هنوز بررسی نشده", tone: "muted" as const };
  }
};

const approvalPresentation = (status: string) => {
  switch (status) {
    case "approved": return { label: "تأیید شده", tone: "positive" as const };
    case "pending": return { label: "در انتظار تأیید", tone: "warning" as const };
    case "blocked": return { label: "نسخهٔ جدید مسدود است", tone: "danger" as const };
    default: return { label: "بدون تأیید", tone: "muted" as const };
  }
};

const resultMessage = (action?: string, result?: string) => {
  if (!action || !result) return null;
  if (action === "discover") {
    if (result === "valid") return { text: "Manifest از Commit دقیق شاخه دریافت و اعتبارسنجی شد.", success: true };
    if (result === "invalid") return { text: "فایل دریافت شد اما اعتبارسنجی Manifest ناموفق بود؛ خطاها در Snapshot ثبت شدند.", success: false };
    if (result === "missing") return { text: "در Commit فعلی فایل .chetap/factory.yaml وجود ندارد.", success: false };
    if (result === "rate-limited") return { text: "برای این مخزن در یک دقیقهٔ اخیر Discovery انجام شده است.", success: false };
    if (result === "contents-permission") return { text: "GitHub App به مجوز Contents: Read نیاز دارد؛ پس از تغییر مجوز باید App را دوباره نصب کنی.", success: false };
    if (result === "not-configured") return { text: "GitHub App هنوز پیکربندی نشده است.", success: false };
    if (result === "forbidden") return { text: "نقش کاربری اجازهٔ Discovery ندارد.", success: false };
    if (result === "unavailable") return { text: "ارتباط با GitHub یا Ops API برقرار نشد.", success: false };
    return { text: "Discovery انجام نشد: " + result, success: false };
  }
  if (action === "approve") {
    if (result === "success") return { text: "Snapshot تأیید شد و Componentهای آن در کاتالوگ Repository-owned ثبت شدند. هیچ Build یا Deploy اجرا نشد.", success: true };
    if (result === "stale-or-not-pending") return { text: "Snapshot دیگر تازه یا در وضعیت Pending نیست؛ ابتدا Manifest را دوباره Discover کن.", success: false };
    if (result === "contracts-invalid") return { text: "قراردادهای این Manifest با Repositoryهای تأییدشده سازگار نیستند.", success: false };
    if (result === "contents-permission") return { text: "برای بررسی تازگی Snapshot مجوز Contents: Read لازم است.", success: false };
    if (result === "forbidden") return { text: "فقط Owner یا Admin می‌تواند Manifest را تأیید کند.", success: false };
    if (result === "unavailable") return { text: "ارتباط با GitHub یا Ops API برقرار نشد.", success: false };
    return { text: "تأیید انجام نشد: " + result, success: false };
  }
  return null;
};

export default async function RepositoryManifestPage({ params, searchParams }: PageProps) {
  const [{ repositoryId }, query, user] = await Promise.all([
    params,
    searchParams,
    getOpsUser(),
  ]);
  const manifest = await getOpsRepositoryManifest(repositoryId);
  const canDiscover = Boolean(user?.roles.some((role) => ["owner", "admin", "operator"].includes(role)));
  const canApprove = Boolean(user?.roles.some((role) => ["owner", "admin"].includes(role)));
  const state = manifest?.state ?? null;
  const latest = state?.latest ?? null;
  const approved = state?.approved ?? null;
  const discovery = discoveryPresentation(state?.status ?? "never_discovered");
  const approval = approvalPresentation(state?.approval_state ?? "none");
  const message = resultMessage(query.action, query.result);

  const rawComponents = latest?.manifest?.components;
  const components = Array.isArray(rawComponents)
    ? rawComponents.filter((value): value is Record<string, unknown> =>
        Boolean(value) && typeof value === "object" && !Array.isArray(value),
      )
    : [];

  return (
    <>
      <div className="page-intro">
        <div>
          <span className="page-kicker">Repository-owned Configuration</span>
          <h1>Manifest مخزن</h1>
          <p>بررسی فایل .chetap/factory.yaml در Commit دقیق شاخهٔ پیش‌فرض، تاریخچهٔ Snapshotها و تأیید نسخهٔ معنایی.</p>
        </div>
        <Link className="subtle-tag" href="/repositories">بازگشت به مخازن</Link>
      </div>

      {message ? (
        <div className={message.success ? "repository-notice success" : "repository-notice"} role="status">
          {message.text}
        </div>
      ) : null}

      {manifest === null ? (
        <section className="panel">
          <EmptyState
            title="وضعیت Manifest قابل دریافت نیست"
            description="ممکن است مخزن ثبت نشده باشد یا API/نشست پاسخ معتبر نداده باشد. به فهرست مخازن برگرد و اتصال را بررسی کن."
          />
        </section>
      ) : (
        <>
          <section className="panel repository-manifest-header">
            <div className="repository-table-heading">
              <div>
                <span className="page-kicker">GitHub Repository</span>
                <h2 dir="ltr">{manifest.repository.full_name}</h2>
                <p>Default branch: <bdi dir="ltr">{manifest.repository.default_branch}</bdi></p>
              </div>
              <div className="repository-manifest-badges">
                <StatusPill
                  label={manifest.repository.available ? "دسترسی GitHub فعال" : "مخزن خارج از Installation"}
                  tone={manifest.repository.available ? "positive" : "danger"}
                />
                <StatusPill label={discovery.label} tone={discovery.tone} />
                <StatusPill label={approval.label} tone={approval.tone} />
              </div>
            </div>
            <div className="repository-manifest-actions">
              {canDiscover && manifest.repository.available ? (
                <form action={discoverRepositoryManifestAction}>
                  <input type="hidden" name="repository_id" value={repositoryId} />
                  <button className="repository-sync-button" type="submit">Discover از Commit جاری</button>
                </form>
              ) : null}
              {canApprove && state?.approval_state === "pending" && latest?.discovery_status === "valid" ? (
                <form action={approveRepositoryManifestAction}>
                  <input type="hidden" name="repository_id" value={repositoryId} />
                  <button className="component-primary-button" type="submit">تأیید Manifest و ثبت Catalog</button>
                </form>
              ) : null}
              {!canDiscover ? <span className="subtle-tag">فقط مشاهده</span> : null}
            </div>
            <p className="repository-footnote">
              Discovery فقط فایل Manifest را از GitHub می‌خواند. تأیید آن مجوز اجرای Tool، ساخت Job، دسترسی Runner یا انتشار Production ایجاد نمی‌کند.
            </p>
          </section>

          <section className="component-catalog-summary">
            <article className="panel component-summary-card">
              <span className="page-kicker">آخرین Snapshot</span>
              <strong>{latest ? discoveryPresentation(latest.discovery_status).label : "ثبت نشده"}</strong>
              <small>{latest ? formatTimestamp(latest.discovered_at) : "هنوز Discovery انجام نشده"}</small>
            </article>
            <article className="panel component-summary-card">
              <span className="page-kicker">آخرین Commit</span>
              <strong>{latest ? <bdi dir="ltr">{latest.commit_sha.slice(0, 12)}…</bdi> : "—"}</strong>
              <small>Full SHA در جزئیات پایین</small>
            </article>
            <article className="panel component-summary-card">
              <span className="page-kicker">Canonical Digest</span>
              <strong>{latest?.canonical_digest ? <bdi dir="ltr">{latest.canonical_digest.slice(0, 20)}…</bdi> : "—"}</strong>
              <small>RFC 8785 · SHA-256</small>
            </article>
            <article className="panel component-summary-card">
              <span className="page-kicker">نسخهٔ تأییدشده</span>
              <strong>{approved ? <bdi dir="ltr">{approved.commit_sha.slice(0, 12)}…</bdi> : "ندارد"}</strong>
              <small>{state?.approved_at ? formatTimestamp(state.approved_at) : "بدون تأیید انسانی"}</small>
            </article>
          </section>

          {latest ? (
            <section className="panel repository-manifest-detail">
              <div className="repository-table-heading">
                <div><span className="page-kicker">Latest Manifest Snapshot</span><h2>مشخصات Manifest</h2></div>
                <span className="subtle-tag">Validator {latest.validator_version}</span>
              </div>
              {latest.project ? (
                <div className="component-meta-grid">
                  <div><small>Project Key</small><strong><code>{latest.project.key}</code></strong></div>
                  <div><small>نام پروژه</small><strong>{latest.project.name}</strong></div>
                  <div><small>نسخه</small><strong>{latest.project.version ?? "ثبت نشده"}</strong></div>
                  <div><small>Schema</small><strong>v{latest.schema_version}</strong></div>
                </div>
              ) : (
                <p className="repository-footnote">Project metadata از این Snapshot معتبر استخراج نشده است.</p>
              )}
              <div className="component-detail-block">
                <small>Commit SHA</small>
                <code dir="ltr">{latest.commit_sha}</code>
              </div>
              {latest.git_blob_sha ? (
                <div className="component-detail-block">
                  <small>Git Blob SHA</small>
                  <code dir="ltr">{latest.git_blob_sha}</code>
                </div>
              ) : null}
              {latest.canonical_digest ? (
                <div className="component-detail-block">
                  <small>Canonical Digest</small>
                  <code dir="ltr">{latest.canonical_digest}</code>
                </div>
              ) : null}
              {components.length > 0 ? (
                <div className="component-detail-block">
                  <small>Componentهای کشف‌شده · {components.length}</small>
                  <div className="component-chip-list">
                    {components.map((component, index) => {
                      const key = typeof component.key === "string" ? component.key : "component-" + index;
                      const name = typeof component.name === "string" ? component.name : key;
                      return <code key={key}>{name} · {key}</code>;
                    })}
                  </div>
                </div>
              ) : null}
              {latest.validation_errors.length > 0 ? (
                <div className="component-manual-gates">
                  <strong>خطاهای اعتبارسنجی · {latest.validation_errors.length}</strong>
                  {latest.validation_errors.map((issue, index) => (
                    <small key={issue.code + issue.path + index}>
                      <bdi dir="ltr">{issue.code}</bdi> · <bdi dir="ltr">{issue.path}</bdi>
                      <br />
                      {issue.message}
                    </small>
                  ))}
                </div>
              ) : null}
            </section>
          ) : (
            <section className="panel">
              <EmptyState
                title="برای این مخزن Snapshot ثبت نشده است"
                description="با Discovery، ابتدا HEAD شاخهٔ پیش‌فرض resolve می‌شود و سپس فایل Manifest از همان Commit خوانده خواهد شد."
              />
            </section>
          )}

          {approved ? (
            <section className="panel repository-manifest-detail">
              <div className="repository-table-heading">
                <div><span className="page-kicker">Approved Baseline</span><h2>آخرین نسخهٔ تأییدشده</h2></div>
                <StatusPill label="Human approved" tone="positive" />
              </div>
              <p>{approved.project?.name ?? approved.project?.key ?? "Project"}</p>
              <div className="component-detail-block">
                <small>Commit SHA</small>
                <code dir="ltr">{approved.commit_sha}</code>
              </div>
              <div className="component-detail-block">
                <small>Canonical Digest</small>
                <code dir="ltr">{approved.canonical_digest}</code>
              </div>
              <p className="repository-footnote">
                تأییدکننده: <bdi dir="ltr">{state?.approved_by ?? "نامشخص"}</bdi>
                {" · "}
                {state?.approved_at ? formatTimestamp(state.approved_at) : "زمان تأیید ثبت نشده"}
              </p>
            </section>
          ) : null}

          <section className="panel repository-manifest-detail">
            <div className="repository-table-heading">
              <div><span className="page-kicker">Immutable Observation History</span><h2>تاریخچهٔ Snapshotها</h2></div>
              <span className="subtle-tag">{manifest.history.length} رکورد اخیر</span>
            </div>
            {manifest.history.length === 0 ? (
              <EmptyState title="تاریخچه خالی است" description="پس از اولین Discovery، Commit و Blob SHA در این قسمت ثبت می‌شوند." />
            ) : (
              <div className="repository-list">
                {manifest.history.map((snapshot) => (
                  <article className="repository-row" key={snapshot.snapshot_id}>
                    <div className="repository-main">
                      <div className="repository-name">
                        <StatusPill
                          label={discoveryPresentation(snapshot.discovery_status).label}
                          tone={discoveryPresentation(snapshot.discovery_status).tone}
                        />
                        {snapshot.canonical_digest ? <code dir="ltr">{snapshot.canonical_digest.slice(0, 24)}…</code> : null}
                      </div>
                      <small>
                        <bdi dir="ltr">{snapshot.commit_sha}</bdi>
                        {" · "}
                        {formatTimestamp(snapshot.discovered_at)}
                      </small>
                    </div>
                    {snapshot.git_blob_sha ? <code dir="ltr">{snapshot.git_blob_sha.slice(0, 12)}…</code> : null}
                  </article>
                ))}
              </div>
            )}
          </section>
        </>
      )}
    </>
  );
}
