export const siteName = "Trakkin";
export const repository = "https://github.com/trakkin/trakkin";
export const apiContentDir = "(developers)/api";

export function githubFileUrl(path: string) {
  const file = path.split("/").map(encodeURIComponent);
  return `${repository}/blob/main/docs/content/docs/${file.join("/")}`;
}

export function markdownPath(path: string) {
  return `/llms.mdx${path}`;
}
