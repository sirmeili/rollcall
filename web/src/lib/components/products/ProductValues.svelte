<script lang="ts">
  /** A product's values, read-only, in its expanded row on a phone: what the Products table
   * shows in its columns, one per line. Editors open the Catalog color dialog from its
   * catalog color. */
  import type { ProductSummary } from "#lib/api/types.ts";
  import CatalogColorCell from "#lib/components/products/CatalogColorCell.svelte";
  import { formatPrice } from "#lib/money.ts";
  import { onOrderCell, sourceText } from "#lib/products.ts";

  interface Props {
    item: ProductSummary;
    /** Opens the Catalog color dialog; absent for Viewers. */
    onopen?: (opener: HTMLElement) => void;
  }

  let { item, onopen }: Props = $props();
  const product = $derived(item.product);
</script>

<dl>
  <dt>Display name</dt>
  <dd class="name">{product.display_name}</dd>
  <dt>Low at ≤ (sealed)</dt>
  <dd class="mono">{product.low_stock_threshold || "off"}</dd>
  <dt>Nearly out at ≤</dt>
  <dd class="mono">{product.nearly_out_pct}%</dd>
  <dt>Almost gone at ≤</dt>
  <dd class="mono">{product.almost_gone_pct ? `${product.almost_gone_pct}%` : "off"}</dd>
  <dt>Default price</dt>
  {#if product.default_price_minor === null}
    <dd class="muted">—</dd>
  {:else}
    <dd class="mono">{formatPrice(product.default_price_minor)}</dd>
  {/if}
  <dt>On order</dt>
  <dd class="mono" class:muted={item.on_order === 0}>{onOrderCell(item)}</dd>
  <dt>Source</dt>
  <dd>{sourceText(product)}</dd>
  <dt>Catalog color</dt>
  <dd>
    <CatalogColorCell
      productName={product.display_name}
      link={product.catalog_link}
      staged={undefined}
      stagedEntry={undefined}
      {onopen}
    />
  </dd>
</dl>

<style>
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 6px 14px;
    margin: 0;
    font-size: 14px;
    align-items: center;
  }

  dt {
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .name {
    font-family: var(--font-head);
    font-weight: 600;
  }
</style>
