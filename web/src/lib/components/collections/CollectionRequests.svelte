<script lang="ts">
  /** A collection's requests with their status (#417), the last put in first. The owner
   * sees other people's requests too, by title and status, linked only for those who may
   * open them. */
  import type { CollectionRequest } from "#lib/api/collections.ts";
  import StatusChip from "#lib/components/requests/StatusChip.svelte";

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
          <StatusChip status={request.status} />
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

  .title {
    overflow-wrap: anywhere;
  }
</style>
