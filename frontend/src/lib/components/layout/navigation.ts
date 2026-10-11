import { resolve } from "$app/paths";
import { Cable, Library, RefreshCw, Waypoints } from "@lucide/svelte";
import type { NavigationItem } from "@trakkin/svelte";

export const navigation: NavigationItem[] = [
  { href: resolve("/catalog"), icon: Library, label: "Catalog" },
  { href: resolve("/synchronization"), icon: RefreshCw, label: "Synchronization" },
  { href: resolve("/integrations"), icon: Cable, label: "Integrations" },
  { href: resolve("/mappings"), icon: Waypoints, label: "Mappings" },
];
