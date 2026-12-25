export interface GuideOrigin {
  repository: string;
  ref: string;
  directory: string;
  version?: string;
}

export const siteName = "Trakkin";
export const tagline = "Put your media tracking on autopilot";
export const repository = "https://github.com/trakkin/trakkin";
export const developmentVersion = "main";
export const guideSections = ["providers", "mappings"];
export const apiContentDir = "(developers)/api";
export const basePath = process.env.NEXT_PUBLIC_BASE_PATH ?? "";
export const docsHome = `/${developmentVersion}`;

export function appVersion(section = developmentVersion) {
  return guideSections.includes(section) ? developmentVersion : section;
}

export function pageSource(path: string, origins: Record<string, GuideOrigin>) {
  const [section, ...file] = path.split("/");
  const provider = origins[`${section}/${file[0]}`];
  if (provider) file.shift();
  const origin = provider ?? origins[section];
  const repo = origin ? `https://github.com/trakkin/${origin.repository}` : repository;
  const ref = origin?.ref ?? section;
  const dir = origin?.directory ?? "docs/content/docs";
  const githubUrl = `${repo}/blob/${encodeURIComponent(ref)}/${dir}/${file.map(encodeURIComponent).join("/")}`;
  return { githubUrl, version: origin?.version };
}

export function markdownPath(path: string) {
  return `/llms.mdx${path}`;
}
