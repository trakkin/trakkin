<script lang="ts">
import { resolve } from "$app/paths";
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import Cable from "@lucide/svelte/icons/cable";
import Check from "@lucide/svelte/icons/check";
import Library from "@lucide/svelte/icons/library";
import Package from "@lucide/svelte/icons/package";
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import { Button, Tabs } from "@trakkin/svelte";
import { preference } from "@trakkin/svelte/preferences";
import { onMount, type Snippet } from "svelte";
import { listConnections, listProviders, listProviderSources, policies } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { currentUser } from "#/lib/state/session.ts";

type Props = { empty?: Snippet };

type Progress =
  | { step: "Source"; configured: boolean }
  | { step: "Account"; started: boolean }
  | { step: "Sync"; connected: boolean }
  | { step: "Provider" | "Libraries" | "waiting" | "complete" };

let { empty }: Props = $props();

const dismissal = preference({
  storage: "localStorage",
  base: resolve("/"),
  name: `getting-started:${$currentUser?.id}`,
  valid: (value) => typeof value === "boolean",
});
let hidden = $state(dismissal.read() ?? false);
let progress = $state<Progress>();
let selected = $state("");
const request = latestRequest();
const existingSources = $derived(progress?.step === "Source" && progress.configured);
const secondService = $derived(progress?.step === "Sync" && !progress.connected);
const unfinishedAccount = $derived(progress?.step === "Account" && progress.started);
const steps = $derived(
  [
    {
      label: "Source",
      icon: ShieldCheck,
      title: existingSources ? "Check your provider sources" : "Add a provider source",
      description: existingSources
        ? "No providers are available. Try refreshing a source or adding one you trust."
        : "Sources list the providers you can install. Choose one you trust.",
      action: existingSources ? "View sources" : "Add source",
      href: resolve(existingSources ? "integrations/sources" : "integrations/sources?create=1"),
    },
    {
      label: "Provider",
      icon: Package,
      title: "Install a provider",
      description: "Choose the service you use and check the publisher before installing.",
      action: "Browse providers",
      href: resolve("integrations/providers"),
    },
    {
      label: "Account",
      icon: Cable,
      title: unfinishedAccount ? "Finish connecting your service" : "Connect your first service",
      description: unfinishedAccount
        ? "Open your connection to finish signing in."
        : "Choose a service and sign in to your account.",
      action: unfinishedAccount ? "Manage connections" : "New connection",
      href: resolve(unfinishedAccount ? "integrations/connections" : "integrations/connections?create=1"),
    },
    {
      label: "Libraries",
      icon: Library,
      title: "Choose your libraries",
      description: "Under Libraries, select what to track and choose Save and scan.",
      action: "Manage connections",
      href: resolve("integrations/connections"),
    },
    {
      label: "Sync",
      icon: RefreshCw,
      title: secondService ? "Connect a service to sync with" : "Create your first sync",
      description: secondService
        ? "A sync copies progress, ratings and lists from one service to another."
        : "Choose where to read from and where to write to. You approve the changes before Trakkin sends them.",
      action: secondService ? "New connection" : "Create policy",
      href: resolve(secondService ? "integrations/connections?create=1" : "synchronization?create=1"),
    },
  ].slice($currentUser?.admin ? 0 : 2),
);
const completed = $derived(steps.findIndex(({ label }) => label === progress?.step));

onMount(() => {
  void load();
  return request.cancel;
});

async function load() {
  const signal = request.start();
  try {
    const result = await nextStep(signal);
    if (signal.aborted) return;
    progress = result;
    selected = result.step;
  } catch {
    if (!signal.aborted) progress = { step: "complete" };
  }
}

function hide(value: boolean) {
  hidden = value;
  dismissal.write(value);
}

async function nextStep(signal: AbortSignal): Promise<Progress> {
  const connections = await listConnections({ signal });
  const ready = connections.filter((connection) => connection.status === "ready");
  const usable = ready.filter(({ sources }) =>
    sources.some((source) => source.included && source.availability === "available"),
  );
  if (usable.length) {
    if ((await policies({ signal })).length) return { step: "complete" };
    return { step: "Sync", connected: usable.length > 1 };
  }
  if (ready.length) return { step: "Libraries" };
  if (connections.length) return { step: "Account", started: true };
  if ((await listProviders({ signal })).length) return { step: "Account", started: false };
  if (!$currentUser?.admin) return { step: "waiting" };
  const sources = await listProviderSources({ signal });
  if (sources.some((source) => !source.revokedAt && source.availableProviders.length)) return { step: "Provider" };
  return { step: "Source", configured: sources.length > 0 };
}
</script>

