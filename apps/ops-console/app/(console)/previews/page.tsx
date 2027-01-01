import { demoPreviews } from "@/lib/demo-data";
import { DataModeNotice, PanelHeading, StatusPill } from "@/components/ops-ui";

export const metadata = { title: "پیش‌نمایش PR" };

export default function PreviewsPage() {
  return (
    <>
      <div className="page-intro">
        <div><span className="page-kicker">Preview & Review Center</span><h1>پیش‌نمایش Pull Requestها</h1><p>هر محیط باید به یک Commit SHA مشخص متصل و پشت Cloudflare Access محافظت شود.</p></div>
        <button className="button button-disabled" disabled title="اتصال GitHub هنوز راه‌اندازی نشده است">＋ ساخت محیط جدید</button>
      </div>
      <DataModeNotice />
      <div className="preview-summary-strip"><div><strong>۰</strong><span>محیط زنده واقعی</span></div><div><strong>۲</strong><span>نمونه نمایشی</span></div><div><strong>۰</strong><span>Access Policy متصل</span></div></div>
      <section className="panel page-panel">
        <PanelHeading eyebrow="محیط‌های نمونه" title="فهرست Previewها" action={<StatusPill label="داده غیرواقعی" tone="warning" />} />
        <div className="preview-cards">
          {demoPreviews.map((preview) => (
            <article className="preview-card" key={preview.id}>
              <div className="preview-card-top"><span className="preview-pr">{preview.pr}</span><StatusPill label={preview.status} tone={preview.tone} /></div>
              <h2>{preview.title}</h2><p className="preview-branch">{preview.branch}</p>
              <div className="preview-meta-grid"><div><small>Commit SHA</small><strong>{preview.commit}</strong></div><div><small>آخرین تغییر</small><strong>{preview.updated}</strong></div></div>
              <div className="preview-hostname"><small>دامنه نمونه، نه آدرس فعال</small><span>{preview.hostname}</span></div>
              <div className="preview-components">{preview.components.map((component) => <span key={component}>{component}</span>)}</div>
              <div className="preview-card-footer"><span>Cloudflare Access: متصل نیست</span><button className="text-button" disabled>باز کردن Preview</button></div>
            </article>
          ))}
        </div>
      </section>
      <section className="panel lifecycle-panel">
        <PanelHeading eyebrow="چرخه عمر" title="قواعد محیط Preview" />
        <div className="lifecycle-grid">
          <div><strong>Commit جدید</strong><p>ساخت مجدد محیط و باطل‌کردن تأیید SHA قبلی.</p></div>
          <div><strong>PR بسته یا ادغام شد</strong><p>حذف route، DNS، Access، کانتینرها، داده آزمایشی و توکن‌های موقت.</p></div>
          <div><strong>عدم فعالیت</strong><p>خواباندن محیط طبق سیاست زمان‌بندی و سهمیه منابع.</p></div>
        </div>
      </section>
    </>
  );
}
