import Link from "next/link";
import { EmptyState, Meter, MetricCard, PanelHeading, StatusPill } from "@/components/ops-ui";
import {
  formatTimestamp,
  freshnessPresentation,
  getLoadAverage,
  getMemoryUsage,
  getOpsHosts,
  getOpsSystem,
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

export default async function OverviewPage() {
  const [system, hosts] = await Promise.all([getOpsSystem(), getOpsHosts()]);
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
        <MetricCard label="مخازن متصل" value={inventory ? numberFa(inventory.repositories) : "—"} detail="GitHub هنوز متصل نیست" icon="◈" tone="blue" />
        <MetricCard label="Jobهای ثبت‌شده" value={inventory ? numberFa(inventory.jobs) : "—"} detail="اجرای Job فعلاً غیرفعال است" icon="▣" tone="default" />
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
            <div className="pipeline-step"><span>۲</span><div><strong>دریافت مخازن GitHub</strong><small>GitHub App هنوز نصب نشده است</small></div><StatusPill label="غیرفعال" tone="warning" /></div>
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
          <EmptyState title="GitHub هنوز متصل نشده" description="تا قبل از راه‌اندازی اتصال فقط‌خواندنی GitHub، هیچ Pull Request یا Preview واقعی در این بخش وجود ندارد." />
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
        <PanelHeading eyebrow="ردپای عملیاتی" title="فعالیت‌های اخیر" action={<span className="subtle-tag">در انتظار Audit API</span>} />
        <EmptyState title="رویداد زنده‌ای برای نمایش وجود ندارد" description="رویدادهای Audit در پایگاه داده ثبت می‌شوند؛ endpoint خواندن و فیلترکردن آن‌ها در مرحله بعد اضافه می‌شود." />
      </section>
    </>
  );
}
