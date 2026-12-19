import { DocsBody, DocsDescription, DocsPage, DocsTitle } from "fumadocs-ui/layouts/docs/page";
import defaultComponents, { createRelativeLink } from "fumadocs-ui/mdx";
import { notFound } from "next/navigation";
import { PageActions } from "@/components/page-actions";
import { siteName } from "@/lib/site";
import { source } from "@/lib/source";

type Props = PageProps<"/[[...slug]]">;

async function getPage({ params }: Props) {
  return source.getPage((await params).slug) ?? notFound();
}

export function generateStaticParams() {
  return source.generateParams();
}

export async function generateMetadata(props: Props) {
  const { data } = await getPage(props);
  return { title: `${data.title} \u00b7 ${siteName}`, description: data.description };
}

export default async function Page(props: Props) {
  const page = await getPage(props);
  const { body: Content, toc } = await page.data.load();

  return (
    <DocsPage toc={toc} full={page.data.full}>
      <DocsTitle>{page.data.title}</DocsTitle>
      <DocsDescription className="mb-0">{page.data.description}</DocsDescription>
      <PageActions url={page.url} path={page.path} />
      <DocsBody>
        <Content components={{ ...defaultComponents, a: createRelativeLink(source, page) }} />
      </DocsBody>
    </DocsPage>
  );
}
