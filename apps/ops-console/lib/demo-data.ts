export const demoMetrics = [
  { label: "میزبان‌ها", value: "۰۳", detail: "نمونه نمایشی · بدون اتصال", icon: "⌘", tone: "orange" as const },
  { label: "Runnerهای آماده", value: "۰۶", detail: "نمونه نمایشی · بدون اتصال", icon: "▣", tone: "blue" as const },
  { label: "محیط‌های Preview", value: "۰۲", detail: "نمونه نمایشی · بدون اتصال", icon: "◈", tone: "green" as const },
  { label: "انتشارهای ثبت‌شده", value: "۱۲", detail: "نمونه نمایشی · بدون اتصال", icon: "⇧", tone: "default" as const },
];

export const demoPreviews = [
  { id: "preview-demo-01", pr: "PR نمونه ۱۲", title: "بازطراحی داشبورد مشتری", branch: "feat/customer-dashboard", commit: "a1b2c3d", hostname: "pr-demo-12.preview.example.test", status: "در حال بررسی", tone: "info" as const, updated: "چند دقیقه پیش", components: ["customer-portal", "ops-api"] },
  { id: "preview-demo-02", pr: "PR نمونه ۱۸", title: "بهبود جریان اسکن QR", branch: "feat/qr-handoff", commit: "d4e5f6a", hostname: "pr-demo-18.preview.example.test", status: "منقضی‌شده", tone: "warning" as const, updated: "دیروز", components: ["kiosk-portal"] },
];

export const demoReleases = [
  { version: "release-demo-1.8", component: "customer-portal", commit: "7c8d9e0", environment: "Staging", date: "نمونه · ۱۴۰۵/۱۰/۱۰", status: "آماده بررسی", tone: "info" as const },
  { version: "release-demo-1.7", component: "ops-api", commit: "4a5b6c7", environment: "Production", date: "نمونه · ۱۴۰۵/۱۰/۰۸", status: "نسخه قبلی", tone: "muted" as const },
  { version: "release-demo-1.6", component: "kiosk-portal", commit: "1d2e3f4", environment: "Production", date: "نمونه · ۱۴۰۵/۱۰/۰۵", status: "بازگشت نمونه", tone: "warning" as const },
];

export const demoHosts = [
  { id: "host-demo-01", name: "host-demo-01", role: "Build & Test", cpu: 64, memory: 48, disk: 71, state: "نمونه سالم", tone: "positive" as const, agent: "متصلِ نمایشی" },
  { id: "host-demo-02", name: "host-demo-02", role: "Preview Runtime", cpu: 28, memory: 72, disk: 42, state: "نمونه نیازمند توجه", tone: "warning" as const, agent: "متصلِ نمایشی" },
  { id: "host-demo-03", name: "host-demo-03", role: "Production Services", cpu: 41, memory: 56, disk: 37, state: "نمونه سالم", tone: "positive" as const, agent: "متصلِ نمایشی" },
];

export const demoEvents = [
  { time: "۰۹:۴۲", title: "اجرای تست نمونه تکمیل شد", detail: "customer-portal · Quick profile", tone: "positive" as const },
  { time: "۰۹:۱۸", title: "محیط Preview نمونه ساخته شد", detail: "PR نمونه ۱۲ · SHA a1b2c3d", tone: "info" as const },
  { time: "۰۸:۵۵", title: "آرتیفکت نمونه ثبت شد", detail: "ops-api · digest sha256:…", tone: "muted" as const },
];
