import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { prepareVersions } from "./versions.ts";

test("exports release revisions in descending version order without touching development docs", (t) => {
  const repo = mkdtempSync(join(tmpdir(), "trakkin-docs-"));
  t.after(() => rmSync(repo, { recursive: true, force: true }));
  const git = (...args: string[]) => execFileSync("git", args, { cwd: repo });
  const docs = join(repo, "docs");
  const content = join(docs, "content/docs");
  const output = join(docs, ".releases");
  const read = (file: string) => readFileSync(join(output, file), "utf8");

  git("init", "-q");
  git("config", "user.name", "Test");
  git("config", "user.email", "test@example.invalid");
  git("commit", "-q", "--no-gpg-sign", "--allow-empty", "-m", "test(docs): initialize repository");
  git("tag", "--no-sign", "v0.1.0");
  mkdirSync(content, { recursive: true });
  writeFileSync(join(content, "meta.json"), JSON.stringify({ pages: ["index"] }));
  for (const tag of ["v1.0.0", "2.0.0-rc.1", "2.0.0", "unrelated"]) {
    writeFileSync(join(content, "index.mdx"), tag);
    git("add", "docs");
    git("commit", "-q", "--no-gpg-sign", "-m", `test(docs): record ${tag}`);
    git("tag", "--no-sign", "-a", tag, "-m", tag);
  }

  prepareVersions(docs);
  assert.deepEqual(JSON.parse(read("meta.json")).pages, ["main", "2.0.0", "2.0.0-rc.1", "v1.0.0", "..."]);
  assert.equal(read("v1.0.0/index.mdx"), "v1.0.0");
  assert.deepEqual(JSON.parse(read("2.0.0/meta.json")), { title: "2.0.0", root: "version", pages: ["index"] });
  assert.equal(readFileSync(join(content, "index.mdx"), "utf8"), "unrelated");

  git("tag", "-d", "v1.0.0");
  prepareVersions(docs);
  assert.equal(existsSync(join(output, "v1.0.0")), false);
});
