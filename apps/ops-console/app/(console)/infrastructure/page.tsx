import { demoHosts } from "@/lib/demo-data";
import { DataModeNotice, Meter, PanelHeading, StatusPill } from "@/components/ops-ui";

export const metadata = { title: "زیرساخت" };

export default function InfrastructurePage() {
  return (
    <>
      <div className="page-intro">
        <div><span className="page-kicker">Infrastructure</span><h1>زیرساخت و میزبان‌ها</h1><p>سلامت واقعی فقط با heartbeat تازه و داده زمان‌دار Agent قابل تأیید است.</p></div>
        <button className="button button-disabled" disabled>＋ ثبت میزبان</button>
      </div>
      <DataModeNotice />
      <div className="infrastructure-warning"><span>!</span><div><strong>هیچ Host Agent ثبت نشده است</strong><p>میزبان‌های زیر نمونه هستند. برای مشاهده وضعیت واقعی باید Agent با هویت اختصاصی و اتصال خروجی امن ثبت شود.</p></div></div>
      <section className="host-card-grid">
        {demoHosts.map((host) => (
          <article className="panel host-card" key={host.id}>
            <div className="host-card-heading"><div className="host-identity"><span className="host-dot" /><div><strong>{host.name}</strong><small>{host.role}</small></div></div><StatusPill label={host.state} tone={host.tone} /></div>
            <div className="host-agent-line"><span>Host Agent</span><strong>{host.agent}</strong></div>
            <div className="host-meters"><Meter label="CPU" value={host.cpu} valueLabel={host.cpu + "٪"} /><Meter label="RAM" value={host.memory} valueLabel={host.memory + "٪"} /><Meter label="Disk" value={host.disk} valueLabel={host.disk + "٪"} /></div>
            <div className="host-card-footer"><span>heartbeat: نمایشی</span><span>منبع: داده ساختگی</span></div>
          </article>
        ))}
      </section>
      <section className="panel infrastructure-next">
        <PanelHeading eyebrow="راه‌اندازی Agent" title="مراحل اتصال میزبان" />
        <div className="setup-steps">
          <div><span>۱</span><strong>ثبت میزبان در پنل</strong><small>ساخت هویت و کلید enrolment یک‌بارمصرف</small></div>
          <div><span>۲</span><strong>نصب Agent</strong><small>اتصال خروجی با TLS و امضای درخواست‌ها</small></div>
          <div><span>۳</span><strong>تأیید heartbeat</strong><small>نمایش منابع با زمان آخرین دریافت و وضعیت stale</small></div>
        </div>
      </section>
    </>
  );
}
