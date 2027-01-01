import type { Metadata } from "next";
import type { ReactNode } from "react";
import "./globals.css";
import { OpsShell } from "@/components/ops-shell";

export const metadata: Metadata = {
  title: { default: "Chetap Ops", template: "%s | Chetap Ops" },
  description: "پنل یکپارچه عملیات، زیرساخت و انتشار چی‌تپ",
  robots: { index: false, follow: false },
};

export default function RootLayout({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <html lang="fa" dir="rtl">
      <body><OpsShell>{children}</OpsShell></body>
    </html>
  );
}
