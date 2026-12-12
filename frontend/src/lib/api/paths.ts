let root = "/";

export function setServerRoot(path: string) {
  root = path;
}

export function serverHref(path: string) {
  return path.startsWith("/") && !path.startsWith("//") ? root + path.slice(1) : path;
}

export function oidcCallbackUrl() {
  return new URL(serverHref("/api/v1/auth/oidc/callback"), location.origin).href;
}
