import type { ReactNode } from "react";
import { redirect } from "next/navigation";
import { OpsShell } from "@/components/ops-shell";
import { getOpsUser } from "@/lib/ops-api";

export const dynamic = "force-dynamic";

export default async function ConsoleLayout({ children }: Readonly<{ children: ReactNode }>) {
  const user = await getOpsUser();
  if (!user) redirect("/login");

  return <OpsShell user={user}>{children}</OpsShell>;
}
