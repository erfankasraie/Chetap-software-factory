import type { Metadata } from "next";
import { redirect } from "next/navigation";
import { loginAction } from "@/app/actions";
import { getOpsUser } from "@/lib/ops-api";

export const dynamic = "force-dynamic";

export const metadata: Metadata = {
  title: "ورود به Chetap Ops",
  robots: { index: false, follow: false },
};

const errors: Record<string, string> = {
  invalid: "ایمیل و گذرواژه را بررسی کن.",
  credentials: "ایمیل یا گذرواژه نادرست است.",
  throttled: "تعداد تلاش‌های ورود بیش از حد مجاز است. پس از پایان بازه محدودسازی دوباره تلاش کن.",
  unavailable: "ارتباط با سرویس احراز هویت برقرار نشد. وضعیت API را بررسی کن.",
  session: "نشست قبلی اعتبار ندارد یا منقضی شده است؛ دوباره وارد شو.",
};

export default async function LoginPage({
  searchParams,
}: {
  searchParams: Promise<{ error?: string; loggedOut?: string }>;
}) {
  const user = await getOpsUser();
  if (user) redirect("/");

  const params = await searchParams;
  const errorMessage = params.error ? errors[params.error] : undefined;

  return (
    <main className="login-page">
      <section className="login-card">
        <div className="login-brand">
          <span className="brand-mark">C</span>
          <div><strong>chetap<span>ops</span></strong><small>OPERATIONS CONTROL PLANE</small></div>
        </div>
        <div className="login-heading">
          <span className="page-kicker">دسترسی اپراتور</span>
          <h1>ورود به کنسول عملیات</h1>
          <p>برای مشاهده وضعیت واقعی میزبان‌ها و عملیات، با حساب Chetap Ops وارد شو.</p>
        </div>
        {params.loggedOut ? <p className="login-success" role="status">از حساب خارج شدی.</p> : null}
        {errorMessage ? <p className="login-error" role="alert">{errorMessage}</p> : null}
        <form action={loginAction} className="login-form">
          <label htmlFor="email">ایمیل</label>
          <input id="email" name="email" type="email" autoComplete="username" required maxLength={254} placeholder="operator@example.com" dir="ltr" />
          <label htmlFor="password">گذرواژه</label>
          <input id="password" name="password" type="password" autoComplete="current-password" required maxLength={256} placeholder="گذرواژه حساب" />
          <button className="button login-submit" type="submit">ورود امن</button>
        </form>
        <p className="login-security-note">توکن نشست فقط در Cookie با ویژگی HttpOnly نگهداری می‌شود و در کد یا حافظه مرورگر در دسترس نیست.</p>
      </section>
    </main>
  );
}
