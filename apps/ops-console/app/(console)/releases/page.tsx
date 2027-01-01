import {
  approveReleaseOperationAction,
  reconcileReleaseStateAction,
  rejectReleaseOperationAction,
  requestReleaseOperationAction,
} from "@/app/actions";
import { EmptyState, StatusPill } from "@/components/ops-ui";
import {
  formatTimestamp,
  getOpsReleases,
  getOpsUser,
  type OpsReleaseOperation,
} from "@/lib/ops-api";

export const metadata = { title: "انتشارها" };
export const dynamic = "force-dynamic";

type PageProps = { searchParams: Promise<{ request?: string }> };

function requestMessage(value?: string): string | null {
  const messages: Record<string, string> = {
    requested: "درخواست انتشار یا بازگشت ثبت شد و منتظر تأیید فرد دوم است.",
    approved: "تصمیم تأیید ثبت شد؛ نتیجهٔ اجرای سرویس را در تاریخچه بررسی کن.",
    rejected: "درخواست انتشار رد شد.",
    reconciled: "وضعیت Release با Image در حال اجرای Docker هماهنگ شد.",
    unavailable: "ارتباط با Ops API یا Docker Broker برقرار نشد.",
    invalid: "اطلاعات ارسالی معتبر نیست.",
    forbidden: "نقش کاربری اجازه این عملیات را ندارد.",
    deployment_drift_detected: "Image در حال اجرا با Release Ledger متفاوت است؛ ابتدا Reconcile را اجرا کن.",
    release_state_unknown: "وضعیت فعلی نامعلوم است؛ Reconcile لازم است.",
    release_preflight_failed: "پیش‌بررسی سرویس یا وابستگی‌های آن موفق نبود.",
    rollback_unavailable: "برای این سرویس نسخهٔ قبلیِ قابل‌بازگشت ثبت نشده است.",
    release_operation_conflict: "برای این Release Unit یک عملیات فعال وجود دارد.",
    "approval-failed": "تأیید انجام نشد؛ ممکن است درخواست منقضی شده یا نقش کافی نباشد.",
    "rejection-failed": "رد درخواست انجام نشد.",
    "reconcile-failed": "همگام‌سازی وضعیت انجام نشد؛ سرویس و وابستگی‌هایش باید آماده باشند.",
    failed: "عملیات ثبت نشد.",
  };
  return value ? messages[value] ?? messages.failed : null;
}
function opStatus(status: string): { label: string; tone: "positive" | "warning" | "danger" | "muted" | "info" } {
  switch (status) {
    case "pending_approval": return { label: "منتظر تأیید", tone: "warning" };
    case "executing": return { label: "در حال اجرا", tone: "info" };
    case "succeeded": return { label: "موفق", tone: "positive" };
    case "failed": return { label: "ناموفق", tone: "danger" };
    case "unknown": return { label: "نامشخص؛ Reconcile لازم است", tone: "danger" };
    case "rejected": return { label: "ردشده", tone: "muted" };
    default: return { label: status, tone: "muted" };
  }
}
function operationTitle(operation: OpsReleaseOperation): string {
  return operation.operation === "rollback" ? "Rollback" : "Promote";
}
function shortId(value: string | null | undefined): string {
  return value ? value.slice(0, 19) + "…" : "ثبت نشده";
}

