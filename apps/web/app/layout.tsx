import type { Metadata } from "next";
import type { ReactNode } from "react";

import "./globals.css";
import { Inter, Geist_Mono } from "next/font/google";
import { TooltipProvider } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

const geistMono = Geist_Mono({ subsets: ["latin"], variable: "--font-mono" });

const interHeading = Inter({ subsets: ["latin"], variable: "--font-heading" });

const inter = Inter({ subsets: ["latin"], variable: "--font-sans" });

export const metadata: Metadata = {
  title: "TDAW-BFL Lab",
  description:
    "Temporal weighting and Byzantine-robust MNIST experiment console",
};

export default function RootLayout({
  children,
}: Readonly<{ children: ReactNode }>) {
  return (
    <html
      lang="en"
      className={cn(
        "font-sans",
        inter.variable,
        interHeading.variable,
        geistMono.variable,
      )}
    >
      <body>
        <TooltipProvider>{children}</TooltipProvider>
      </body>
    </html>
  );
}
