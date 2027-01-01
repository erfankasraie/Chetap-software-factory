import { EmptyState, Meter, PanelHeading, StatusPill } from "@/components/ops-ui";
import {
  formatBytes,
  formatDuration,
  formatTimestamp,
  freshnessPresentation,
  getLoadAverage,
  getMemoryUsage,
  getOpsHosts,
  getOpsSystem,
} from "@/lib/ops-api";

export const metadata = { title: "زیرساخت" };
export const dynamic = "force-dynamic";

const numberFa = (value: number) => new Intl.NumberFormat("fa-IR").format(value);

export default async function InfrastructurePage() {
  const [hosts, system] = await Promise.all([getOpsHosts(), getOpsSystem()]);

  return (
    <>
      <div className="page-intro">
        <div><span className="page-kicker">Infrastructure</span><h1>زیرساخت و میزبان‌ها</h1><p>وضعیت هر میزبان از heartbeat امضاشده و Telemetry آخرین دریافت‌شده محاسبه می‌شود.</p></div>
        <span className="subtle-tag">فقط مشاهده · بدون عملیات میزبان</span>
      </div>

      {hosts === null || system === null ? (
        <div className="infrastructure-warning" role="alert">
          <span>!</span><div><strong>موجودی زنده قابل دریافت نیست</strong><p>API در دسترس نیست یا نشست اعتبار ندارد. این صفحه به‌جای نمایش میزبان‌های ساختگی، وضعیت اتصال را صریح نشان می‌دهد.</p></div>
        </div>
      ) : (
        <section className="live-data-notice" role="status">
          <span className="live-indicator" />
          <div><strong>موجودی واقعی از PostgreSQL</strong><p>{numberFa(system.inventory.hosts)} میزبان · {numberFa(system.inventory.agents)} Agent ثبت‌شده · داده‌ها فقط‌خواندنی هستند.</p></div>
          <span className="subtle-tag">Read-only</span>
        </section>
      )}

      {hosts === null ? (
        <section className="panel"><EmptyState title="اتصال برقرار نیست" description="وضعیت سرویس Ops API و نشست کاربر را بررسی کن." /></section>
      ) : hosts.length === 0 ? (
        <section className="panel"><EmptyState title="هنوز هیچ میزبانی ثبت نشده" description="از یک Owner، Admin یا Operator بخواه برای میزبان موردنظر enrollment token یک‌بارمصرف صادر کند؛ سپس Host Agent را روی همان میزبان نصب و ثبت کن." /></section>
      ) : (
        <section className="host-card-grid">
          {hosts.map((host) => {
            const freshness = freshnessPresentation(host.freshness);
            const memory = getMemoryUsage(host);
            const load = getLoadAverage(host);
            const uptime = host.last_heartbeat ? Number((host.last_heartbeat.metrics as Record<string, unknown>).uptime_seconds) : Number.NaN;
            const validUptime = Number.isFinite(uptime) && uptime >= 0;

            return (
              <article className="panel host-card" key={host.id}>
                <div className="host-card-heading">
                  <div className="host-identity"><span className="host-dot" /><div><strong>{host.name}</strong><small>{host.hostname}</small></div></div>
                  <StatusPill label={freshness.label} tone={freshness.tone} />
                </div>
                <div className="host-agent-line"><span>Host Agent</span><strong>{host.agent_count > 0 ? numberFa(host.agent_count) + " فعال" : "ثبت‌نشده"}</strong></div>
                <div className="host-detail-list">
                  <div><small>سیستم‌عامل</small><strong>{host.platform} · {host.architecture}</strong></div>
                  <div><small>وضعیت میزبان</small><strong>{host.status}</strong></div>
                  <div><small>آخرین heartbeat</small><strong>{formatTimestamp(host.last_heartbeat_at)}</strong></div>
                  <div><small>شماره توالی</small><strong>{host.last_heartbeat ? numberFa(host.last_heartbeat.sequence) : "—"}</strong></div>
                </div>
                <div className="host-meters">
                  {memory ? (
                    <Meter label={`حافظه · ${formatBytes(memory.used)} از ${formatBytes(memory.total)}`} value={memory.percent} valueLabel={numberFa(memory.percent) + "٪"} />
                  ) : (
                    <div className="telemetry-unavailable">Telemetry حافظه در heartbeat موجود نیست.</div>
                  )}
                </div>
                <div className="host-telemetry">
                  <div><small>Load average · ۱ / ۵ / ۱۵ دقیقه</small><strong dir="ltr">{load ? load.map((value) => value.toFixed(2)).join(" / ") : "—"}</strong></div>
                  <div><small>Uptime</small><strong>{validUptime ? formatDuration(uptime) : "—"}</strong></div>
                </div>
                <div className="host-card-footer"><span>منبع: Agent امضاشده</span><span>دریافت: {formatTimestamp(host.last_heartbeat?.received_at ?? null)}</span></div>
              </article>
            );
          })}
        </section>
      )}

      <section className="panel infrastructure-next">
        <PanelHeading eyebrow="حدود دسترسی" title="قابلیت‌های فعال و غیرفعال" />
        <div className="setup-steps">
          <div><span>✓</span><strong>هویت میزبان</strong><small>Enrollment یک‌بارمصرف و کلید Ed25519 محلی</small></div>
          <div><span>✓</span><strong>Heartbeat امضاشده</strong><small>رد درخواست تغییریافته و جلوگیری از Replay</small></div>
          <div><span>–</span><strong>عملیات مدیریتی</strong><small>Shell، Docker، Job و تغییر میزبان فعال نیستند</small></div>
        </div>
      </section>
    </>
  );
}
