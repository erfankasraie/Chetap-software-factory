import { syncComponentCatalogAction } from "@/app/actions";
import { ComponentImpactForm } from "@/components/component-impact-form";
import { EmptyState, StatusPill } from "@/components/ops-ui";
import {
  formatTimestamp,
  getOpsComponentCatalog,
  getOpsGithubIntegration,
  getOpsRepositoryManifestCatalog,
  getOpsUser,
} from "@/lib/ops-api";

export const metadata = { title: "Component Catalog" };
export const dynamic = "force-dynamic";

type PageProps = {
  searchParams: Promise<{ sync?: string; count?: string }>;
};

const kindLabel = (kind: string) => {
  switch (kind) {
    case "service": return "سرویس";
    case "web_application": return "وب‌اپلیکیشن";
    case "embedded_frontend": return "رابط تعبیه‌شده";
    case "support_image": return "تصویر پشتیبان";
    case "support_service": return "سرویس پشتیبان";
    case "test_tool": return "ابزار تست";
    case "rust_library": return "کتابخانه Rust";
    case "legacy_compatibility": return "سازگاری Legacy";
    case "manual_acceptance": return "پذیرش سخت‌افزاری";
    default: return kind;
  }
};

const operationalLabel = (status: string, githubConfigured: boolean) => {
  if (status === "manual_hardware_gate") return { label: "Manual Gate", tone: "warning" as const };
  if (status === "migration_workspace") return { label: "در حال مهاجرت Rust", tone: "info" as const };
  if (status === "offline_test_tool") return { label: "ابزار آفلاین", tone: "muted" as const };
  if (status === "embedded_in_api_image") return { label: "داخل Image API", tone: "positive" as const };
  if (status === "image_target_not_declared_in_production_compose" || status === "supporting_image_deployment_unverified") {
    return { label: "نیازمند تأیید توپولوژی", tone: "warning" as const };
  }
  if (status === "migration_compatibility") return { label: "سازگاری موقت", tone: "warning" as const };
  return githubConfigured
    ? { label: "مخزن در کاتالوگ", tone: "positive" as const }
    : { label: "تعریف‌شده · GitHub متصل نیست", tone: "muted" as const };
};