{#if progress?.step === "complete"}
  {@render empty?.()}
{:else if progress && hidden}
  {#if empty}
    <Button
      variant="ghost"
      size="sm"
      onclick={() => hide(false)}
    >
      Resume setup
    </Button>
    {@render empty()}
  {/if}
{:else if progress?.step === "waiting"}
  <section
    aria-label="Get started"
    class="flex flex-wrap items-center justify-between gap-3 rounded-panel border border-border-subtle bg-surface-panel p-4"
  >
    <div>
      <h2 class="text-label font-semibold">No providers installed yet</h2>
      <p class="mt-1 text-label text-text-muted">
        Ask your administrator to install a provider for the service you want to connect.
      </p>
    </div>
    <Button
      variant="ghost"
      size="sm"
      onclick={() => hide(true)}
    >
      Not now
    </Button>
  </section>
{:else if progress}
  <section
    aria-label="Get started"
    class="@container overflow-hidden rounded-panel border border-border-strong bg-surface-panel shadow-sm"
  >
    <Tabs.Root bind:value={selected}>
      <div
        class="flex flex-wrap items-center justify-between gap-x-4 border-b border-border-subtle bg-white/2 px-3 @xl:px-4"
      >
        <div class="flex w-full items-center gap-2 pt-2.5 @2xl:w-auto @2xl:pt-0">
          <svg
            class="size-4 -rotate-90 text-accent"
            aria-hidden="true"
            viewBox="0 0 20 20"
            fill="none"
            stroke-width="2.5"
          >
            <circle
              cx="10"
              cy="10"
              r="8"
              stroke="var(--border-strong)"
            />
            <circle
              cx="10"
              cy="10"
              r="8"
              stroke="currentColor"
              pathLength={steps.length}
              stroke-dasharray={`${completed} ${steps.length}`}
            />
          </svg>
          <h2 class="text-label font-semibold">Get started</h2>
          <span class="ml-auto text-meta tabular-nums text-text-muted">{completed} of {steps.length} complete</span>
        </div>
        <Tabs.List
          aria-label="Setup steps"
          class="w-full justify-between @max-sm:gap-1.5 @2xl:w-auto"
        >
          {#each steps as step, index (step.label)}
            <Tabs.Trigger
              value={step.label}
              aria-current={index === completed ? "step" : undefined}
              class="group/step gap-1.5 text-meta @md:h-10 @md:text-label"
            >
              <span
                aria-hidden="true"
                class={[
                  "hidden size-4.5 place-items-center rounded-full border text-[10px] tabular-nums @sm:grid group-data-[state=active]/step:border-accent group-data-[state=active]/step:bg-accent group-data-[state=active]/step:text-accent-contrast",
                  index < completed
                    ? "border-accent/20 bg-accent/10 text-accent"
                    : "border-border-strong text-text-muted",
                ]}
              >
                {#if index < completed}
                  <Check
                    size={11}
                    strokeWidth={2.75}
                  />
                {:else}
                  {index + 1}
                {/if}
              </span>
              {step.label}
            </Tabs.Trigger>
          {/each}
        </Tabs.List>
      </div>
      {#each steps as step (step.label)}
        <Tabs.Content
          value={step.label}
          flush
        >
          <div
            class="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3 gap-y-2.5 bg-linear-to-r from-accent/4 to-transparent p-3 @xl:grid-cols-[auto_minmax(0,1fr)_auto] @xl:p-4"
          >
            <span
              class="grid size-9 place-items-center self-start rounded-panel border border-accent/15 bg-accent/8 text-accent @xl:self-center"
            >
              <step.icon
                size={18}
                aria-hidden="true"
              />
            </span>
            <div>
              <h3 class="text-heading font-semibold">{step.title}</h3>
              <p class="mt-0.5 text-label text-pretty text-text-muted">{step.description}</p>
            </div>
            <Button
              href={step.href}
              class="col-start-2 justify-self-start @xl:col-start-auto"
              variant="primary"
            >
              {step.action}<ArrowRight
                size={14}
                aria-hidden="true"
              />
            </Button>
          </div>
        </Tabs.Content>
      {/each}
    </Tabs.Root>
    <div class="flex items-center justify-between gap-3 border-t border-border-subtle px-3 py-1.5 @xl:px-4">
      {#if $currentUser?.admin}
        <details class="text-meta text-text-muted">
          <summary class="cursor-pointer hover:text-text-primary">About shared sources</summary>
          <p class="my-2">Everyone on this server uses the same provider and mapping sources.</p>
          <div class="flex flex-wrap gap-3 pb-1 text-text-secondary">
            <a
              class="underline"
              href={resolve("integrations/sources")}
            >
              Provider sources
            </a>
            <a
              class="underline"
              href={resolve("mappings/sources")}
            >
              Mapping sources
            </a>
          </div>
        </details>
      {/if}
      <Button
        class="ml-auto"
        variant="ghost"
        size="sm"
        onclick={() => hide(true)}
      >
        Not now
      </Button>
    </div>
  </section>
{/if}
