<script lang="ts">
  import type { GroupUse, ProductUse } from "#lib/api/stats.ts";
  import Ring from "#lib/components/ui/Ring.svelte";
  import { costText, gramsText } from "#lib/stats.ts";

  /** Use by product (#382): grams used and filament cost over the range, per product, or
   * grouped by filament line (a product with no known line under its material) or material. */
  interface Props {
    products: ProductUse[];
    lines: GroupUse[];
    materials: GroupUse[];
  }

  let { products, lines, materials }: Props = $props();

  type By = "product" | "line" | "material";

  const BY: readonly { value: By; label: string; table: string }[] = [
    { value: "product", label: "Product", table: "Use by product" },
    { value: "line", label: "Filament line", table: "Use by filament line" },
    { value: "material", label: "Material", table: "Use by material" },
  ];

  let by = $state<By>("product");

  const chosen = $derived(BY.find((option) => option.value === by) ?? BY[0]);
  const groups = $derived(by === "line" ? lines : materials);
</script>

<section class="stack" aria-labelledby="use-by-product">
  <h2 id="use-by-product">Use by product</h2>

  <div class="toolbar chips" role="group" aria-label="Group use by">
    {#each BY as option (option.value)}
      <button
        type="button"
        class="chip"
        aria-pressed={by === option.value}
        onclick={() => (by = option.value)}>{option.label}</button
      >
    {/each}
  </div>

  {#if products.length === 0}
    <p class="muted">No product was used in this range.</p>
  {:else}
    <div class="tablebox">
      <table aria-label={chosen.table}>
        <thead>
          <tr>
            <th scope="col">{chosen.label}</th>
            <th scope="col">Grams used</th>
            <th scope="col">Filament cost</th>
          </tr>
        </thead>
        <tbody>
          {#if by === "product"}
            {#each products as row (row.product.id)}
              <tr>
                <td>
                  <span class="prod">
                    <Ring rgba={row.product.color_rgba} size="sm" />
                    <span class="name">{row.product.display_name}</span>
                  </span>
                </td>
                <td class="mono">{gramsText(row.grams_used)}</td>
                <td class="mono">{costText(row.filament_cost)}</td>
              </tr>
            {/each}
          {:else}
            {#each groups as row (row.name)}
              <tr>
                <td class="name">{row.name}</td>
                <td class="mono">{gramsText(row.grams_used)}</td>
                <td class="mono">{costText(row.filament_cost)}</td>
              </tr>
            {/each}
          {/if}
        </tbody>
      </table>
    </div>
  {/if}
</section>

<style>
  .stack {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  h2 {
    margin: 0;
  }

  .chips {
    gap: 8px;
  }

  .prod {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 44px;
  }

  .name {
    font-family: var(--font-head);
    font-weight: 600;
    font-size: 15px;
  }
</style>
