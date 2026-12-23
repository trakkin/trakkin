import { resolve } from "$app/paths";
import { setServerRoot } from "#/lib/api/paths.ts";

export function init() {
  setServerRoot(resolve("/"));
}
