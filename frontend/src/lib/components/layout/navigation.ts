import type { Session } from "$/lib/api/generated/client";
import { resolve } from "$app/paths";
import { Cable, Library, RefreshCw, Users, Waypoints } from "@lucide/svelte";
import type { NavigationItem } from "@trakkin/svelte";

const adminPages = new Set<string>([
  resolve("/integrations/providers"),
  resolve("/integrations/sources"),
  resolve("/admin/users"),
  resolve("/mappings/sources"),
]);

export const navigation: NavigationItem[] = [
  { href: resolve("/catalog"), icon: Library, label: "Catalog" },
  { href: resolve("/synchronization"), icon: RefreshCw, label: "Synchronization" },
  { href: resolve("/integrations"), icon: Cable, label: "Integrations" },
  { href: resolve("/mappings"), icon: Waypoints, label: "Mappings" },
  { href: resolve("/admin/users"), icon: Users, label: "Users" },
];

export function accessIssue(path: string, session?: Session) {
  if (path === resolve("/admin/users") && session?.authenticationDisabled) return "Turn on sign-in to manage users.";
  if (session?.user?.admin) return;
  if (adminPages.has(path)) return "Only administrators can open this page.";
}
