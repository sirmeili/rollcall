<script lang="ts">
  /** Grams used and filament cost of a collection (#420), or of several together: the print
   * jobs put in directly, its requests' print jobs, and the total. "about" while a spool is
   * still Open; "at least" when some print jobs have no price. */
  import type { CollectionTotals } from "#lib/api/collections.ts";
  import { totalCostText } from "#lib/collections/totals.ts";
  import { gramsText, STATS_NOTE } from "#lib/stats.ts";

  interface Props {
    totals: CollectionTotals;
  }

  let { totals }: Props = $props();

  const rows = $derived([
    { heading: "Print jobs put in directly", part: totals.direct },
    { heading: "Requests' print jobs", part: totals.requests },
    { heading: "Total", part: totals.total },
  ]);
</script>

<h2>Totals</h2>
<div class="tablebox">
  <table aria-label="Totals">
    <thead>
      <tr>
        <td></td>
        <th scope="col">Grams used</th>
        <th scope="col">Filament cost</th>
      </tr>
    </thead>
    <tbody>
      {#each rows as { heading, part } (heading)}
        <tr class:total={heading === "Total"}>
          <th scope="row">{heading}</th>
          <td class="mono">{gramsText(part)}</td>
          <td class="mono">{totalCostText(part)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>
<p class="muted note">{STATS_NOTE}</p>

<style>
  h2 {
    margin: 0 0 10px;
    font-size: 16px;
  }

  th[scope="row"] {
    text-align: left;
    font-weight: 500;
  }

  .total th,
  .total td {
    font-weight: 700;
  }

  .note {
    margin: 8px 0 0;
    font-size: 13px;
  }
</style>
