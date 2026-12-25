import { execFileSync } from "node:child_process";
import { cpSync, existsSync, lstatSync, mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gt, valid } from "semver";
import { developmentVersion, guideSections, type GuideOrigin } from "../lib/site.ts";

function git(cwd: string, ...args: string[]) {
  return execFileSync("git", args, { cwd, encoding: "utf8" }).trim();
}

export function exportDocs(repo: string, ref: string, path: string, output: string) {
  const files = git(repo, "ls-tree", "-rz", ref, "--", path).split("\0");
  if (!files.some((file) => /\.mdx?$/.test(file))) return false;
  if (files.some((file) => file.startsWith("120000 "))) {
    throw new Error(`Cannot export symlinks from ${ref}:${path}`);
  }

  mkdirSync(output, { recursive: true });
  const archive = join(output, "docs.tar");
  git(repo, "archive", `--output=${archive}`, ref, path);
  execFileSync("tar", ["-xf", archive, `--strip-components=${path.split("/").length}`, "-C", output]);
  rmSync(archive);
  return true;
}

function copyDocs(from: string, to: string) {
  cpSync(from, to, {
    recursive: true,
    filter(path) {
      if (lstatSync(path).isSymbolicLink()) throw new Error(`Cannot copy symlink from ${path}`);
      return true;
    },
  });
}

function registryTags() {
  const tags = execFileSync("oras", ["repo", "tags", "ghcr.io/trakkin/trakkin-providers"], { encoding: "utf8" });
  return new Set(tags.split("\n"));
}

function providerReleases(tags: string[], published: Set<string>) {
  const releases = new Map<string, string>();
  for (const tag of tags) {
    const match = /^providers\/([^/]+)\/v(.+)$/.exec(tag);
    if (!match) continue;
    const [, name, version] = match;
    if (!valid(version) || !published.has(`dev.trakkin.${name}_v${version}`)) continue;
    const previous = releases.get(name);
    if (!previous || gt(version, previous)) releases.set(name, version);
  }
  return releases;
}

export function prepareSources(docs: string, workspace: string, published = false, listTags = registryTags) {
  const output = join(docs, ".sources");
  const content = join(output, "content");
  const origins: Record<string, GuideOrigin> = {};
  rmSync(output, { recursive: true, force: true });
  mkdirSync(content, { recursive: true });

  for (const section of guideSections) {
    const repository = `trakkin-${section}`;
    const repo = join(workspace, repository);
    if (!published && !existsSync(join(repo, "docs"))) continue;

    const ref = published ? git(repo, "rev-parse", "HEAD") : developmentVersion;
    const target = join(content, section);
    copyDocs(join(repo, "docs"), target);
    origins[section] = { repository, ref, directory: "docs" };

    if (section !== "providers") continue;
    const tags = published ? git(repo, "tag", "--list", "providers/*/v*") : "";
    // Before the first release the registry does not exist yet.
    const releases = tags ? providerReleases(tags.split("\n"), listTags()) : undefined;
    const providers = releases?.keys() ?? readdirSync(join(repo, "providers"));
    for (const name of providers) {
      const directory = `providers/${name}/docs`;
      const version = releases?.get(name);
      const revision = version ? git(repo, "rev-parse", `refs/tags/providers/${name}/v${version}^{commit}`) : ref;
      const destination = join(target, name);
      if (version) {
        if (!exportDocs(repo, revision, directory, destination)) {
          throw new Error(`Missing documentation for ${name} v${version}`);
        }
      } else {
        if (!existsSync(join(repo, directory))) continue;
        copyDocs(join(repo, directory), destination);
      }
      origins[`providers/${name}`] = { repository, ref: revision, directory, version };
    }
  }

  writeFileSync(join(output, "origins.json"), JSON.stringify(origins));
  return origins;
}
