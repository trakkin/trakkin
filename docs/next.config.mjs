import { createMDX } from "fumadocs-mdx/next";
import { basePath } from "./lib/site.ts";

const withMDX = createMDX();

export default withMDX({
  agentRules: false,
  experimental: { agentUpgrade: false },
  basePath,
  images: { unoptimized: true },
  output: "export",
  trailingSlash: true,
});
