export function oidcCallbackUrl() {
  return new URL("/api/v1/auth/oidc/callback", location.origin).href;
}
