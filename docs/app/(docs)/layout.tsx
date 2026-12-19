import mark from "@trakkin/brand/main/mark.svg";
import { DocsLayout } from "fumadocs-ui/layouts/docs";
import Image from "next/image";
import { repository, siteName } from "@/lib/site";
import { source } from "@/lib/source";

export default function Layout({ children }: LayoutProps<"/">) {
  const title = (
    <>
      <span className="flex size-8 items-center justify-center rounded-md border bg-(--surface-raised)">
        <Image src={mark} alt="" className="h-4 w-auto" />
      </span>
      {siteName}
    </>
  );

  return (
    <DocsLayout tree={source.getPageTree()} nav={{ title, url: "/" }} githubUrl={repository}>
      {children}
    </DocsLayout>
  );
}
