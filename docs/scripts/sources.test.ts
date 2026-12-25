import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { appVersion, pageSource } from "../lib/site.ts";
import { prepareSources } from "./sources.ts";

test("collects local guides and assets without requiring every sibling checkout", (t) => {
  const workspace = mkdtempSync(join(tmpdir(), "trakkin-guides-"));
  t.after(() => rmSync(workspace, { recursive: true, force: true }));
  const docs = join(workspace, "trakkin/docs");
  const mappings = join(workspace, "trakkin-mappings/docs");
  const output = join(docs, ".sources/content/mappings");
  mkdirSync(mappings, { recursive: true });
  writeFileSync(join(mappings, "index.mdx"), "local");
  writeFileSync(join(mappings, "diagram.svg"), "<svg/>");

  const origins = prepareSources(docs, workspace);
  assert.equal(readFileSync(join(output, "index.mdx"), "utf8"), "local");
  assert.ok(existsSync(join(output, "diagram.svg")));
  assert.equal(
    pageSource("mappings/index.mdx", origins).githubUrl,
    "https://github.com/trakkin/trakkin-mappings/blob/main/docs/index.mdx",
  );
  assert.equal(
    pageSource("v1.0.0/(users)/a b.mdx", origins).githubUrl,
    "https://github.com/trakkin/trakkin/blob/v1.0.0/docs/content/docs/(users)/a%20b.mdx",
  );

  symlinkSync("index.mdx", join(mappings, "other.mdx"));
  assert.throws(() => prepareSources(docs, workspace), /symlink/);
  rmSync(join(workspace, "trakkin-mappings"), { recursive: true });
  prepareSources(docs, workspace);
  assert.ok(!existsSync(output));
});

test("each provider uses its own latest published tag and source commit", (t) => {
  const workspace = mkdtempSync(join(tmpdir(), "trakkin-guides-"));
  t.after(() => rmSync(workspace, { recursive: true, force: true }));
  const docs = join(workspace, "trakkin/docs");
  const repo = join(workspace, "trakkin-providers");
  const git = (cwd: string, ...args: string[]) => execFileSync("git", args, { cwd, encoding: "utf8" }).trim();
  const commit = (cwd: string) => {
    git(cwd, "add", ".");
    git(cwd, "commit", "-q", "--no-gpg-sign", "-m", "test(docs): record guides");
    return git(cwd, "rev-parse", "HEAD");
  };
  for (const cwd of [repo, join(workspace, "trakkin-mappings")]) {
    mkdirSync(join(cwd, "docs"), { recursive: true });
    writeFileSync(join(cwd, "docs/index.mdx"), "guide");
    git(cwd, "init", "-q");
    git(cwd, "config", "user.name", "Test");
    git(cwd, "config", "user.email", "test@example.invalid");
    commit(cwd);
  }

  const tag = (name: string, version: string) => {
    const path = join(repo, "providers", name, "docs");
    mkdirSync(path, { recursive: true });
    writeFileSync(join(path, "index.mdx"), version);
    const revision = commit(repo);
    git(repo, "tag", "--no-sign", `providers/${name}/v${version}`);
    return revision;
  };
  const revision = tag("alpha", "1.10.0");
  tag("alpha", "1.9.0");
  tag("beta", "2.0.0");
  tag("alpha", "3.0.0");

  const read = (name: string) => readFileSync(join(docs, ".sources/content/providers", name, "index.mdx"), "utf8");
  prepareSources(docs, workspace);
  assert.equal(read("alpha"), "3.0.0");
  const origins = prepareSources(
    docs,
    workspace,
    true,
    () => new Set(["dev.trakkin.alpha_v1.9.0", "dev.trakkin.alpha_v1.10.0", "dev.trakkin.beta_v2.0.0"]),
  );
  assert.equal(read("alpha"), "1.10.0");
  assert.equal(read("beta"), "2.0.0");
  assert.deepEqual(pageSource("providers/alpha/index.mdx", origins), {
    githubUrl: `https://github.com/trakkin/trakkin-providers/blob/${revision}/providers/alpha/docs/index.mdx`,
    version: "1.10.0",
  });
});

test("shared guides use the development app guides while release pages keep their version", () => {
  assert.equal(appVersion("providers"), "main");
  assert.equal(appVersion("mappings"), "main");
  assert.equal(appVersion("v1.2.0"), "v1.2.0");
});
