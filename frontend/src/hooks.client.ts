import { setServerRoot } from "$/lib/api/paths";
import { resolve } from "$app/paths";

export function init() {
  setServerRoot(resolve("/"));
}
