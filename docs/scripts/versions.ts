import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { rcompare, valid } from "semver";
import { developmentVersion, siteName } from "../lib/site.ts";
import { prepareOpenAPI } from "./openapi.ts";
import { exportDocs, prepareSources } from "./sources.ts";

export function prepareVersions(cwd: string) {
  const git = (...args: string[]) => execFileSync("git", args, { cwd, encoding: "utf8" });
  const tags = git("tag", "--list")
    .split("\n")
    .filter((tag) => valid(tag))
    .sort(rcompare);
  const pages = [developmentVersion];
  const output = join(cwd, ".releases");

  rmSync(output, { recursive: true, force: true });
  mkdirSync(output);

  for (const tag of tags) {
    const ref = `refs/tags/${tag}`;
    const dir = join(output, tag);
    if (!exportDocs(cwd, ref, "content/docs", dir)) continue;

    const meta = join(dir, "meta.json");
    const data = existsSync(meta) ? JSON.parse(readFileSync(meta, "utf8")) : {};
    writeFileSync(meta, JSON.stringify({ ...data, root: "version", title: tag }));
    pages.push(tag);
  }

  writeFileSync(join(output, "meta.json"), JSON.stringify({ title: siteName, pages: [...pages, "..."] }));
  return pages;
}

if (import.meta.main) {
  const docs = join(import.meta.dirname, "..");
  prepareSources(docs, process.env.DOCS_WORKSPACE || join(docs, "../.."), process.env.DOCS_PUBLISHED === "true");
  prepareOpenAPI(docs, prepareVersions(docs));
}
