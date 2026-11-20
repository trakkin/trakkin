import type { Session } from "$/lib/api/generated/client";
import { resolve } from "$app/paths";
import {
  Activity,
  Cable,
  ClipboardList,
  Gauge,
  Library,
  RefreshCw,
  ScrollText,
  SlidersHorizontal,
  Settings,
  Users,
  Waypoints,
} from "@lucide/svelte";
import type { NavigationItem } from "@trakkin/svelte";

const adminPages = new Set<string>([
  resolve("/integrations/providers"),
  resolve("/integrations/sources"),
  resolve("/admin"),
  resolve("/mappings/sources"),
]);

export const navigation: NavigationItem[] = [
  { href: resolve("/activity"), icon: Activity, label: "Activity" },
  { href: resolve("/catalog"), icon: Library, label: "Catalog" },
  { href: resolve("/synchronization"), icon: RefreshCw, label: "Synchronization" },
  { href: resolve("/integrations"), icon: Cable, label: "Integrations" },
  { href: resolve("/mappings"), icon: Waypoints, label: "Mappings" },
  { href: resolve("/admin"), icon: Settings, label: "Administration" },
];

export const administration = [
  { href: resolve("/admin"), icon: Gauge, label: "Overview" },
  {
    href: resolve("/admin/configuration"),
    icon: SlidersHorizontal,
    label: "Configuration",
  },
  { href: resolve("/admin/users"), icon: Users, label: "Users" },
  { href: resolve("/admin/audit"), icon: ClipboardList, label: "Audit" },
  { href: resolve("/admin/logs"), icon: ScrollText, label: "Logs" },
];

export function accessIssue(path: string, session?: Session) {
  if (path === resolve("/admin/users") && session?.authenticationDisabled) return "Turn on sign-in to manage users.";
  if (session?.user?.admin) return;
  if (adminPages.has(path) || path.startsWith(resolve("/admin") + "/"))
    return "Only administrators can open this page.";
}
