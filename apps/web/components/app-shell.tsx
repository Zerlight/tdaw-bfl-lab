import { FlaskConical } from "lucide-react";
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
      <header className="sticky top-0 z-40 border-b bg-background/95 backdrop-blur-sm">
        <div className="mx-auto grid min-h-14 w-full max-w-[1600px] grid-cols-[1fr_auto] items-center gap-2 px-4 py-2 sm:flex sm:gap-3 sm:px-6 sm:py-0 lg:px-8">
          <Link
            className="flex w-fit items-center gap-2 rounded-lg outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
            href="/"
          >
            <span className="grid size-8 place-items-center rounded-lg bg-primary text-primary-foreground">
              <FlaskConical aria-hidden="true" className="size-4" />
            </span>
            <span className="flex min-w-0 flex-col leading-none">
              <span className="font-heading font-semibold text-sm">
                TDAW Lab
              </span>
              <span className="mt-1 hidden text-muted-foreground text-xs md:block">
                Experiment cockpit
              </span>
            </span>
          </Link>
          <nav
            aria-label="Primary"
            className="col-span-2 row-start-2 flex items-center gap-1 sm:col-auto sm:row-auto sm:ms-2"
          >
            <Button
              aria-current={active === "experiments" ? "page" : undefined}
              render={<Link href="/" />}
              size="sm"
              variant={active === "experiments" ? "default" : "ghost"}
            >
              Experiments
            </Button>
            <Button
              aria-current={active === "compare" ? "page" : undefined}
              render={<Link href="/compare" />}
              size="sm"
              variant={active === "compare" ? "default" : "ghost"}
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
