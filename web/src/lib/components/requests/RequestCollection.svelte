<script lang="ts">
  /** The collection a request is in (#417): its name, a link only for those who may open the
   * collection (its owner, Editors and Admins). Its requester, Editors and Admins put it in
   * one, move it or take it out. */
  import { Action, describeProblems } from "#lib/action.svelte.ts";
  import { setRequestCollection, type PrintRequest } from "#lib/api/requests.ts";
  import CollectionField from "#lib/components/collections/CollectionField.svelte";
  import type { CollectionChoice } from "#lib/requests/form.ts";

  interface Props {
    request: PrintRequest;
    onchange: (changed: PrintRequest) => void;
  }

  let { request, onchange }: Props = $props();

  // The collection being chosen while changing; undefined otherwise.
  let choosing = $state<CollectionChoice | null | undefined>(undefined);
  const saving = new Action(describeProblems);

  function start(): void {
    const found = request.collection;
    choosing = found ? { id: found.id, name: found.name } : null;
  }

  function save(event: SubmitEvent): void {
    event.preventDefault();
    const chosen = choosing?.id ?? null;
    void saving
      .run(async () => onchange(await setRequestCollection(request.id, chosen)))
      .then((done) => {
        if (done) choosing = undefined;
      });
  }
</script>

<section class="card sect" aria-labelledby="h-collection">
  <h2 id="h-collection">Collection</h2>
  {#if choosing === undefined}
    <p class="current">
      {#if !request.collection}
        <span class="muted">In no collection</span>
      {:else if request.collection.can_open}
        <a href="/collections/{request.collection.id}">{request.collection.name}</a>
      {:else}
        <span>{request.collection.name}</span>
      {/if}
    </p>
    {#if request.can_change_collection}
      <button type="button" class="small" onclick={start}
        >{request.collection ? "Change collection" : "Put in a collection"}</button
      >
    {/if}
  {:else}
    <form class="choose" onsubmit={save}>
      <CollectionField bind:value={choosing} />
      {#if saving.failure}<p role="alert" class="error">{saving.failure}</p>{/if}
      <div class="actions">
        <button type="submit" class="small primary" disabled={saving.busy}>Save collection</button>
        <button
          type="button"
          class="small"
          disabled={saving.busy}
          onclick={() => (choosing = undefined)}>Cancel</button
        >
      </div>
    </form>
  {/if}
</section>

<style>
  .current {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .choose {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
