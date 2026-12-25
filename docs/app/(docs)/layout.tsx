import mark from "@trakkin/brand/main/mark.svg";
import { getLayoutTabs } from "fumadocs-ui/layouts/shared";
import Image from "next/image";
import { parse } from "semver";
import { GuideLayout } from "@/components/guide-layout";
import { SidebarPanel } from "@/components/sidebar-panel";
import { VersionSelector } from "@/components/version-selector";
import { docsHome, repository, siteName } from "@/lib/site";
import { source } from "@/lib/source";

export default function Layout({ children }: LayoutProps<"/">) {
  const tree = source.getPageTree();
  const tabs = getLayoutTabs(tree);
  const versions = tabs.filter((tab) => tab.$folder?.root === "version");
  const guides = tabs.filter((tab) => tab.$folder?.root !== "version");
  const latest = versions
    .map((version) => version.title)
    .find((title): title is string => typeof title === "string" && parse(title)?.prerelease.length === 0);

  const versionSelector = <VersionSelector versions={versions} latest={latest} />;
  const title = (
    <>
      <span className="flex size-8 items-center justify-center rounded-md border bg-(--surface-raised)">
        <Image src={mark} alt="" className="h-4 w-auto" />
      </span>
      {siteName}
    </>
  );

  return (
    <GuideLayout
      tree={tree}
      guides={guides}
      nav={{ title, url: docsHome, children: versionSelector }}
      githubUrl={repository}
    >
      <SidebarPanel>{versionSelector}</SidebarPanel>
      {children}
    </GuideLayout>
  );
}
