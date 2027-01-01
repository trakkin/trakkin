<script lang="ts">
import ExternalLink from "@lucide/svelte/icons/external-link";
import Plug from "@lucide/svelte/icons/plug";
import ShieldAlert from "@lucide/svelte/icons/shield-alert";
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import { Chip, Disclosure, MediaArtwork, MetadataGrid, Notice } from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import type {
  ProviderReleaseInspectionResponse as ProviderReleaseInspection,
  ProviderResponse,
  ProviderSourceResponse,
} from "#/lib/api/generated/client.ts";
import { iconImages } from "#/lib/presentation/artwork.ts";
import { formatBytes } from "#/lib/presentation/format.ts";
import { publishedId, providerName, sourceLabel } from "#/lib/presentation/providers.ts";
import ReleaseDigest from "#/routes/integrations/providers/ReleaseDigest.svelte";

type Props = {
  inspection: ProviderReleaseInspection;
  installed?: ProviderResponse;
  source?: ProviderSourceResponse;
  current?: boolean;
};

let { inspection, installed, source, current = false }: Props = $props();

const key = $derived(publishedId(inspection.providerId));
const name = $derived(providerName(inspection));
const matches = $derived(current && installed?.indexDigest === inspection.indexDigest);
const installedNote = $derived.by(() => {
  if (!installed) return;
  const origin = installed.publisher ? `Signed by ${installed.publisher}` : "Digest approved manually";
  if (!matches) return `v${installed.version} \u00b7 ${origin}`;
  return [
    `Installed ${formatTimestamp(installed.installedAt)}`,
    installed.platform,
    (inspection.verificationError || installed.publisher !== inspection.publisher) && origin,
  ]
    .filter(Boolean)
    .join(" \u00b7 ");
});
const links = $derived(
  [
    { label: "Source repository", href: inspection.repositoryUrl },
    { label: "Homepage", href: inspection.homepageUrl },
    { label: "Release notes", href: inspection.releaseNotesUrl },
    { label: "Documentation", href: inspection.documentationUrl },
  ].filter(({ href }) => href),
);
const metadata = $derived.by(() => {
  const items: [string, string][] = [];
  const distributor = inspection.distributor ?? inspection.maintainer?.name;
  if (inspection.publishedAt) items.push(["Published", formatTimestamp(inspection.publishedAt)]);
  if (distributor) items.push(["Distributor", distributor]);
  if (inspection.binarySize != null) items.push(["Binary size", formatBytes(inspection.binarySize)]);
  if (inspection.license) items.push(["License", inspection.license]);
  return items;
});
const incompatibility = $derived(
  inspection.compatibility === "compatible"
    ? undefined
    : inspection.compatibility === "unsupportedPlatform"
      ? `No binary for ${inspection.platform}.`
      : `This release requires provider protocol ${inspection.protocol}.`,
);
</script>

<section
  aria-label={`Release details for ${name} ${inspection.version}`}
  class="@container grid min-w-0 grid-cols-1 gap-3"
