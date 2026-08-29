import { resolve } from "$app/paths";
import { Cable, Library, RefreshCw } from "@lucide/svelte";
import type { NavigationItem } from "@trakkin/svelte";

export const navigation: NavigationItem[] = [
  { href: resolve("/catalog"), icon: Library, label: "Catalog" },
  { href: resolve("/synchronization"), icon: RefreshCw, label: "Synchronization" },
  { href: resolve("/connections"), icon: Cable, label: "Connections" },
];
