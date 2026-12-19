import { docsLlms } from "@/lib/source";

export const revalidate = false;
export const dynamicParams = false;

export async function generateStaticParams() {
  return (await docsLlms.files())
    .filter((file) => !/^\/llms(-full)?\.txt$/.test(file))
    .map((file) => ({ path: decodeURI(file).slice(1).split("/") }));
}

export async function GET(_request: Request, { params }: RouteContext<"/llms.mdx/[...path]">) {
  const { path } = await params;
  return (await docsLlms.serve(`/${path.join("/")}`)) ?? new Response(null, { status: 404 });
}
