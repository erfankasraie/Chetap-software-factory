"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import type { ReactNode } from "react";
import { logoutAction } from "@/app/actions";

const navigation = [
  { href: "/", label: "نمای کلی", icon: "◫" },
  { href: "/repositories", label: "مخازن", icon: "⌁" },
  { href: "/components", label: "اجزا و وابستگی‌ها", icon: "⊞" },
  { href: "/jobs", label: "درخواست‌های اعتبارسنجی", icon: "⇥" },
  { href: "/runners", label: "Runnerها", icon: "⌁" },
  { href: "/previews", label: "پیش‌نمایش PR", icon: "◈" },
  { href: "/releases", label: "انتشارها", icon: "⇧" },
  { href: "/infrastructure", label: "زیرساخت", icon: "⌘" },
];

type ShellUser = {
  email: string;
  display_name: string;
  roles: string[];
};

export function OpsShell({ children, user }: { children: ReactNode; user: ShellUser }) {
  const pathname = usePathname();
  const active = navigation.find((item) =>
    item.href === pathname || (item.href !== "/" && pathname.startsWith(item.href + "/")),
  ) ?? navigation[0];
  const initial = user.display_name.trim().slice(0, 1) || "C";

  return (
    <div className="app-frame">
      <aside className="sidebar">
        <Link className="brand" href="/" aria-label="Chetap Ops، صفحه اصلی">
          <span className="brand-mark">C</span>
          <span className="brand-copy">
            <strong>chetap<span>ops</span></strong>
            <small>OPERATIONS CONTROL PLANE</small>
          </span>
        </Link>
        <div className="workspace-label">فضای کاری</div>
        <nav className="sidebar-nav" aria-label="منوی اصلی">
          {navigation.map((item) => {
            const selected = item.href === pathname || (item.href !== "/" && pathname.startsWith(item.href + "/"));
            return (
              <Link className={selected ? "nav-item active" : "nav-item"} href={item.href} key={item.href} aria-current={selected ? "page" : undefined}>
                <span className="nav-icon" aria-hidden="true">{item.icon}</span>
                <span>{item.label}</span>
                {selected && <span className="nav-active-dot" />}
              </Link>
            );
          })}
        </nav>
        <div className="sidebar-spacer" />
        <div className="sidebar-connection">
          <span className="connection-icon">✓</span>
          <div><strong>API متصل</strong><small>نشست معتبر · PostgreSQL</small></div>
        </div>
        <div className="sidebar-footer"><span>CHETAP OPS</span><span>نسخه پایه ۰.۱</span></div>
      </aside>
      <main className="main-area">
        <header className="topbar">
          <div className="topbar-heading"><span className="topbar-kicker">کنسول عملیات</span><strong>{active.label}</strong></div>
          <div className="topbar-actions">
            <span className="environment-chip"><i /> نشست معتبر</span>
            <div className="user-summary"><strong>{user.display_name}</strong><small>{user.email}</small></div>
            <span className="avatar" aria-hidden="true">{initial}</span>
            <form action={logoutAction}><button className="logout-button" type="submit">خروج</button></form>
          </div>
        </header>
        <div className="page-content">{children}</div>
        <footer className="page-footer"><span>Chetap Ops</span><span>Authenticated Control Plane</span></footer>
      </main>
      <nav className="mobile-nav" aria-label="منوی موبایل">
        {navigation.map((item) => {
          const selected = item.href === pathname || (item.href !== "/" && pathname.startsWith(item.href + "/"));
          return (
            <Link className={selected ? "mobile-nav-item active" : "mobile-nav-item"} href={item.href} key={item.href}>
              <span aria-hidden="true">{item.icon}</span><small>{item.label}</small>
            </Link>
          );
        })}
      </nav>
    </div>
  );
}
