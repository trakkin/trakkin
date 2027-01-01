import { resolve } from "$app/paths";
import Activity from "@lucide/svelte/icons/activity";
import Cable from "@lucide/svelte/icons/cable";
import ClipboardList from "@lucide/svelte/icons/clipboard-list";
import Gauge from "@lucide/svelte/icons/gauge";
import Library from "@lucide/svelte/icons/library";
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import ScrollText from "@lucide/svelte/icons/scroll-text";
import Settings from "@lucide/svelte/icons/settings";
import SlidersHorizontal from "@lucide/svelte/icons/sliders-horizontal";
import Users from "@lucide/svelte/icons/users";
import Waypoints from "@lucide/svelte/icons/waypoints";
import type { NavigationItem } from "@trakkin/svelte";
import type { Session } from "#/lib/api/generated/client.ts";

export type Section = { title: string; views: { href: string; label: string }[] };

const adminPages = new Set<string>([
  resolve("integrations/providers"),
  resolve("integrations/sources"),
  resolve("admin"),
  resolve("mappings/sources"),
]);

export const navigation: NavigationItem[] = [
  { href: resolve("activity"), icon: Activity, label: "Activity" },
  { href: resolve("catalog"), icon: Library, label: "Catalog" },
  { href: resolve("synchronization"), icon: RefreshCw, label: "Synchronization" },
  { href: resolve("integrations"), icon: Cable, label: "Integrations" },
  { href: resolve("mappings"), icon: Waypoints, label: "Mappings" },
  { href: resolve("admin"), icon: Settings, label: "Administration" },
];

export const integrations = {
  title: "Integrations",
  views: [
    { href: resolve("integrations/connections"), label: "Connections" },
    { href: resolve("integrations/providers"), label: "Providers" },
    { href: resolve("integrations/sources"), label: "Sources" },
  ],
};

export const mappings = {
  title: "Mappings",
  views: [
    { href: resolve("mappings"), label: "Records" },
    { href: resolve("mappings/sources"), label: "Sources" },
  ],
};

export const administration = {
  title: "Administration",
  views: [
    { href: resolve("admin"), icon: Gauge, label: "Overview" },
    {
      href: resolve("admin/configuration"),
      icon: SlidersHorizontal,
      label: "Configuration",
      keywords: "settings network server bind url authentication sign-in oidc sessions database recovery updates",
    },
    { href: resolve("admin/users"), icon: Users, label: "Users", keywords: "create new account password sessions" },
    { href: resolve("admin/audit"), icon: ClipboardList, label: "Audit", keywords: "history events changes" },
    { href: resolve("admin/logs"), icon: ScrollText, label: "Logs", keywords: "diagnostics" },
  ],
};

export function accessIssue(href: string, session?: Session) {
  const [path, query] = href.split("?");
  if (path === resolve("admin/users") && session?.authenticationDisabled) return "Turn on sign-in to manage users.";
  if (session?.user?.admin) return;
  if (
    adminPages.has(path) ||
    path.startsWith(resolve("admin") + "/") ||
    (path === resolve("mappings") && new URLSearchParams(query).has("create"))
  )
    return "Only administrators can open this page.";
}
