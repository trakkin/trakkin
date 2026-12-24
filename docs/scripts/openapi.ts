import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { apiContentDir, developmentVersion } from "../lib/site.ts";

function exportSchema(root: string) {
  const schema = join(root, "target/openapi/trakkin.openapi.json");
  execFileSync("cargo", ["run", "--quiet", "--locked", "--example", "export_openapi", "--", schema], {
    cwd: join(root, "backend"),
    stdio: "inherit",
  });
  return schema;
}

function releaseSchema(root: string, tag: string) {
  const git = (...args: string[]) => execFileSync("git", args, { cwd: root, encoding: "utf8" });
  const commit = git("rev-parse", `refs/tags/${tag}^{commit}`).trim();
  const cache = join(root, "docs/.cache/openapi");
  const schema = join(cache, `${commit}.json`);
  if (existsSync(schema)) return schema;

  const checkout = mkdtempSync(join(tmpdir(), "trakkin-api-"));
  try {
    const archive = join(checkout, "source.tar");
    git("archive", `--output=${archive}`, commit, "backend", "crates");
    execFileSync("tar", ["-xf", archive, "-C", checkout]);
    mkdirSync(cache, { recursive: true });
    copyFileSync(exportSchema(checkout), schema);
    return schema;
  } finally {
    rmSync(checkout, { recursive: true, force: true });
  }
}

export function prepareOpenAPI(docs: string, versions: string[]) {
  const root = join(docs, "..");
  const output = join(docs, "public/openapi");
  rmSync(output, { recursive: true, force: true });
  mkdirSync(output, { recursive: true });

  for (const version of versions) {
    const current = version === developmentVersion;
    const content = current ? join(docs, "content/docs") : join(docs, ".releases", version);
    const api = join(content, apiContentDir);
    if (!existsSync(join(api, "meta.json")) || existsSync(join(api, "index.mdx"))) continue;

    const schema = current ? exportSchema(root) : releaseSchema(root, version);
    copyFileSync(schema, join(output, `${version}.json`));
  }
}
