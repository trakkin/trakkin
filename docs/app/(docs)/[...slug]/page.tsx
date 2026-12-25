import { Card, Cards } from "fumadocs-ui/components/card";
import { DocsBody, DocsDescription, DocsPage, DocsTitle } from "fumadocs-ui/layouts/docs/page";
import defaultComponents, { createRelativeLink } from "fumadocs-ui/mdx";
import { notFound } from "next/navigation";
import { OpenAPIPage } from "@/components/api-page";
import { PageActions } from "@/components/page-actions";
import { basePath, tagline } from "@/lib/site";
import { apiGroups, getPageSource, source } from "@/lib/source";

type Props = PageProps<"/[...slug]">;

async function getPage({ params }: Props) {
  return source.getPage((await params).slug) ?? notFound();
}

export function generateStaticParams() {
  return source.generateParams();
}

export async function generateMetadata(props: Props) {
  const { data, slugs, type } = await getPage(props);
  const title = type === "guides" ? data.title : `${data.title} \u00b7 ${slugs[0]}`;
  return { title, description: data.description ?? tagline };
}

export default async function Page(props: Props) {
  const page = await getPage(props);
  const mdx = "load" in page.data ? await page.data.load() : undefined;
  const origin = mdx && getPageSource(page.path);
  const toc = page.type === "api" ? page.data.toc : mdx?.toc;

  return (
    <DocsPage toc={toc} full={page.data.full}>
      <div className="flex flex-wrap items-baseline gap-x-2">
        <DocsTitle>{page.data.title}</DocsTitle>
        {origin?.version && <span className="font-mono text-sm text-fd-muted-foreground">v{origin.version}</span>}
      </div>
      <DocsDescription className="mb-0">{page.data.description}</DocsDescription>
      <PageActions url={page.url} githubUrl={origin?.githubUrl} />
      <DocsBody>
        {page.type === "overview" && (
          <Cards>
            {apiGroups(page.url).map(({ title, url }) => (
              <Card key={url} title={title} href={url} />
            ))}
            <Card title="OpenAPI specification" href={`${basePath}/openapi/${page.slugs[0]}.json`} external />
          </Cards>
        )}
        {page.type === "api" && <OpenAPIPage {...page.data.getOpenAPIPageProps()} />}
        {mdx && <mdx.body components={{ ...defaultComponents, a: createRelativeLink(source, page) }} />}
      </DocsBody>
    </DocsPage>
  );
}
