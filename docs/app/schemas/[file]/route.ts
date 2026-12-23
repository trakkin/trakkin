import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const directory = "../crates/trakkin-provider-release/schemas";

export const revalidate = false;
export const dynamicParams = false;

export function generateStaticParams() {
  return readdirSync(directory).map((file) => ({ file }));
}

export async function GET(_request: Request, { params }: RouteContext<"/schemas/[file]">) {
  return new Response(readFileSync(join(directory, (await params).file)));
}
