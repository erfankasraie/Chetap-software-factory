import Link from "next/link";
import { EmptyState, Meter, MetricCard, PanelHeading, StatusPill } from "@/components/ops-ui";
import {
  formatTimestamp,
  freshnessPresentation,
  getLoadAverage,
  getMemoryUsage,
  getOpsAuditEvents,
  getOpsHosts,
  getOpsSystem,
  type OpsAuditEvent,
  type OpsHost,
} from "@/lib/ops-api";

export const dynamic = "force-dynamic";

const numberFa = (value: number) => new Intl.NumberFormat("fa-IR").format(value);

function HostRow({ host }: { host: OpsHost }) {
  const freshness = freshnessPresentation(host.freshness);
  return (
    <div className="host-row">
      <div className="host-identity">
        <span className="host-dot" />
        <div><strong>{host.name}</strong><small>{host.hostname} · {host.platform}/{host.architecture}</small></div>
      </div>
      <StatusPill label={freshness.label} tone={freshness.tone} />
    </div>
  );
}

function auditTitle(event: OpsAuditEvent): string {
  switch (event.action) {
    case "auth.bootstrap": return "حساب Owner اولیه ساخته شد";
    case "auth.login": return "ورود موفق به کنسول";
    case "auth.logout": return "خروج از کنسول";
    case "agent.enrollment_token.create": return "توکن ثبت میزبان صادر شد";
    case "agent.enroll": return "Host Agent ثبت شد";
    case "runner.enrollment_token.create": return "توکن ثبت Runner صادر شد";
    case "runner.enroll": return "Runner ثبت شد";
    case "runner.revoke": return "هویت Runner لغو شد";
    case "job.claim": return "Runner یک Job را دریافت کرد";
    case "job.complete": return event.outcome === "succeeded" ? "اعتبارسنجی Job پایان یافت" : "تلاش Runner ناموفق یا لغو شد";
    case "job.lease.expired": return "Lease یک Job منقضی شد";
    case "github.repositories.sync": return event.outcome === "success" ? "موجودی مخازن GitHub همگام شد" : "همگام‌سازی مخازن GitHub ناموفق بود";
    case "component_catalog.sync": return "کاتالوگ اجزا و وابستگی‌ها همگام شد";
    default: return event.action;
  }
}

function auditDetail(event: OpsAuditEvent): string {
  const target = event.target_id
    ? event.action === "agent.enroll" ? event.target_id.slice(0, 8) : event.target_id
    : event.target_type;
  return `${event.actor_type} · ${event.target_type}: ${target}`;
}

function AuditRow({ event }: { event: OpsAuditEvent }) {
  const tone = event.outcome === "success" ? "positive" : "danger";
  return (
    <div className="activity-row">
      <span className={"activity-dot dot-" + tone} />
      <div><strong>{auditTitle(event)}</strong><small>{auditDetail(event)}</small></div>
      <time>{formatTimestamp(event.occurred_at)}</time>
    </div>
  );
}

