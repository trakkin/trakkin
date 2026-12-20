import { basePath, docsHome } from "@/lib/site";

export default function Home() {
  return <meta httpEquiv="refresh" content={`0;url=${basePath}${docsHome}/`} />;
}
