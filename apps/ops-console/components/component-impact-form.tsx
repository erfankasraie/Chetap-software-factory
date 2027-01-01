"use client";

import { useState, type FormEvent } from "react";
import { analyzeComponentImpactAction } from "@/app/actions";
import type { OpsComponentImpact, OpsDeclaredRepository } from "@/lib/ops-api";

export function ComponentImpactForm({
  repositories,
}: {
  repositories: OpsDeclaredRepository[];
}) {
  const [repository, setRepository] = useState(repositories[0]?.full_name ?? "");
  const [changedPaths, setChangedPaths] = useState("");
  const [plan, setPlan] = useState<OpsComponentImpact | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setPending(true);
    setError(null);
    setPlan(null);

    const data = new FormData();
    data.set("repository_full_name", repository);
    data.set("changed_paths", changedPaths);
    try {
      const result = await analyzeComponentImpactAction(data);
      if (result.ok) {
        setPlan(result.plan);
      } else {
        setError(result.message);
      }
    } catch {
      setError("تحلیل اثر تغییرات انجام نشد.");
    } finally {
      setPending(false);
    }
  }

  return (
    <section className="panel component-impact-panel">
      <div className="component-section-heading">
        <div>
          <span className="page-kicker">Change Impact Analysis</span>
          <h2>تحلیل اثر تغییرات</h2>
          <p>مسیر فایل‌های تغییر‌یافته را وارد کن تا componentهای مستقیم و وابسته مشخص شوند.</p>
        </div>
        <span className="subtle-tag">فقط تحلیل · بدون اجرای Job</span>
      </div>

      <form className="component-impact-form" onSubmit={submit}>
        <label>
          <span>مخزن</span>
          <select
            value={repository}
            onChange={(event) => setRepository(event.target.value)}
            required
            disabled={pending || repositories.length === 0}
          >
            {repositories.map((item) => (
              <option value={item.full_name} key={item.full_name}>
                {item.full_name}
              </option>
            ))}
          </select>
        </label>
        <label>
          <span>مسیر فایل‌ها · هر مسیر در یک خط</span>
          <textarea
            value={changedPaths}
            onChange={(event) => setChangedPaths(event.target.value)}
            placeholder={"app/api/v1/customer_orders.py\ncustomer-portal/app/page.tsx"}
            rows={5}
            spellCheck={false}
            dir="ltr"
            required
            disabled={pending}
          />
        </label>
        <div className="component-impact-actions">
          <span>حداکثر ۵۰۰ مسیر؛ مسیر ناشناخته باعث Full validation می‌شود.</span>
          <button type="submit" className="component-primary-button" disabled={pending || !repository || !changedPaths.trim()}>
            {pending ? "در حال تحلیل..." : "تحلیل وابستگی‌ها"}
          </button>
        </div>
      </form>

      {error ? <div className="component-error" role="alert">{error}</div> : null}

      {plan ? (
        <div className="component-impact-result" aria-live="polite">
          <div className="component-impact-result-heading">
            <div>
              <strong>{plan.requires_full_validation ? "اعتبارسنجی کامل لازم است" : "دامنه تغییرات مشخص شد"}</strong>
              <small>{plan.repository} · {plan.matched_components.length} تغییر مستقیم · {plan.affected_components.length} جزء در دامنه تست</small>
            </div>
            <span className={plan.requires_full_validation ? "component-profile full" : "component-profile quick"}>
              {plan.recommended_profile === "full" ? "Full validation" : "Quick validation"}
            </span>
          </div>

          {plan.unmatched_paths.length > 0 ? (
            <p className="component-impact-warning">این مسیرها به trigger مشخصی متصل نبودند؛ دامنهٔ بررسی به کل مخزن گسترش یافت: <bdi dir="ltr">{plan.unmatched_paths.join(", ")}</bdi></p>
          ) : null}
          {plan.conservative_fallback_paths.length > 0 ? (
            <p className="component-impact-warning">به دلیل وجود component سازگاری با پوشش گسترده، Full validation انتخاب شد.</p>
          ) : null}

          <div className="component-impact-list">
            {plan.affected_components.map((component) => (
              <article className="component-impact-row" key={component.key}>
                <div>
                  <strong>{component.name}</strong>
                  <small dir="ltr">{component.key} · {component.repository}</small>
                </div>
                <div className="component-impact-tags">
                  <span>{plan.matched_components.includes(component.key) ? "Source changed" : "Test impact"}</span>
                  <span>{component.recommended_profile}</span>
                  {component.manual ? <span className="manual-tag">Manual Gate</span> : null}
                  {component.manual_gates.map((gate) => <small className="component-manual-gate-detail" key={gate}>{gate}</small>)}
                </div>
              </article>
            ))}
          </div>

          {plan.required_components.length > 0 ? (
            <div className="component-impact-prerequisites">
              <strong>پیش‌نیازهای لازم برای build و test</strong>
              <div className="component-impact-list">
                {plan.required_components.map((component) => (
                  <article className="component-impact-row" key={component.key}>
                    <div>
                      <strong>{component.name}</strong>
                      <small dir="ltr">{component.key} · {component.repository}</small>
                    </div>
                    <div className="component-impact-tags">
                      <span>Prerequisite</span>
                      {component.manual ? <span className="manual-tag">Manual Gate</span> : null}
                    </div>
                  </article>
                ))}
              </div>
            </div>
          ) : null}

          <section className="component-impact-prerequisites">
            <strong>واحدهای انتشار انتخاب‌شده از تغییر مستقیم</strong>
            <p>اجزای وابسته ممکن است تست شوند، اما فقط تغییراتی که مسیر انتشارشان با فایل‌های تغییر‌یافته منطبق است وارد این فهرست می‌شوند.</p>
            {plan.release_units.length > 0 ? (
              <div className="component-impact-list">
                {plan.release_units.map((unit) => (
                  <article className="component-impact-row" key={unit.release_unit}>
                    <div>
                      <strong>{unit.release_unit}</strong>
                      <small dir="ltr">{unit.services.join(", ")} · artifact: {unit.artifact_key}</small>
                      <small dir="ltr">{unit.compose_files.join(" + ")}</small>
                      <small>اجزای تغییر‌یافته: {unit.changed_components.join(", ")}</small>
                    </div>
                    <div className="component-impact-tags">
                      {unit.compose_profiles.map((profile) => <span key={profile}>profile: {profile}</span>)}
                      <span>Rollback: {unit.rollback_mode}</span>
                    </div>
                  </article>
                ))}
              </div>
            ) : (
              <p>این تغییر به تست نیاز دارد، اما Release Unit اجرایی مستقیمی انتخاب نشده است.</p>
            )}
          </section>

          {plan.manual_gates.length > 0 ? (
            <p className="component-impact-manual">نیازمند پذیرش دستی سخت‌افزار: <bdi dir="ltr">{plan.manual_gates.join(", ")}</bdi>. این گیت در CI خودکار اجرا نمی‌شود.</p>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
