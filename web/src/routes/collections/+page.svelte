<script lang="ts">
  /** The Collections page (#416): a Requester's own collections, or every collection with
   * its owner for Editors and Admins, most recently active first, with their labels, and New
   * collection. */
  import { goto } from "$app/navigation";
  import {
    type CollectionBody,
    createCollection,
    listCollections,
    type CollectionRow,
  } from "#lib/api/collections.ts";
  import { describeError } from "#lib/api/errors.ts";
  import { session } from "#lib/auth/session.svelte.ts";
  import CollectionForm from "#lib/components/collections/CollectionForm.svelte";
  import { seesEveryCollection } from "#lib/collections/access.ts";
  import { shortDate } from "#lib/format.ts";

  const seesAll = $derived(seesEveryCollection(session.user));

  let collections = $state<CollectionRow[] | null>(null);
  let failure = $state<string | null>(null);
  let creating = $state(false);

  $effect(() => {
    const controller = new AbortController();
    listCollections(controller.signal).then(
      (rows) => (collections = rows),
      (error) => {
        if (!controller.signal.aborted) failure = describeError(error);
      },
    );
    return () => controller.abort();
  });

  async function create(body: CollectionBody): Promise<void> {
    const made = await createCollection(body);
    await goto(`/collections/${made.id}`);
  }
</script>

<svelte:head><title>Collections · RollCall</title></svelte:head>

<div class="page">
  <div class="pagehead">
    <div>
      <h1>Collections</h1>
      <p>
        {seesAll ? "Collections from everyone." : "Your collections."} Most recently active first.
      </p>
    </div>
    {#if !creating}
      <button type="button" class="primary" onclick={() => (creating = true)}>New collection</button
      >
    {/if}
  </div>

  {#if creating}
    <CollectionForm submitLabel="Create" onsave={create} oncancel={() => (creating = false)} />
  {/if}

  {#if failure}
    <p role="alert" class="error">{failure}</p>
  {:else if !collections}
    <p class="muted">Loading…</p>
  {:else if collections.length === 0}
    <section class="card empty">
      <h2>No collections yet</h2>
      <p class="muted">
        A collection groups print work that belongs together, such as the test prints for a new
        design, or everything printed for one person.
      </p>
    </section>
  {:else}
    <ul class="card rows" aria-label="Collections">
      {#each collections as collection (collection.id)}
        <li>
          <div class="named">
            <a href="/collections/{collection.id}">{collection.name}</a>
            {#if collection.labels.length > 0}
              <ul class="labels" aria-label="Labels">
                {#each collection.labels as label (label)}<li>{label}</li>{/each}
              </ul>
            {/if}
          </div>
          <span class="muted meta">
            {#if seesAll}
              {#if collection.owner}<span>{collection.owner.username}</span>{:else}<span
                  >No owner</span
                >{/if} ·
            {/if}
            Active {shortDate(collection.last_activity)}
          </span>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
    gap: 0;
  }

  .rows li {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: baseline;
    gap: 4px 16px;
    padding: 14px 20px;
    border-bottom: 1px solid var(--line);
  }

  .rows li:last-child {
    border-bottom: none;
  }

  .rows a {
    font-weight: 600;
  }

  .named {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 8px;
  }

  .labels {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .rows .labels li {
    font-size: 12px;
    font-weight: 600;
    padding: 1px 8px;
    border: none;
    border-radius: 999px;
    background: var(--chip);
  }

  .meta {
    font-size: 14px;
  }

  .empty {
    align-items: center;
    text-align: center;
    padding: 56px 24px;
  }

  .empty h2,
  .empty p {
    margin: 0;
    max-width: 460px;
  }
</style>
