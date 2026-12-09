<script lang="ts">
  /** The Collections page (#416): a Requester's own collections, or for Editors and Admins
   * their own, everyone's or one user's with its owner (#422), most recently active first,
   * with their labels, and New collection. Filtered by labels (all of them), with the totals
   * of the matching collections, broken down by owner for everyone. */
  import { goto } from "$app/navigation";
  import {
    type CollectionBody,
    type CollectionQuery,
    createCollection,
    type FilteredTotals,
    listCollections,
    listCollectionTotals,
    type CollectionRow,
  } from "#lib/api/collections.ts";
  import { describeError } from "#lib/api/errors.ts";
  import { session } from "#lib/auth/session.svelte.ts";
  import CollectionForm from "#lib/components/collections/CollectionForm.svelte";
  import CollectionTotals from "#lib/components/collections/CollectionTotals.svelte";
  import LabelFilter from "#lib/components/collections/LabelFilter.svelte";
  import OwnerFilter from "#lib/components/collections/OwnerFilter.svelte";
  import OwnerTotals from "#lib/components/collections/OwnerTotals.svelte";
  import { seesEveryCollection } from "#lib/collections/access.ts";
  import { shortDate } from "#lib/format.ts";

  const seesAll = $derived(seesEveryCollection(session.user));

  let labels = $state<string[]>([]);
  // Editors and Admins start at their own; a Requester's are always their own.
  let owner = $state<NonNullable<CollectionQuery["owner"]>>("me");
  const query = $derived<CollectionQuery>(
    seesAll ? { labels: [...labels], owner } : { labels: [...labels] },
  );

  let collections = $state<CollectionRow[] | null>(null);
  let totals = $state<FilteredTotals | null>(null);
  let failure = $state<string | null>(null);
  // Totals that didn't load leave the list there without them.
  let totalsFailure = $state<string | null>(null);
  let creating = $state(false);

  $effect(() => {
    const controller = new AbortController();
    const wanted = query;
    listCollections(controller.signal, wanted).then(
      (rows) => {
        collections = rows;
        failure = null;
      },
      (error) => {
        if (!controller.signal.aborted) failure = describeError(error);
      },
    );
    listCollectionTotals(wanted, controller.signal).then(
      (found) => {
        totals = found;
        totalsFailure = null;
      },
      (error) => {
        if (controller.signal.aborted) return;
        totals = null;
        totalsFailure = describeError(error);
      },
    );
    return () => controller.abort();
  });

  const whose = $derived(
    !seesAll || owner === "me"
      ? "Your collections."
      : owner === "everyone"
        ? "Collections from everyone."
        : "One person's collections.",
  );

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
      <p>{whose} Most recently active first.</p>
    </div>
    {#if !creating}
      <button type="button" class="primary" onclick={() => (creating = true)}>New collection</button
      >
    {/if}
  </div>

  {#if creating}
    <CollectionForm submitLabel="Create" onsave={create} oncancel={() => (creating = false)} />
  {/if}

  <div class="filters">
    <LabelFilter bind:labels />
    {#if seesAll}<OwnerFilter bind:owner />{/if}
  </div>

  {#if failure}
    <p role="alert" class="error">{failure}</p>
  {:else if !collections}
    <p class="muted">Loading…</p>
  {:else if collections.length === 0 && labels.length > 0}
    <section class="card empty">
      <p class="muted">No collections have every one of these labels.</p>
    </section>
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
    {#if totals}
      <section class="card">
        <CollectionTotals totals={totals.totals} />
        {#if totals.owners.length > 0}<OwnerTotals owners={totals.owners} />{/if}
      </section>
    {:else if totalsFailure}
      <p class="muted">The totals didn't load: {totalsFailure}</p>
    {/if}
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

  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 16px;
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
