<script lang="ts">
  /** A product's catalog color on its collapsed row: its swatch and name, or "Not linked". */
  import type { CatalogLink } from "#lib/api/types.ts";
  import { linkName } from "#lib/catalog-links.ts";
  import Ring from "#lib/components/ui/Ring.svelte";

  interface Props {
    link: CatalogLink | null;
  }

  let { link }: Props = $props();
</script>

{#if link}
  {#if link.hexes}<Ring rgba="{link.hexes[0]}FF" size="sm" />{/if}
  <span class="n">{linkName(link.line, link.name)}</span>
{:else}
  <span class="none">Not linked</span>
{/if}

<style>
  .n {
    font-weight: 600;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .none {
    color: var(--muted);
  }
</style>
