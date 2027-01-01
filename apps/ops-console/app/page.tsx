import Link from "next/link";
import { demoEvents, demoHosts, demoMetrics, demoPreviews } from "@/lib/demo-data";
import { DataModeNotice, Meter, MetricCard, PanelHeading, StatusPill } from "@/components/ops-ui";

export default function OverviewPage() {
  return (
    <>
      <div className="page-intro">
        <div><span className="page-kicker">مرکز فرماندهی</span><h1>نمای کلی عملیات</h1><p>وضعیت تحویل نرم‌افزار و زیرساخت را از یک نقطه ببین.</p></div>
        <span className="page-date">نسخه پایه · ۰۱ ژانویه ۲۰۲۷</span>
      </div>
      <DataModeNotice />
      <section className="metric-grid" aria-label="خلاصه شاخص‌ها">
        {demoMetrics.map((metric) => <MetricCard key={metric.label} {...metric} />)}
      </section>
      <section className="overview-grid">
        <article className="panel resource-panel">
          <PanelHeading eyebrow="ظرفیت میزبان‌ها" title="مصرف منابع" action={<span className="subtle-tag">نمونه داده</span>} />
          <div className="resource-summary"><div className="resource-total"><strong>۳</strong><span>میزبان در نمونه</span></div><div className="resource-hint">در نسخه متصل، مقادیر از Agentها و با زمان آخرین دریافت نمایش داده می‌شوند.</div></div>
          <div className="resource-meters"><Meter label="پردازنده" value={54} valueLabel="۵۴٪" /><Meter label="حافظه" value={59} valueLabel="۵۹٪" /><Meter label="فضای دیسک" value={50} valueLabel="۵۰٪" /></div>
          <Link className="text-link" href="/infrastructure">مشاهده زیرساخت ←</Link>
        </article>
        <article className="panel pipeline-panel">
          <PanelHeading eyebrow="چرخه تحویل" title="جریان کار" />
          <div className="pipeline">
            <div className="pipeline-step done"><span>۱</span><div><strong>دریافت تغییرات</strong><small>اتصال GitHub در انتظار راه‌اندازی</small></div><StatusPill label="بعداً" tone="muted" /></div>
            <div className="pipeline-connector" />
            <div className="pipeline-step"><span>۲</span><div><strong>ساخت و تست</strong><small>Runnerهای ایزوله در مرحله بعد</small></div><StatusPill label="غیرفعال" tone="warning" /></div>
            <div className="pipeline-connector" />
            <div className="pipeline-step"><span>۳</span><div><strong>Preview و بازبینی</strong><small>Cloudflare Access هنوز متصل نیست</small></div><StatusPill label="غیرفعال" tone="warning" /></div>
            <div className="pipeline-connector" />
            <div className="pipeline-step"><span>۴</span><div><strong>انتشار کنترل‌شده</strong><small>پس از تکمیل گیت‌های امنیتی</small></div><StatusPill label="قفل" tone="muted" /></div>
          </div>
        </article>
      </section>
      <section className="lower-grid">
        <article className="panel">
          <PanelHeading eyebrow="بازبینی رابط کاربری" title="محیط‌های Preview" action={<Link className="text-link" href="/previews">همه محیط‌ها ←</Link>} />
          <div className="preview-list">{demoPreviews.map((preview) => <div className="preview-row" key={preview.id}><div className="preview-symbol">◈</div><div className="preview-main"><strong>{preview.title}</strong><span>{preview.pr} · {preview.branch}</span></div><StatusPill label={preview.status} tone={preview.tone} /></div>)}</div>
        </article>
        <article className="panel">
          <PanelHeading eyebrow="نمای سلامت" title="میزبان‌ها" action={<Link className="text-link" href="/infrastructure">جزئیات ←</Link>} />
          <div className="host-list">{demoHosts.slice(0, 2).map((host) => <div className="host-row" key={host.id}><div className="host-identity"><span className="host-dot" /><div><strong>{host.name}</strong><small>{host.role}</small></div></div><StatusPill label={host.state} tone={host.tone} /></div>)}</div>
          <div className="host-note">همه مقادیر این بخش صرفاً برای نمایش چیدمان هستند.</div>
        </article>
      </section>
      <section className="panel activity-panel">
        <PanelHeading eyebrow="ردپای عملیاتی" title="فعالیت‌های اخیر" action={<span className="subtle-tag">رویداد نمونه</span>} />
        <div className="activity-list">{demoEvents.map((event) => <div className="activity-row" key={event.time}><span className={"activity-dot dot-" + event.tone} /><div><strong>{event.title}</strong><small>{event.detail}</small></div><time>{event.time}</time></div>)}</div>
      </section>
    </>
  );
}
