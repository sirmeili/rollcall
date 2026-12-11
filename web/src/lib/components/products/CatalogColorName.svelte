<script lang="ts">
  /** A product's catalog color on its collapsed row: its swatch and name, "Not linked", or
   * that the catalog has dropped it. */
  import type { CatalogLink } from "#lib/api/types.ts";
  import { linkName } from "#lib/catalog-links.ts";
  import Ring from "#lib/components/ui/Ring.svelte";

  interface Props {
    link: CatalogLink | null;
  }

  let { link }: Props = $props();
</script>

{#if !link}
  <span class="muted">Not linked</span>
{:else if !link.in_catalog}
  <span class="badge-low">No longer in the catalog</span>
{:else}
  {#if link.hexes}<Ring rgba="{link.hexes[0]}FF" size="sm" />{/if}
  <span class="n">{linkName(link.line, link.name)}</span>
{/if}

<style>
  .n {
    font-weight: 600;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
