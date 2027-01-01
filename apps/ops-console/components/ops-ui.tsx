import type { ReactNode } from "react";

type Tone = "positive" | "warning" | "danger" | "muted" | "info";

export function DataModeNotice() {
  return (
    <section className="data-mode-notice" role="note">
      <span className="notice-mark">i</span>
      <div>
        <strong>نسخه پایه — داده زنده هنوز متصل نیست</strong>
        <p>اعداد، میزبان‌ها، اجراها و محیط‌های این پنل نمایشی‌اند. هنوز هیچ PR، Runner، سرور یا حساب Cloudflare به این نسخه وصل نشده است.</p>
      </div>
    </section>
  );
}

export function StatusPill({ label, tone = "muted" }: { label: string; tone?: Tone }) {
  return <span className={"status-pill tone-" + tone}><i />{label}</span>;
}

export function MetricCard({ label, value, detail, icon, tone = "default" }: {
  label: string;
  value: string;
  detail: string;
  icon: string;
  tone?: "default" | "orange" | "blue" | "green";
}) {
  return (
    <article className={"metric-card metric-" + tone}>
      <div className="metric-card-top"><span>{label}</span><span className="metric-icon" aria-hidden="true">{icon}</span></div>
      <strong className="metric-value">{value}</strong>
      <span className="metric-detail">{detail}</span>
    </article>
  );
}

export function PanelHeading({ eyebrow, title, action }: { eyebrow?: string; title: string; action?: ReactNode }) {
  return (
    <div className="panel-heading">
      <div>{eyebrow && <span className="panel-eyebrow">{eyebrow}</span>}<h2>{title}</h2></div>
      {action}
    </div>
  );
}

export function Meter({ label, value, valueLabel }: { label: string; value: number; valueLabel: string }) {
  return (
    <div className="meter-row">
      <div className="meter-label"><span>{label}</span><strong>{valueLabel}</strong></div>
      <div className="meter-track" role="img" aria-label={label + ": " + valueLabel}>
        <span style={{ width: Math.max(0, Math.min(100, value)) + "%" }} />
      </div>
    </div>
  );
}

export function EmptyState({ title, description }: { title: string; description: string }) {
  return <div className="empty-state"><span className="empty-state-icon">⌁</span><strong>{title}</strong><p>{description}</p></div>;
}
