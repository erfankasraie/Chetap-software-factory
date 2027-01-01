import { demoReleases } from "@/lib/demo-data";
import { DataModeNotice, PanelHeading, StatusPill } from "@/components/ops-ui";

export const metadata = { title: "انتشارها" };

export default function ReleasesPage() {
  return (
    <>
      <div className="page-intro">
        <div><span className="page-kicker">Release Management</span><h1>مدیریت انتشارها</h1><p>نسخه‌ها باید immutable باشند و با manifest، digest و شواهد تست ثبت شوند.</p></div>
        <button className="button button-disabled" disabled>＋ انتشار جدید</button>
      </div>
      <DataModeNotice />
      <section className="release-kpis">
        <div className="panel mini-kpi"><span>انتشار واقعی</span><strong>۰</strong><small>هیچ محیطی متصل نیست</small></div>
        <div className="panel mini-kpi"><span>Rollback واقعی</span><strong>۰</strong><small>هنوز فعال نشده</small></div>
        <div className="panel mini-kpi"><span>آرتیفکت ثبت‌شده</span><strong>۰</strong><small>رجیستری راه‌اندازی نشده</small></div>
      </section>
      <section className="panel page-panel">
        <PanelHeading eyebrow="Release ledger" title="تاریخچه نسخه‌ها" action={<StatusPill label="نمونه نمایشی" tone="warning" />} />
        <div className="table-scroll"><table className="data-table">
          <thead><tr><th>نسخه</th><th>کامپوننت</th><th>Commit</th><th>محیط</th><th>زمان</th><th>وضعیت</th></tr></thead>
          <tbody>{demoReleases.map((release) => <tr key={release.version}><td><strong>{release.version}</strong></td><td><code>{release.component}</code></td><td><code>{release.commit}</code></td><td><span className="environment-label">{release.environment}</span></td><td>{release.date}</td><td><StatusPill label={release.status} tone={release.tone} /></td></tr>)}</tbody>
        </table></div>
      </section>
      <section className="panel release-guard-panel"><div className="guard-icon">⌑</div><div><strong>گیت انتشار هنوز قفل است</strong><p>تا زمان اتصال رجیستری، ثبت manifest، احراز هویت، preflight و approval هیچ عملیات انتشار یا rollback در دسترس نخواهد بود.</p></div></section>
    </>
  );
}