export default async function ComponentsPage({ searchParams }: PageProps) {
  const [catalog, integration, user, query, repositoryManifestCatalog] = await Promise.all([
    getOpsComponentCatalog(),
    getOpsGithubIntegration(),
    getOpsUser(),
    searchParams,
    getOpsRepositoryManifestCatalog(),
  ]);
  const canSync = Boolean(user?.roles.some((role) => ["owner", "admin", "operator"].includes(role)));
  const declaredRepositories = catalog?.declared_repositories ?? [];
  const githubConfigured = integration?.configured === true;
  const catalogCurrent = Boolean(
    catalog?.catalog
      && catalog.catalog.manifest_version === catalog.source_manifest.version
      && catalog.catalog.manifest_sha256 === catalog.source_manifest.sha256,
  );
  const syncMessage = query.sync === "success"
    ? "کاتالوگ نسخه‌دار همگام شد؛ " + (query.count ?? "0") + " component ثبت شد."
    : query.sync === "forbidden"
      ? "نقش کاربری اجازه همگام‌سازی کاتالوگ را ندارد."
      : query.sync
        ? "همگام‌سازی کاتالوگ انجام نشد."
        : null;

  return (
    <>
      <div className="page-intro">
        <div>
          <span className="page-kicker">Component Catalog · CI Execution Plane</span>
          <h1>کاتالوگ اجزا و وابستگی‌ها</h1>
          <p>تعریف نسخه‌دار componentهای Chetap Print Server و Device Client؛ دامنه تست از Release Unitهای مستقیم جداست و هنوز هیچ Build یا Jobی اجرا نمی‌شود.</p>
        </div>
        {canSync ? (
          <form action={syncComponentCatalogAction}>
            <button type="submit" className="component-primary-button">همگام‌سازی کاتالوگ</button>
          </form>
        ) : (
          <span className="subtle-tag">فقط مشاهده</span>
        )}
      </div>

      {syncMessage ? <div className={query.sync === "success" ? "repository-notice success" : "repository-notice"} role="status">{syncMessage}</div> : null}

      {catalog?.catalog ? (
        <section className="component-catalog-summary">
          <article className="panel component-summary-card">
            <span className="page-kicker">نسخه Manifest</span>
            <strong>{catalog.catalog.manifest_version}</strong>
            <small>SHA-256 · <bdi dir="ltr">{catalog.catalog.manifest_sha256.slice(0, 16)}…</bdi></small>
            <StatusPill label={catalogCurrent ? "همگام با Manifest" : "نیازمند همگام‌سازی"} tone={catalogCurrent ? "positive" : "warning"} />
          </article>
          <article className="panel component-summary-card">
            <span className="page-kicker">مخازن تعریف‌شده</span>
            <strong>{new Intl.NumberFormat("fa-IR").format(catalog.catalog.repository_count)}</strong>
            <small>منبع: Manifest داخل Git</small>
          </article>
          <article className="panel component-summary-card">
            <span className="page-kicker">Componentهای فعال</span>
            <strong>{new Intl.NumberFormat("fa-IR").format(catalog.catalog.component_count)}</strong>
            <small>آخرین Sync · {formatTimestamp(catalog.catalog.synced_at)}</small>
          </article>
        </section>
      ) : (
        <section className="component-not-synced">
          <div>
            <strong>Manifest هنوز در PostgreSQL همگام نشده است.</strong>
            <p>تعریف نسخه‌دار از قبل در مخزن موجود است؛ همگام‌سازی فقط metadata و روابط وابستگی را ثبت می‌کند و هیچ Jobی ایجاد نمی‌کند.</p>
          </div>
          {canSync ? <span className="subtle-tag">نیازمند Sync اولیه</span> : null}
        </section>
      )}

      {catalog === null ? (
        <section className="panel"><EmptyState title="کاتالوگ در دسترس نیست" description="API یا نشست احراز هویت پاسخ معتبر نداد. وضعیت اتصال را بررسی کن." /></section>
      ) : catalog.components.length === 0 ? (
        <section className="panel"><EmptyState title="Componentی در دیتابیس ثبت نشده" description="برای بارگذاری Manifest نسخه‌دار، همگام‌سازی کاتالوگ را اجرا کن." /></section>
      ) : (
        <>
          <section className="component-grid">
            {catalog.components.map((component) => {
              const status = operationalLabel(component.operational_status, githubConfigured);
              const hasQuick = component.profiles.includes("quick");
              const hasFull = component.profiles.includes("full");
              return (
                <article className="panel component-card" key={component.id}>
                  <div className="component-card-heading">
                    <div>
                      <span className="page-kicker">{component.repository}</span>
                      <h2>{component.name}</h2>
                    </div>
                    <StatusPill label={status.label} tone={status.tone} />
                  </div>
                  <p className="component-description">{component.description}</p>
                  <div className="component-key-row">
                    <code>{component.key}</code>
                    <span>{kindLabel(component.kind)}</span>
                  </div>
                  <div className="component-meta-grid">
                    <div><small>مسیر ریشه</small><strong dir="ltr">{component.root_path}</strong></div>
                    <div><small>شاخه پایه</small><strong dir="ltr">{component.default_branch}</strong></div>
                    <div><small>Quick profile</small><strong>{hasQuick ? "فعال" : "ندارد"}</strong></div>
                    <div><small>Full profile</small><strong>{hasFull ? "فعال" : "ندارد"}</strong></div>
                  </div>
                  {component.delivery ? (
                    <div className="component-detail-block">
                      <small>واحد انتشار</small>
                      <div className="component-chip-list">
                        <code>{component.delivery.release_unit}</code>
                        <code>{component.delivery.services.join(", ")}</code>
                        <code>{component.delivery.artifact_key}</code>
                      </div>
                    </div>
                  ) : (
                    <div className="component-detail-block">
                      <small>انتشار Production</small>
                      <span>این جزء Runtime Release مستقل ندارد.</span>
                    </div>
                  )}
                  {component.dependencies.length > 0 ? (
                    <div className="component-detail-block">
                      <small>وابستگی‌ها</small>
                      <div className="component-chip-list">{component.dependencies.map((dependency) => <code key={dependency}>{dependency}</code>)}</div>
                    </div>
                  ) : null}
                  <div className="component-detail-block">
                    <small>مسیرهای محرک · {component.trigger_paths.length}</small>
                    <div className="component-chip-list">
                      {component.trigger_paths.slice(0, 4).map((path) => <code key={path}>{path}</code>)}
                      {component.trigger_paths.length > 4 ? <span>+{component.trigger_paths.length - 4}</span> : null}
                    </div>
                  </div>
                  {component.manual_gates.length > 0 ? (
                    <div className="component-manual-gates">
                      <strong>گیت پذیرش دستی</strong>
                      {component.manual_gates.map((gate) => <small key={gate}>{gate}</small>)}
                    </div>
                  ) : null}
                  <div className="component-card-footer">
                    <span>{component.repository_available ? "دسترسی GitHub تأییدشده" : integration === null ? "وضعیت GitHub نامشخص" : githubConfigured ? "خارج از Installation فعلی" : "نصب GitHub هنوز بررسی نشده"}</span>
                    <span>{component.manifest_version}</span>
                  </div>
                </article>
              );
            })}
          </section>
        </>
      )}

      {catalogCurrent && declaredRepositories.length > 0 ? (
        <ComponentImpactForm repositories={declaredRepositories} />
      ) : declaredRepositories.length > 0 ? (
        <section className="component-not-synced">
          <div>
            <strong>تحلیل اثر تغییرات تا همگام‌سازی نسخهٔ جاری غیرفعال است.</strong>
            <p>نسخهٔ موجود در PostgreSQL با Manifest فعلی این شاخه یکسان نیست؛ ابتدا همگام‌سازی را اجرا کن.</p>
          </div>
          <span className="subtle-tag">Impact قفل است</span>
        </section>
      ) : null}

      <section className="component-safety-note">
        <span className="component-safety-mark">i</span>
        <div>
          <strong>مرز اجرای فعلی</strong>
          <p>این کاتالوگ تعریف، وابستگی، دامنه تست و Release Unit را ثبت/محاسبه می‌کند. اجرای محلی، Preview و انتشار واقعی هنوز غیرفعال‌اند. Component سخت‌افزاری فقط Manual Gate است.</p>
        </div>
      </section>


      <section className="repository-manifest-catalog" id="repository-manifests">
        <div className="repository-table-heading">
          <div>
            <span className="page-kicker">Repository-owned Component Catalog</span>
            <h2>اجزای تعریف‌شده در Manifest مخازن</h2>
            <p>این کاتالوگ مستقل از کاتالوگ Release اجزای Chetap Print است و فقط Snapshotهای تأییدشده را نمایش می‌دهد.</p>
          </div>
          <span className="subtle-tag">Approved Manifests only</span>
        </div>
        {repositoryManifestCatalog === null ? (
          <section className="panel">
            <EmptyState
              title="کاتالوگ Manifest مخازن در دسترس نیست"
              description="وضعیت GitHub App، API یا مهاجرت پایگاه داده را بررسی کن."
            />
          </section>
        ) : (
          <>
            <section className="component-catalog-summary">
              <article className="panel component-summary-card">
                <span className="page-kicker">مخازن تأییدشده</span>
                <strong>{new Intl.NumberFormat("fa-IR").format(repositoryManifestCatalog.repository_count)}</strong>
                <small>دارای Snapshot تأییدشده</small>
              </article>
              <article className="panel component-summary-card">
                <span className="page-kicker">اجزای ثبت‌شده</span>
                <strong>{new Intl.NumberFormat("fa-IR").format(repositoryManifestCatalog.component_count)}</strong>
                <small>Versioned by snapshot</small>
              </article>
            </section>
            {repositoryManifestCatalog.components.length === 0 ? (
              <section className="panel">
                <EmptyState
                  title="هنوز Manifest تأییدشده‌ای در کاتالوگ نیست"
                  description="از صفحهٔ مخزن، Manifest را Discover کن و پس از بررسی، توسط Owner/Admin تأییدش کن."
                />
              </section>
            ) : (
              <section className="component-grid">
                {repositoryManifestCatalog.components.map((component) => {
                  const current = component.is_current;
                  const catalogLabel = !component.repository_available
                    ? "مخزن خارج از Installation"
                    : current === true
                      ? "همگام با آخرین Manifest"
                      : current === false
                        ? "نسخهٔ تأییدشدهٔ قبلی"
                        : "تازگی نامشخص";
                  const catalogTone = !component.repository_available
                    ? "danger" as const
                    : current === true
                      ? "positive" as const
                      : current === false
                        ? "warning" as const
                        : "muted" as const;
                  return (
                    <article className="panel component-card" key={component.snapshot_id + ":" + component.component_key}>
                      <div className="component-card-heading">
                        <div>
                          <span className="page-kicker">{component.repository}</span>
                          <h2>{component.name}</h2>
                        </div>
                        <StatusPill label={catalogLabel} tone={catalogTone} />
                      </div>
                      <div className="component-key-row">
                        <code>{component.component_key}</code>
                        <span>{kindLabel(component.type)}</span>
                      </div>
                      <div className="component-meta-grid">
                        <div><small>Root</small><strong dir="ltr">{component.root}</strong></div>
                        <div><small>Default branch</small><strong dir="ltr">{component.default_branch}</strong></div>
                      </div>
                      {component.depends_on.length > 0 ? (
                        <div className="component-detail-block">
                          <small>وابستگی‌ها</small>
                          <div className="component-chip-list">
                            {component.depends_on.map((dependency) => <code key={dependency}>{dependency}</code>)}
                          </div>
                        </div>
                      ) : null}
                      {component.triggers.length > 0 ? (
                        <div className="component-detail-block">
                          <small>مسیرهای محرک · {component.triggers.length}</small>
                          <div className="component-chip-list">
                            {component.triggers.slice(0, 4).map((trigger) => <code key={trigger}>{trigger}</code>)}
                            {component.triggers.length > 4 ? <span>+{component.triggers.length - 4}</span> : null}
                          </div>
                        </div>
                      ) : null}
                      {component.contracts ? (
                        <div className="component-detail-block">
                          <small>Software Contracts</small>
                          <span>
                            ارائه‌شده: {Array.isArray(component.contracts.provides) ? component.contracts.provides.length : 0}
                            {" · "}
                            مصرف‌شده: {Array.isArray(component.contracts.consumes) ? component.contracts.consumes.length : 0}
                          </span>
                        </div>
                      ) : null}
                      <div className="component-detail-block">
                        <small>Snapshot Commit</small>
                        <code dir="ltr">{component.commit_sha.slice(0, 16)}…</code>
                        <small>Canonical Digest</small>
                        <code dir="ltr">{component.canonical_digest.slice(0, 24)}…</code>
                      </div>
                      <div className="component-card-footer">
                        <span>تأیید: {formatTimestamp(component.approved_at)}</span>
                        <span>{component.approval_state}</span>
                      </div>
                    </article>
                  );
                })}
              </section>
            )}
          </>
        )}
        <section className="component-safety-note">
          <span className="component-safety-mark">i</span>
          <div>
            <strong>مرز Catalog</strong>
            <p>این فهرست فقط Metadata تأییدشدهٔ Repositoryهاست. وجود Component در این Catalog به‌معنای فعال بودن Tool، اجرای Build/Test یا مجوز Release نیست.</p>
          </div>
        </section>
      </section>
    </>
  );
}
