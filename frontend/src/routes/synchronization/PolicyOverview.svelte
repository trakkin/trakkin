<script lang="ts">
import { resolve } from "$app/paths";
import { page } from "$app/state";
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import ChevronDown from "@lucide/svelte/icons/chevron-down";
import Clock3 from "@lucide/svelte/icons/clock-3";
import Copy from "@lucide/svelte/icons/copy";
import Eye from "@lucide/svelte/icons/eye";
import GitMerge from "@lucide/svelte/icons/git-merge";
import History from "@lucide/svelte/icons/history";
import Pencil from "@lucide/svelte/icons/pencil";
import Play from "@lucide/svelte/icons/play";
import Plus from "@lucide/svelte/icons/plus";
import Trash from "@lucide/svelte/icons/trash";
import { Button, Chip, EmptyState, IconButton, LoadingState, Panel, SectionHeading } from "@trakkin/svelte";
import type { Policy } from "#/lib/api/generated/client.ts";
import type { SourceDirectory } from "#/lib/api/source-directory.ts";
import { formatInstant } from "#/lib/presentation/format.ts";
import { selections } from "#/lib/presentation/policy.ts";

type Props = {
  policies: Policy[];
  directory: SourceDirectory;
  loading: boolean;
  starting?: { id: string; preview: boolean };
  oncreate: () => void;
  onduplicate: (policy: Policy) => void;
  onstart: (policy: Policy, preview: boolean) => Promise<void>;
  onopen: (id: string) => void;
  onedit: (policy: Policy) => void;
  onremove: (policy: Policy, trigger: HTMLElement) => void;
};

let { policies, directory, loading, starting, oncreate, onduplicate, onstart, onopen, onedit, onremove }: Props =
  $props();

const tab = $derived(page.url.searchParams.get("tab"));
let collapsed = $derived(tab === "runs" || tab === "findings");
const labels = $derived(
  new Map(
    [...directory.sources, ...directory.unavailable].map(({ source, connection }) => [
      source.id,
      `${connection.displayName} \u00b7 ${source.displayName}`,
    ]),
  ),
);

function describe(ids: string[]) {
  const names = ids.map((source) => labels.get(source) ?? "Unavailable library");
  const first = names[0] ?? "None";
  return names.length > 1 ? `${first} +${names.length - 1}` : first;
}
</script>

<section
  aria-label="Synchronization policies"
  class="@container space-y-2.5"