export default async function OverviewPage() {
  const [system, hosts, auditEvents] = await Promise.all([
    getOpsSystem(),
    getOpsHosts(),
    getOpsAuditEvents(12),
  ]);
  const inventory = system?.inventory;
  const freshHosts = hosts?.filter((host) => host.freshness === "fresh").length ?? 0;
  const telemetryHost = hosts?.find((host) => getMemoryUsage(host) !== null);
  const memory = telemetryHost ? getMemoryUsage(telemetryHost) : null;
  const load = telemetryHost ? getLoadAverage(telemetryHost) : null;

  return (
    <>
      <div className="page-intro">
        <div><span className="page-kicker">مرکز فرماندهی</span><h1>نمای کلی عملیات</h1><p>وضعیت واقعی میزبان‌ها و اتصال‌های فعال Chetap Ops.</p></div>
        <span className="page-date">منبع داده · PostgreSQL</span>
      </div>

      {!system || !hosts ? (
        <div className="infrastructure-warning" role="alert">
          <span>!</span><div><strong>داده زنده در دسترس نیست</strong><p>API یا نشست احراز هویت پاسخ معتبر نداد. پس از بررسی سرویس‌ها صفحه را دوباره بارگذاری کن؛ داده نمونه جایگزین وضعیت واقعی نشده است.</p></div>
        </div>
      ) : (
        <section className="live-data-notice" role="status">
          <span className="live-indicator" />
          <div><strong>اتصال زنده برقرار است</strong><p>شاخص‌های موجود از API احراز‌شده و PostgreSQL خوانده شده‌اند. سلامت میزبان بر اساس زمان آخرین heartbeat تعیین می‌شود.</p></div>
          <span className="subtle-tag">داده واقعی</span>
        </section>
      )}

      <section className="metric-grid" aria-label="خلاصه شاخص‌ها">
        <MetricCard label="میزبان‌های ثبت‌شده" value={inventory ? numberFa(inventory.hosts) : "—"} detail="از موجودی PostgreSQL" icon="⌘" tone="orange" />
        <MetricCard label="Host Agent فعال" value={inventory ? numberFa(inventory.agents) : "—"} detail="Agent با وضعیت active" icon="◉" tone="green" />
        <MetricCard label="مخازن متصل" value={inventory ? numberFa(inventory.repositories) : "—"} detail={system?.integrations.github.configured ? "GitHub App پیکربندی شده؛ فهرست در صفحه مخازن" : "GitHub App نصب یا پیکربندی نشده"} icon="◈" tone="blue" />
        <MetricCard label="Jobهای ثبت‌شده" value={inventory ? numberFa(inventory.jobs) : "—"} detail="اجرای Job فعلاً غیرفعال است" icon="▣" tone="default" />
        <MetricCard label="Runner فعال" value={inventory ? numberFa(inventory.runners) : "—"} detail="هویت مستقل؛ اجرای فرمان همچنان غیرفعال" icon="⇥" tone="blue" />
      </section>

      <section className="overview-grid">
        <article className="panel resource-panel">
          <PanelHeading eyebrow="سلامت میزبان‌ها" title="تازگی Heartbeat" action={<StatusPill label={hosts ? "داده واقعی" : "در دسترس نیست"} tone={hosts ? "positive" : "warning"} />} />
          {hosts && hosts.length > 0 ? (
            <>
              <div className="resource-summary">
                <div className="resource-total"><strong>{numberFa(freshHosts)}</strong><span>از {numberFa(hosts.length)} میزبان با heartbeat تازه</span></div>
                <div className="resource-hint">تازه: کمتر از ۹۰ ثانیه · تأخیردار: کمتر از ۵ دقیقه · قدیمی: بیشتر از آن</div>
              </div>
              {memory && telemetryHost ? (
                <div className="resource-meters">
                  <Meter label={`مصرف حافظه · ${telemetryHost.name}`} value={memory.percent} valueLabel={numberFa(memory.percent) + "٪"} />
                  {load ? <div className="telemetry-inline"><span>Load average · ۱ / ۵ / ۱۵ دقیقه</span><strong dir="ltr">{load.map((value) => value.toFixed(2)).join(" / ")}</strong></div> : null}
                </div>
              ) : (
                <EmptyState title="Telemetry حافظه هنوز دریافت نشده" description="Agent باید حداقل یک heartbeat شامل اطلاعات حافظه ارسال کند." />
              )}
            </>
          ) : hosts ? (
            <EmptyState title="هنوز میزبانی ثبت نشده" description="پس از صدور enrollment token و ثبت Host Agent، وضعیت heartbeat اینجا نمایش داده می‌شود." />
          ) : (
            <EmptyState title="اتصال موجودی برقرار نیست" description="داده ساختگی نمایش داده نمی‌شود؛ وضعیت API و نشست را بررسی کن." />
          )}
          <Link className="text-link" href="/infrastructure">مشاهده همه میزبان‌ها ←</Link>
        </article>

        <article className="panel pipeline-panel">
          <PanelHeading eyebrow="چرخه تحویل" title="وضعیت قابلیت‌ها" />
          <div className="pipeline">
            <div className="pipeline-step done"><span>۱</span><div><strong>هویت و موجودی میزبان</strong><small>احراز هویت، Enrollment و Heartbeat فعال</small></div><StatusPill label="فعال" tone="positive" /></div>
            <div className="pipeline-connector" />
            <div className={system?.integrations.github.configured ? "pipeline-step done" : "pipeline-step"}><span>۲</span><div><strong>دریافت مخازن GitHub</strong><small>{system?.integrations.github.configured ? "اتصال Metadata-only آماده همگام‌سازی است" : "GitHub App هنوز نصب یا پیکربندی نشده است"}</small></div><StatusPill label={system?.integrations.github.configured ? "پیکربندی‌شده" : "غیرفعال"} tone={system?.integrations.github.configured ? "positive" : "warning"} /></div>
            <div className="pipeline-connector" />
            <div className="pipeline-step"><span>۳</span><div><strong>ساخت و Preview</strong><small>Runner و Cloudflare Access متصل نیستند</small></div><StatusPill label="غیرفعال" tone="warning" /></div>
            <div className="pipeline-connector" />
            <div className="pipeline-step"><span>۴</span><div><strong>انتشار کنترل‌شده</strong><small>پس از تکمیل گیت‌های امنیتی</small></div><StatusPill label="قفل" tone="muted" /></div>
          </div>
        </article>
      </section>

      <section className="lower-grid">
        <article className="panel">
          <PanelHeading eyebrow="یکپارچه‌سازی" title="محیط‌های Preview" action={<Link className="text-link" href="/previews">جزئیات ←</Link>} />
          <EmptyState title="PR و Preview هنوز فعال نیستند" description="اتصال فعلی فقط فهرست Metadata مخازن را می‌خواند. دریافت Pull Request، ساخت Preview و اجرای تست در milestone بعدی اضافه می‌شود." />
          <Link className="text-link" href="/repositories">مشاهده موجودی مخازن ←</Link>
        </article>
        <article className="panel">
          <PanelHeading eyebrow="نمای سلامت" title="میزبان‌های اخیر" action={<Link className="text-link" href="/infrastructure">جزئیات ←</Link>} />
          {hosts && hosts.length > 0 ? (
            <div className="host-list">{hosts.slice(0, 3).map((host) => <HostRow host={host} key={host.id} />)}</div>
          ) : (
            <EmptyState title={hosts ? "میزبانی ثبت نشده" : "داده در دسترس نیست"} description="بعد از اتصال Agent، فهرست میزبان‌ها با وضعیت واقعی نمایش داده می‌شود." />
          )}
        </article>
      </section>

      <section className="panel activity-panel">
        <PanelHeading eyebrow="ردپای عملیاتی" title="فعالیت‌های اخیر" action={<span className="subtle-tag">Audit · فقط‌خواندنی</span>} />
        {auditEvents === null ? (
          <EmptyState title="Audit در دسترس نیست" description="سرویس خواندن رویدادهای عملیاتی پاسخ معتبر نداد." />
        ) : auditEvents.length === 0 ? (
          <EmptyState title="هنوز رویدادی ثبت نشده" description="ورودها و عملیات مجاز بعدی به‌صورت زمان‌دار در این بخش ظاهر می‌شوند." />
        ) : (
          <div className="activity-list">{auditEvents.map((event) => <AuditRow event={event} key={event.id} />)}</div>
        )}
      </section>
    </>
  );
}
