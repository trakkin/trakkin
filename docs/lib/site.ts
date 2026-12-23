export const siteName = "Trakkin";
export const tagline = "Put your media tracking on autopilot";
export const repository = "https://github.com/trakkin/trakkin";
export const developmentVersion = "main";
export const apiContentDir = "(developers)/api";
export const basePath = process.env.NEXT_PUBLIC_BASE_PATH ?? "";
export const docsHome = `/${developmentVersion}`;

export function githubFileUrl(path: string) {
  const [ref, ...file] = path.split("/").map(encodeURIComponent);
  return `${repository}/blob/${ref}/docs/content/docs/${file.join("/")}`;
}

export function markdownPath(path: string) {
  return `/llms.mdx${path}`;
}
