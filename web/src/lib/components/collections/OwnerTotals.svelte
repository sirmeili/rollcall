<script lang="ts">
  /** Everyone's totals on the Collections page broken down by owner (#422): each owner's
   * grams used and filament cost, No owner for collections whose owner's account is
   * deleted. */
  import type { OwnerTotals } from "#lib/api/collections.ts";
  import { totalCostText } from "#lib/collections/totals.ts";
  import { gramsText } from "#lib/stats.ts";

  let { owners }: { owners: OwnerTotals[] } = $props();
</script>

<h2>By owner</h2>
<div class="tablebox">
  <table aria-label="Totals by owner">
    <thead>
      <tr>
        <th scope="col">Owner</th>
        <th scope="col">Grams used</th>
        <th scope="col">Filament cost</th>
      </tr>
    </thead>
    <tbody>
      {#each owners as { owner, totals } (owner?.id ?? "none")}
        <tr>
          <th scope="row">{owner?.username ?? "No owner"}</th>
          <td class="mono">{gramsText(totals.total)}</td>
          <td class="mono">{totalCostText(totals.total)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  h2 {
    margin: 0 0 10px;
    font-size: 16px;
  }

  th[scope="row"] {
    text-align: left;
    font-weight: 500;
  }
</style>
