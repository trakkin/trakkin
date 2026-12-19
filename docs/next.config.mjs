import { createMDX } from "fumadocs-mdx/next";

const withMDX = createMDX();

export default withMDX({
  agentRules: false,
  experimental: { agentUpgrade: false },
  images: { unoptimized: true },
  output: "export",
  trailingSlash: true,
});
