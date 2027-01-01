<script lang="ts">
import PackagePlus from "@lucide/svelte/icons/package-plus";
import Plug from "@lucide/svelte/icons/plug";
import Tags from "@lucide/svelte/icons/tags";
import { Button, IconButton, MetadataGrid, SectionHeading } from "@trakkin/svelte";
import type { ProviderSourceResponse } from "#/lib/api/generated/client.ts";
import DirectoryRow from "#/lib/components/DirectoryRow.svelte";
import { publishedId, sourceLabel } from "#/lib/presentation/providers.ts";

type Props = {
  provider: ProviderSourceResponse["availableProviders"][number];
  source: ProviderSourceResponse;
  onreview: (version: string) => void;
};

let { provider, source, onreview }: Props = $props();

const name = $derived(publishedId(provider.providerId));
</script>

<DirectoryRow
  inline
  {name}
  title={provider.providerId}
  detailsLabel={`Releases for ${name}`}
  icon={Plug}
  status={{ label: "Available", tone: "info" }}
>
  {#snippet metadata()}
    <span class="shrink-0 font-mono">{provider.versions[0] ? `v${provider.versions[0]}` : "No releases"}</span>
    <span aria-hidden="true">&middot;</span>
    <span
      class="truncate"
      title={source.repositoryUrl}
    >
      {sourceLabel(source)}
    </span>
  {/snippet}
  {#snippet actions()}
    <IconButton
      size="sm"
      variant="success"
      label={`Install ${name}`}
      title="Install provider"
      icon={PackagePlus}
      disabled={!provider.versions.length}
      onclick={() => onreview("")}
    />
  {/snippet}
  {#snippet details()}
    <MetadataGrid
      items={[
        ["Provider ID", provider.providerId, true],
        ["Source", source.repositoryUrl],
      ]}
    />
    <SectionHeading
      level={4}
      icon={Tags}
    >
      Available versions
    </SectionHeading>
    <div class="control-group flex-wrap">
      {#each provider.versions as version (version)}
        <Button
          size="xs"
          title={`Preview v${version}`}
          onclick={() => onreview(version)}
        >
          v{version}
        </Button>
      {:else}
        <span class="text-meta text-text-muted">No releases listed</span>
      {/each}
    </div>
  {/snippet}
</DirectoryRow>
