<script lang="ts">
  /** The Requests page's collection filter (#418): the collections the signed-in person can
   * see, their own or every one with its owner for Editors and Admins. Nothing shows for
   * anyone who can't use collections, has none, or whose collections couldn't be loaded:
   * the list is still there without it. */
  import { listCollections, type CollectionRow } from "#lib/api/collections.ts";
  import { session } from "#lib/auth/session.svelte.ts";
  import { canCollect, seesEveryCollection } from "#lib/collections/access.ts";

  /** The chosen collection's ID; undefined for every collection. */
  let { value = $bindable() }: { value: number | undefined } = $props();

  const allowed = $derived(canCollect(session.user));
  const showOwner = $derived(seesEveryCollection(session.user));
  let collections = $state<CollectionRow[]>([]);

  $effect(() => {
    if (!allowed) return;
    const stop = new AbortController();
    listCollections({}, stop.signal).then(
      (found) => (collections = found),
      () => (collections = []),
    );
    return () => stop.abort();
  });

  function label(row: CollectionRow): string {
    return showOwner ? `${row.name} · ${row.owner?.username ?? "No owner"}` : row.name;
  }

  function choose(event: Event & { currentTarget: HTMLSelectElement }): void {
    const chosen = event.currentTarget.value;
    value = chosen === "" ? undefined : Number(chosen);
  }
</script>

{#if allowed && collections.length > 0}
  <label class="collection">
    Collection
    <select value={value === undefined ? "" : String(value)} onchange={choose}>
      <option value="">All collections</option>
      {#each collections as row (row.id)}
        <option value={String(row.id)}>{label(row)}</option>
      {/each}
    </select>
  </label>
{/if}

<style>
  .collection {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 14px;
    font-weight: 600;
    color: var(--muted);
  }

  .collection select {
    min-width: 160px;
    background: var(--surface);
  }
</style>
