import type { NextConfig } from "next";

function controlApiBase(): string {
  const configured = process.env.TDAW_API_BASE ?? "http://127.0.0.1:8787";
  const url = new URL(configured);
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    throw new Error("TDAW_API_BASE must use http or https");
  }
  return url.toString().replace(/\/$/, "");
}

const nextConfig: NextConfig = {
  reactStrictMode: true,
  output: "standalone",
  async rewrites() {
    return [
      {
        source: "/tdaw-data/health",
        destination: `${controlApiBase()}/healthz`,
      },
      {
        source: "/tdaw-data/deployment-readiness",
        destination: `${controlApiBase()}/api/v1/deployment-readiness`,
      },
      {
        source: "/tdaw-data/experiments/:path*",
        destination: `${controlApiBase()}/api/v1/experiments/:path*`,
      },
    ];
  },
};

export default nextConfig;
