<script lang="ts">
  /** The cells of a product's collapsed row after its name: the spool count on a phone; over
   * phone width also its catalog color, its flags and its On order count. They sit in
   * ProductList's row grid, whose columns name them in its heading row. */
  import type { ProductSummary } from "#lib/api/types.ts";
  import { DROPPED_LABEL } from "#lib/catalog-links.ts";
  import CatalogColorName from "#lib/components/products/CatalogColorName.svelte";
  import { nearlyOutCount, spoolCount } from "#lib/products.ts";

  interface Props {
    item: ProductSummary;
    /** Over phone width: the catalog color, flags and On order show too. */
    wide: boolean;
  }

  let { item, wide }: Props = $props();
  const count = $derived(spoolCount(item));
  const nearly = $derived(nearlyOutCount(item));
  const link = $derived(item.product.catalog_link);
</script>

{#if wide}
  <span class="catalog"
    ><span class="sr-only">Catalog color:</span>{#if !link}<span class="muted">Not linked</span
      >{:else if !link.in_catalog}<span class="muted">{DROPPED_LABEL}</span>{:else}<CatalogColorName
        hex={link.hexes?.[0]}
        line={link.line}
        name={link.name}
      />{/if}</span
  >
  <span class="flags">
    {#if item.low_stock}<span class="badge-low">LOW</span>{/if}
    {#if nearly > 0}<span class="badge-low">{nearly} nearly out</span>{/if}
  </span>
{/if}
<span class="count mono" class:wide aria-label="{count} {count === 1 ? 'spool' : 'spools'}"
  >{count}</span
>
{#if wide}
  <span class="onorder mono" class:none={item.on_order === 0} aria-label="{item.on_order} on order"
    >{item.on_order}</span
  >
{/if}

<style>
  .count {
    font-size: 16px;
    font-weight: 700;
  }

  .count.wide,
  .onorder {
    text-align: center;
  }

  .catalog {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .flags {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .onorder {
    font-size: 16px;
    font-weight: 700;
  }

  .onorder.none {
    color: var(--muted);
  }

  /* Below 900px the catalog color and On order leave the row, as they leave ProductList's
     heading row and row grid at the same width; both are in the expanded row. */
  @media (max-width: 900px) {
    .catalog,
    .onorder {
      display: none;
    }
  }
</style>