>
  <div class="flex flex-wrap items-center justify-between gap-3 pb-1">
    <SectionHeading
      icon={GitMerge}
      class="flex-1"
    >
      {#if policies.length}
        <button
          type="button"
          class="group flex cursor-pointer items-center gap-1.5 rounded-control py-1 outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent"
          aria-expanded={!collapsed}
          onclick={() => (collapsed = !collapsed)}
        >
          Policies
          <Chip size="inline">{policies.length}</Chip>
          <ChevronDown
            size={14}
            class="text-text-muted transition-transform group-aria-[expanded=false]:-rotate-90"
            aria-hidden="true"
          />
        </button>
      {:else}
        Policies
      {/if}
    </SectionHeading>
    <Button
      id="create-policy"
      disabled={!!starting}
      size="sm"
      icon={Plus}
      onclick={oncreate}
    >
      Create policy
    </Button>
  </div>
  {#if !collapsed || !policies.length}
    {#each policies as policy (policy.id)}
      {const active = $derived(policy.activeRun)}
      {const data = $derived(policy.draft.request.selections ?? [{ data: "progress" }])}
      <Panel class="grid min-w-0 items-center gap-3 p-3 @2xl:grid-cols-[minmax(0,1fr)_auto]">
        <div class="min-w-0 space-y-1.5">
          <div class="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-label">
            <h3 class="min-w-0 wrap-anywhere font-semibold">{policy.draft.name}</h3>
            <span class="text-meta text-text-muted">
              {policy.draft.enabled ? "Automatic" : "On demand"}
              &middot; {policy.draft.review ? "Review required" : "Applies directly"}
            </span>
          </div>
          <p class="flex min-w-0 flex-wrap items-center gap-1.5 text-meta text-text-secondary">
            <span
              class="wrap-anywhere"
              title={policy.draft.request.sources.map((id) => labels.get(id)).join(", ")}
            >
              {describe(policy.draft.request.sources)}
            </span>
            <ArrowRight
              size={13}
              class="shrink-0 text-text-disabled"
              aria-label="to"
            />
            <span
              class="wrap-anywhere"
              title={policy.draft.request.destinations.map((id) => labels.get(id)).join(", ")}
            >
              {describe(policy.draft.request.destinations)}
            </span>
          </p>
          <p class="flex flex-wrap items-center gap-x-3 gap-y-1 text-meta text-text-muted">
            <span>
              {selections
                .filter(({ kind }) =>
                  kind === "membership"
                    ? policy.draft.request.memberships?.length
                    : data.some((value) => value.data === kind),
                )
                .map(({ title }) => title)
                .join(" \u00b7 ")}
            </span>
            <a
              class="inline-flex items-center gap-1 rounded-control text-text-secondary hover:text-accent focus-visible:ring-2 focus-visible:ring-accent"
              aria-label={`Run history for ${policy.draft.name}`}
              href={resolve(`synchronization?tab=runs&policy=${encodeURIComponent(policy.id)}`)}
            >
              <History
                size={12}
                aria-hidden="true"
              />History
            </a>
            {#if policy.nextRunAt}<span class="inline-flex items-center gap-1">
                <Clock3 size={12} />Next run {formatInstant(policy.nextRunAt)}
              </span>{/if}
          </p>
        </div>
        <div class="control-group flex-wrap @2xl:justify-end">
          {#if active}
            <Button
              size="sm"
              icon={Eye}
              variant="primary"
              disabled={!!starting}
              onclick={() => onopen(active.id)}
            >
              {active.status === "awaiting_review" ? "Review changes" : "View run"}
            </Button>
          {:else}
            <Button
              size="sm"
              icon={Eye}
              class="@max-sm:[&>svg]:hidden"
              disabled={!!starting}
              loading={starting?.id === policy.id && starting.preview}
              onclick={() => void onstart(policy, true)}
            >
              Preview
            </Button>
            <Button
              size="sm"
              icon={Play}
              class="@max-sm:[&>svg]:hidden"
              variant="primary"
              disabled={!!starting}
              loading={starting?.id === policy.id && !starting.preview}
              onclick={() => void onstart(policy, false)}
            >
              Run sync
            </Button>
          {/if}
          <div class="control-group ml-auto shrink-0 @sm:border-l @sm:border-border-subtle @sm:pl-2">
            <IconButton
              variant="ghost"
              size="sm"
              icon={Pencil}
              label="Edit policy"
              disabled={!!starting}
              onclick={() => onedit(policy)}
            />
            <IconButton
              variant="ghost"
              size="sm"
              icon={Copy}
              label="Duplicate policy"
              disabled={!!starting}
              onclick={() => onduplicate(policy)}
            />
            <IconButton
              variant="ghost"
              size="sm"
              icon={Trash}
              label="Delete policy"
              disabled={!!starting}
              onclick={(event: MouseEvent & { currentTarget: HTMLButtonElement }) =>
                onremove(policy, event.currentTarget)}
            />
          </div>
        </div>
      </Panel>
    {:else}
      {#if loading}<LoadingState
          inline
          label="Loading policies&hellip;"
        />
      {:else}<EmptyState
          icon={GitMerge}
          title="No policies yet"
          description={directory.sources.length < 2
            ? "Select at least two libraries in Connections before creating a policy."
            : "A policy sets which libraries to read from and what to update in each destination."}
        >
          {#snippet actions()}{#if directory.sources.length < 2}<Button
                href={resolve("integrations/connections")}
                size="sm"
              >
                Manage connections<ArrowRight size={14} />
              </Button>{/if}{/snippet}
        </EmptyState>{/if}
    {/each}
  {/if}
</section>
