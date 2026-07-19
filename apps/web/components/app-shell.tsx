import Link from "next/link";
import type { ReactNode } from "react";

import { ApiHealth } from "@/components/shared/api-health";
import { Button } from "@/components/ui/button";

export function AppShell({
  active,
  children,
}: {
  active: "experiments" | "compare";
  children: ReactNode;
}) {
  return (
    <div className="min-h-screen">
      <header className="border-b">
        <div className="mx-auto grid min-h-14 w-full max-w-[1600px] grid-cols-[1fr_auto] items-center gap-2 px-4 py-2 sm:flex sm:gap-3 sm:px-6 sm:py-0 lg:px-8">
          <Button render={<Link href="/" />} size="sm" variant="ghost">
            TDAW Lab
          </Button>
          <nav
            aria-label="Primary"
            className="col-span-2 row-start-2 flex items-center gap-1 sm:col-auto sm:row-auto"
          >
            <Button
              aria-current={active === "experiments" ? "page" : undefined}
              render={<Link href="/" />}
              size="sm"
              variant={active === "experiments" ? "secondary" : "ghost"}
            >
              Experiments
            </Button>
            <Button
              aria-current={active === "compare" ? "page" : undefined}
              render={<Link href="/compare" />}
              size="sm"
              variant={active === "compare" ? "secondary" : "ghost"}
            >
              Compare
            </Button>
          </nav>
          <div className="col-start-2 row-start-1 sm:ms-auto">
            <ApiHealth />
          </div>
        </div>
      </header>
      <main className="mx-auto flex w-full max-w-[1600px] flex-col gap-5 px-4 py-6 sm:px-6 lg:px-8">
        {children}
      </main>
    </div>
  );
}
