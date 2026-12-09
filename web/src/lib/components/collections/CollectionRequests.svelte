<script lang="ts">
  /** A collection's requests with their status and filament cost (#417), the last put in
   * first. The owner sees other people's requests too, linked only for those who may open
   * them. */
  import type { CollectionRequest } from "#lib/api/collections.ts";
  import StatusChip from "#lib/components/requests/StatusChip.svelte";
  import FilamentCost from "#lib/components/stats/FilamentCost.svelte";

  let { requests }: { requests: CollectionRequest[] } = $props();
</script>

<section class="card sect" aria-labelledby="h-requests">
  <h2 id="h-requests">Requests</h2>
  {#if requests.length}
    <ul class="rows" aria-label="Requests in this collection">
      {#each requests as request (request.id)}
        <li>
          <span class="title">
            {#if request.can_open}
              <a href="/requests/{request.id}">{request.title}</a>
            {:else}
              {request.title}
            {/if}
            <span class="muted">· {request.requester}</span>
          </span>
          <span class="end">
            {#if request.filament_cost}<FilamentCost cost={request.filament_cost} />{/if}
            <StatusChip status={request.status} />
          </span>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="muted">No requests yet. Put one in from its request form or its page.</p>
  {/if}
</section>

<style>
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 0;
  }

  li + li {
    border-top: 1px solid var(--line);
  }

  .end {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 8px 12px;
  }

  .title {
    overflow-wrap: anywhere;
  }
</style>