>
  <div class="flex min-w-0 items-start gap-2.5">
    {#if !current}
      <MediaArtwork
        shape="square"
        class="size-9 shrink-0"
        images={iconImages(inspection.icon)}
      >
        {#snippet placeholder()}
          <Plug
            aria-hidden="true"
            class="text-text-secondary"
            size={17}
            strokeWidth={1.7}
          />
        {/snippet}
      </MediaArtwork>
    {/if}
    <div class="min-w-0 space-y-1">
      <div class={["control-group flex-wrap", current ? "text-label" : "text-heading"]}>
        {#if current}<h4 class="font-semibold">Current release</h4>
        {:else}<h2 class="min-w-0 font-semibold wrap-anywhere text-text-primary">
            {name}
          </h2>{/if}
        <Chip size="inline">v{inspection.version}</Chip>
        {#if !incompatibility}<Chip
            size="inline"
            status
            tone="success"
          >
            Compatible
          </Chip>{/if}
      </div>
      {#if !current && source}
        <p class="text-meta wrap-anywhere text-text-muted">
          {#if name !== key}<span class="font-mono">{key}</span> &middot;
          {/if}{sourceLabel(source)}
        </p>
      {/if}
      {#if inspection.description}<p class="text-label leading-5 wrap-anywhere text-text-secondary">
          {inspection.description}
        </p>{/if}
    </div>
  </div>

  <div class="flex items-start gap-2.5 rounded-panel border border-border-subtle bg-surface-raised/50 p-3 text-label">
    {#if inspection.publisher && !inspection.verificationError}
      <ShieldCheck
        size={16}
        class="mt-px shrink-0 text-success"
        aria-hidden="true"
      />
    {:else}
      <ShieldAlert
        size={16}
        class="mt-px shrink-0 text-warning"
        aria-hidden="true"
      />
    {/if}
    <div class="min-w-0 space-y-1 wrap-anywhere">
      {#if inspection.verificationError}<p
          role="alert"
          class="text-danger"
        >
          {inspection.verificationError}
        </p>
      {:else if inspection.publisher}<p class="text-success">Verified publisher: {inspection.publisher}</p>
      {:else}<p class="text-warning">
          Publisher not verified. {matches
            ? "Digest approved manually."
            : "Your approval covers only the digest shown below."}
        </p>{/if}
      {#if !matches}
        <p class="text-meta leading-4.5 text-warning">
          This provider runs with the same permissions as Trakkin and can access your connection credentials.
        </p>
      {/if}
    </div>
  </div>

  {#if incompatibility}
    <Notice tone="warning">{incompatibility}</Notice>
  {/if}

  {#if metadata.length}
    <MetadataGrid
      items={metadata}
      bordered={metadata.length === 4}
    />
  {/if}

  {#if current && !matches}
    <Notice tone="warning">The source now publishes a different digest for this version.</Notice>
  {/if}
  <div class="min-w-0 divide-y divide-border-subtle rounded-panel border border-border-subtle bg-surface-raised/30">
    {#if installed}
      <ReleaseDigest
        label="Installed digest"
        value={installed.indexDigest}
        note={installedNote}
      />
    {/if}
    {#if !matches}<ReleaseDigest
        label="Release digest"
        value={inspection.indexDigest}
      />{/if}
  </div>

  <Disclosure
    label="Technical details"
    class="rounded-panel border border-border-subtle p-3"
  >
    <dl class="mt-3 grid gap-3 border-t border-border-subtle pt-3 text-label wrap-anywhere @md:grid-cols-2">
      <div class="col-span-full">
        <dt class="text-meta text-text-muted">Provider ID</dt>
        <dd class="mt-0.5 font-mono text-meta text-text-secondary">{inspection.providerId}</dd>
      </div>
      <div>
        <dt class="text-meta text-text-muted">Target platform</dt>
        <dd class="mt-0.5 font-mono text-text-secondary">{inspection.platform}</dd>
      </div>
      <div>
        <dt class="text-meta text-text-muted">Available platforms</dt>
        <dd class="mt-0.5 font-mono text-text-secondary">{inspection.platforms.join(", ")}</dd>
      </div>
      {#if current && installed}
        <div class="col-span-full">
          <dt class="text-meta text-text-muted">Installed binary digest</dt>
          <dd class="mt-0.5 break-all font-mono text-meta text-text-secondary">{installed.binaryDigest}</dd>
        </div>
      {/if}
      <div>
        <dt class="text-meta text-text-muted">Provider protocol</dt>
        <dd class="mt-0.5 text-label text-text-secondary">{inspection.protocol}</dd>
      </div>
      {#if inspection.revision}
        <div class="col-span-full">
          <dt class="text-meta text-text-muted">Revision</dt>
          <dd class="mt-0.5 break-all font-mono text-meta text-text-secondary">{inspection.revision}</dd>
        </div>
      {/if}
    </dl>
  </Disclosure>

  {#if links.length}
    <div class="flex min-w-0 flex-wrap gap-x-4 gap-y-2 pt-1 text-label">
      {#each links as link (link.label)}
        <a
          class="inline-flex items-center gap-1 text-accent hover:underline"
          href={link.href}
          rel="noopener noreferrer"
          target="_blank"
        >
          {link.label}
          <ExternalLink
            aria-hidden="true"
            size={13}
          />
        </a>
      {/each}
    </div>
  {/if}
</section>
