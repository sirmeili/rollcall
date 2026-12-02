<script lang="ts">
  import type { OpenDuration, OpenNowSpool } from "#lib/api/stats.ts";
  import Ring from "#lib/components/ui/Ring.svelte";
  import { shortDate } from "#lib/format.ts";
  import { daysText } from "#lib/stats.ts";

  /** How long spools stay open (#384): each product's median days from Opened to Empty, and
   * the spools Open now, oldest first, to help pick which need drying. */
  interface Props {
    durations: OpenDuration[];
    openNow: OpenNowSpool[];
  }

  let { durations, openNow }: Props = $props();
</script>

<section class="stack" aria-labelledby="open-durations">
  <h2 id="open-durations">How long spools stay open</h2>

  {#if durations.length === 0}
    <p class="muted">No spools were emptied in this range.</p>
  {:else}
    <div class="tablebox">
      <table aria-label="Median days open by product">
        <thead>
          <tr>
            <th scope="col">Product</th>
            <th scope="col">Median, Opened to Empty</th>
            <th scope="col">Spools</th>
          </tr>
        </thead>
        <tbody>
          {#each durations as row (row.product.id)}
            <tr>
              <td>
                <span class="prod">
                  <Ring rgba={row.product.color_rgba} size="sm" />
                  <span class="name">{row.product.display_name}</span>
                </span>
              </td>
              <td class="mono">{daysText(row.median_days)}</td>
              <td class="mono">{row.spools}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}

  <h3>Open now</h3>
  {#if openNow.length === 0}
    <p class="muted">No spools are open.</p>
  {:else}
    <div class="tablebox">
      <table aria-label="Spools open now">
        <thead>
          <tr>
            <th scope="col">Spool</th>
            <th scope="col">Location</th>
            <th scope="col">Opened</th>
            <th scope="col">Days open</th>
          </tr>
        </thead>
        <tbody>
          {#each openNow as spool (spool.spool_id)}
            <tr>
              <td>
                <a class="prod" href="/spools/{spool.spool_id}">
                  <Ring rgba={spool.product.color_rgba} size="sm" />
                  <span>
                    <span class="name">{spool.product.display_name}</span>
                    <span class="sub mono">#{spool.spool_id}</span>
                  </span>
                </a>
              </td>
              <td>{spool.location ?? "—"}</td>
              <td class="date">{shortDate(spool.opened_at)}</td>
              <td class="mono">{daysText(spool.days_open)}</td>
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

  h2,
  h3 {
    margin: 0;
  }

  .prod {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 44px;
  }

  .name {
    display: block;
    font-family: var(--font-head);
    font-weight: 600;
    font-size: 15px;
  }

  .sub {
    display: block;
    font-size: 12px;
    color: var(--muted);
  }

  .date {
    font-family: var(--font-mono);
    font-size: 13px;
    color: var(--muted);
    white-space: nowrap;
  }
</style>