export default async function ReleasesPage({ searchParams }: PageProps) {
  const [user, data, query] = await Promise.all([getOpsUser(), getOpsReleases(), searchParams]);
  const requestNotice = requestMessage(query.request);
  const canRequest = Boolean(user?.roles.some((role) => ["owner", "admin", "operator"].includes(role)));
  const canReview = Boolean(user?.roles.some((role) => ["owner", "admin", "reviewer"].includes(role)));
  const operations = data?.operations ?? [];
  const artifacts = data?.artifacts ?? [];

  return (
    <>
      <div className="page-intro">
        <div>
          <span className="page-kicker">Component Release Control</span>
          <h1>مدیریت انتشارها</h1>
          <p>Promote و Rollback سرویس‌محور، بر اساس Image ID ثابت، پیش‌بررسی و تأیید مستقل انجام می‌شوند.</p>
        </div>
        <StatusPill
          label={data?.executor.available ? "Docker Broker متصل" : "Docker Broker در دسترس نیست"}
          tone={data?.executor.available ? "positive" : "warning"}
        />
      </div>

      {requestNotice ? <div className="release-feedback" role="status">{requestNotice}</div> : null}

      {!data ? (
        <section className="panel page-panel">
          <EmptyState title="Release API در دسترس نیست" description="وضعیت کاتالوگ، آرتیفکت‌ها و عملیات انتشار از Ops API دریافت نشد." />
        </section>
      ) : (
        <>
          <div className="release-kpis">
            <div className="panel mini-kpi"><span>Release Unitهای قابل بررسی</span><strong>{data.targets.length}</strong><small>از Component Catalog و وضعیت عملیاتی</small></div>
            <div className="panel mini-kpi"><span>آرتیفکت تأییدشده</span><strong>{artifacts.length}</strong><small>Imageهای محلی با Attestation معتبر</small></div>
            <div className="panel mini-kpi"><span>درخواست منتظر تأیید</span><strong>{operations.filter((op) => op.status === "pending_approval").length}</strong><small>تأیید توسط کاربر دوم</small></div>
          </div>

          {!data.executor.available ? (
            <section className="release-feedback">Broker هنوز در این میزبان نصب یا متصل نشده است. صفحهٔ کنترل فعال است، اما هیچ عملیات Docker انجام نمی‌شود.</section>
          ) : null}

          <section className="release-target-grid">
            {data.targets.map((target) => {
              const unitArtifacts = artifacts.filter((artifact) => artifact.release_unit === target.release_unit);
              const liveImage = target.observed_image_id ?? target.current_image_id;
              const drift = Boolean(target.observed_image_id && target.current_image_id
                && target.observed_image_id !== target.current_image_id);
              return (
                <article className="panel release-target-card" key={target.release_unit}>
                  <div className="release-target-heading">
                    <div><span className="page-kicker">{target.component_key}</span><h2>{target.release_unit}</h2><small>{target.services.join(", ")}</small></div>
                    <StatusPill
                      label={target.broker_target_ready ? "Preflight آماده" : "Preflight ناموفق"}
                      tone={target.broker_target_ready ? "positive" : "warning"}
                    />
                  </div>
                  <div className="release-id-grid">
                    <div><small>Image در حال اجرا</small><code title={liveImage ?? ""}>{shortId(liveImage)}</code></div>
                    <div><small>نسخهٔ قبلی</small><code title={target.previous_image_id ?? ""}>{shortId(target.previous_image_id)}</code></div>
                    <div><small>Health</small><strong>{target.observed_health ?? "نامشخص"}</strong></div>
                    <div><small>Compose service</small><strong>{target.services.join(", ")}</strong></div>
                  </div>
                  {drift ? <p className="release-warning">Image واقعی با Ledger تفاوت دارد. پیش از درخواست انتشار، وضعیت را Reconcile کن.</p> : null}
                  <div className="release-compose-files">
                    <small>Compose overlays کامل این سرویس</small>
                    <span>{target.compose_files.join(" · ")}</span>
                  </div>

                  {canRequest ? (
                    <div className="release-actions">
                      <form action={requestReleaseOperationAction}>
                        <input type="hidden" name="operation" value="promote" />
                        <input type="hidden" name="repository_full_name" value={target.repository_full_name} />
                        <input type="hidden" name="release_unit" value={target.release_unit} />
                        <label>آرتیفکت معتبر
                          <select name="artifact_id" required defaultValue="">
                            <option value="" disabled>انتخاب Image ثبت‌شده</option>
                            {unitArtifacts.map((artifact) => (
                              <option key={artifact.id} value={artifact.id}>{artifact.source_commit_sha.slice(0, 12)} · {artifact.image_id.slice(7, 19)}</option>
                            ))}
                          </select>
                        </label>
                        <button className="component-primary-button" type="submit" disabled={!data.executor.available || !target.broker_target_ready || unitArtifacts.length === 0}>درخواست Promote</button>
                      </form>
                      <form action={requestReleaseOperationAction}>
                        <input type="hidden" name="operation" value="rollback" />
                        <input type="hidden" name="repository_full_name" value={target.repository_full_name} />
                        <input type="hidden" name="release_unit" value={target.release_unit} />
                        <button className="job-action-button" type="submit" disabled={!data.executor.available || !target.broker_target_ready || !target.previous_image_id}>درخواست Rollback</button>
                      </form>
                      <form action={reconcileReleaseStateAction}>
                        <input type="hidden" name="release_unit" value={target.release_unit} />
                        <button className="job-action-button" type="submit" disabled={!data.executor.available || !target.broker_target_ready}>Reconcile وضعیت زنده</button>
                      </form>
                    </div>
                  ) : <p className="release-muted">نقش فعلی اجازه درخواست تغییر Production را ندارد.</p>}
                  {unitArtifacts.length ? (
                    <div className="release-artifact-list">
                      <strong>آخرین آرتیفکت‌ها</strong>
                      {unitArtifacts.slice(0, 3).map((artifact) => (
                        <div key={artifact.id}>
                          <code>{shortId(artifact.image_id)}</code>
                          <a href={artifact.validation_run_url} target="_blank" rel="noreferrer">شواهد Validation</a>
                          <small>{formatTimestamp(artifact.registered_at)}</small>
                        </div>
                      ))}
                    </div>
                  ) : <p className="release-muted">هنوز آرتیفکت با Attestation معتبر برای این واحد ثبت نشده است.</p>}
                </article>
              );
            })}
          </section>

          <section className="panel page-panel">
            <div className="release-section-heading"><div><span className="page-kicker">Approval queue</span><h2>درخواست‌ها و تأییدها</h2></div><span>{operations.length} رکورد</span></div>
            {operations.length === 0 ? (
              <EmptyState title="هنوز عملیاتی ثبت نشده" description="درخواست‌های Promote و Rollback بعد از انتخاب آرتیفکت یا نسخهٔ قبلی اینجا نمایش داده می‌شوند." />
            ) : (
              <div className="release-operation-list">
                {operations.map((operation) => {
                  const status = opStatus(operation.status);
                  const canApproveThis = canReview && operation.status === "pending_approval" && operation.requested_by !== user?.id;
                  return (
                    <article className="release-operation-row" key={operation.id}>
                      <div className="release-operation-main">
                        <div><strong>{operationTitle(operation)} · {operation.release_unit}</strong><StatusPill label={status.label} tone={status.tone} /></div>
                        <code>{shortId(operation.target_image_id)}</code>
                        <small>{formatTimestamp(operation.created_at)} · درخواست‌دهنده: {shortId(operation.requested_by)}</small>
                        {operation.result_summary ? <p>{operation.result_summary}</p> : null}
                        {operation.reason ? <small>دلیل: {operation.reason}</small> : null}
                      </div>
                      {canApproveThis ? (
                        <div className="release-review-actions">
                          <form action={approveReleaseOperationAction}>
                            <input type="hidden" name="operation_id" value={operation.id} />
                            <button className="component-primary-button" type="submit">تأیید و اجرا</button>
                          </form>
                          <form action={rejectReleaseOperationAction}>
                            <input type="hidden" name="operation_id" value={operation.id} />
                            <input name="reason" placeholder="دلیل رد درخواست" maxLength={500} required />
                            <button className="job-action-button" type="submit">رد درخواست</button>
                          </form>
                        </div>
                      ) : operation.status === "pending_approval" ? (
                        <small className="release-muted">تأییدکننده باید فردی غیر از درخواست‌دهنده باشد.</small>
                      ) : null}
                    </article>
                  );
                })}
              </div>
            )}
          </section>

          <section className="release-safety-note">
            <strong>محدودهٔ عملیات</strong>
            <p>Broker فقط سه Release Unit مشخص را می‌پذیرد و برای هر تغییر کل Compose overlayها را می‌خواند، ولی فقط همان یک سرویس را با <code>--no-deps</code> جایگزین می‌کند. این Image ID محلی است، نه OCI digest قابل انتقال. Migration دیتابیس، Volumeها و سرویس‌های تأییدنشده جزو Rollback نیستند.</p>
          </section>
        </>
      )}
    </>
  );
}
