<script lang="ts">
  import type { PersonUse } from "#lib/api/stats.ts";
  import { costText, gramsText } from "#lib/stats.ts";

  /** Each person's use (#383): grams used and filament cost over the range, per person, with
   * Unassigned (jobs linked to no request and given no person) as its own row. */
  interface Props {
    people: PersonUse[];
  }

  let { people }: Props = $props();
</script>

<section class="stack" aria-labelledby="use-by-person">
  <h2 id="use-by-person">Each person's use</h2>

  {#if people.length === 0}
    <p class="muted">Nobody used filament in this range.</p>
  {:else}
    <div class="tablebox">
      <table aria-label="Each person's use">
        <thead>
          <tr>
            <th scope="col">Person</th>
            <th scope="col">Grams used</th>
            <th scope="col">Filament cost</th>
          </tr>
        </thead>
        <tbody>
          {#each people as row (row.person?.id ?? "unassigned")}
            <tr>
              <td class="name" class:muted={row.person === null}>
                {row.person?.username ?? "Unassigned"}
              </td>
              <td class="mono">{gramsText(row.grams_used)}</td>
              <td class="mono">{costText(row.filament_cost)}</td>
            </tr>
          {/each}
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

  .name {
    font-family: var(--font-head);
    font-weight: 600;
    font-size: 15px;
  }
</style>
