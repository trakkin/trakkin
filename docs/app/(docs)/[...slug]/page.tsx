import { Card, Cards } from "fumadocs-ui/components/card";
import { DocsBody, DocsDescription, DocsPage, DocsTitle } from "fumadocs-ui/layouts/docs/page";
import defaultComponents, { createRelativeLink } from "fumadocs-ui/mdx";
import { notFound } from "next/navigation";
import { OpenAPIPage } from "@/components/api-page";
import { PageActions } from "@/components/page-actions";
import { basePath, tagline } from "@/lib/site";
import { apiGroups, source } from "@/lib/source";

type Props = PageProps<"/[...slug]">;

async function getPage({ params }: Props) {
  return source.getPage((await params).slug) ?? notFound();
}

export function generateStaticParams() {
  return source.generateParams();
}

export async function generateMetadata(props: Props) {
  const { data, slugs } = await getPage(props);
  return { title: `${data.title} \u00b7 ${slugs[0]}`, description: data.description ?? tagline };
}

export default async function Page(props: Props) {
  const page = await getPage(props);
  const mdx = page.type === "current" || page.type === "releases" ? await page.data.load() : undefined;
  const toc = page.type === "api" ? page.data.toc : mdx?.toc;

  return (
    <DocsPage toc={toc} full={page.data.full}>
      <DocsTitle>{page.data.title}</DocsTitle>
      <DocsDescription className="mb-0">{page.data.description}</DocsDescription>
      <PageActions url={page.url} path={mdx && page.path} />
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
