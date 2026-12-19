import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { rcompare, valid } from "semver";
import { developmentVersion, siteName } from "../lib/site.ts";
import { prepareOpenAPI } from "./openapi.ts";

export function prepareVersions(cwd: string) {
  const git = (...args: string[]) => execFileSync("git", args, { cwd, encoding: "utf8" });
  const tags = git("tag", "--list")
    .split("\n")
    .filter((tag) => valid(tag))
    .sort(rcompare);
  const pages = [developmentVersion];
  const output = join(cwd, ".releases");
  const archive = join(output, "docs.tar");

  rmSync(output, { recursive: true, force: true });
  mkdirSync(output);

  for (const tag of tags) {
    const ref = `refs/tags/${tag}`;
    const files = git("ls-tree", "-rz", ref, "--", "content/docs").split("\0");
    if (!files.some((file) => /\.mdx?$/.test(file))) continue;
    if (files.some((file) => file.startsWith("120000 "))) {
      throw new Error(`Cannot export symlinks from ${tag}:content/docs`);
    }

    const dir = join(output, tag);
    mkdirSync(dir);
    git("archive", `--output=${archive}`, ref, "content/docs");
    execFileSync("tar", ["-xf", archive, "--strip-components=2", "-C", dir]);
    rmSync(archive);

    const meta = join(dir, "meta.json");
    const data = existsSync(meta) ? JSON.parse(readFileSync(meta, "utf8")) : {};
    writeFileSync(meta, JSON.stringify({ ...data, root: "version", title: tag }));
    pages.push(tag);
  }

  writeFileSync(join(output, "meta.json"), JSON.stringify({ title: siteName, pages }));
  return pages;
}

if (import.meta.main) {
  const docs = join(import.meta.dirname, "..");
  prepareOpenAPI(docs, prepareVersions(docs));
}
