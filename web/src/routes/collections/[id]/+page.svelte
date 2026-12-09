<script lang="ts">
  /** A collection's page (#416): its name, owner, description and labels (#421), and the
   * print jobs put in it directly (#419), and its totals (#420). Its owner, Editors and Admins edit, label and delete
   * it, deleting after a second click that counts what it holds; Editors and Admins change its
   * owner. */
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { Action } from "#lib/action.svelte.ts";
  import {
    type Collection,
    type CollectionBody,
    deleteCollection,
    editCollection,
    getCollection,
  } from "#lib/api/collections.ts";
  import { describeError } from "#lib/api/errors.ts";
  import { deleteQuestion } from "#lib/collections/contents.ts";
  import CollectionForm from "#lib/components/collections/CollectionForm.svelte";
  import CollectionLabels from "#lib/components/collections/CollectionLabels.svelte";
  import CollectionOwner from "#lib/components/collections/CollectionOwner.svelte";
  import CollectionRequests from "#lib/components/collections/CollectionRequests.svelte";
  import CollectionPrintJobs from "#lib/components/collections/CollectionPrintJobs.svelte";
  import CollectionTotals from "#lib/components/collections/CollectionTotals.svelte";
  import "#lib/requests/requests.css";

  const id = $derived(Number(page.params.id));

  let collection = $state<Collection | null>(null);
  let failure = $state<string | null>(null);
  let editing = $state(false);
  let confirmingDelete = $state(false);
  const deleting = new Action();

  $effect(() => {
    getCollection(id).then(
      (found) => (collection = found),
      (error) => (failure = describeError(error)),
    );
  });

  async function save(found: Collection, body: CollectionBody): Promise<void> {
    collection = await editCollection(found.id, body);
    editing = false;
  }

  async function remove(found: Collection): Promise<void> {
    const deleted = await deleting.run(() => deleteCollection(found.id));
    if (deleted) await goto("/collections", { replaceState: true });
  }
</script>

<svelte:head><title>{collection ? collection.name : "Collection"} · RollCall</title></svelte:head>

<div class="req-page">
  <a class="req-back" href="/collections">
    <svg
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="2.2"
      aria-hidden="true"><path d="m15 18-6-6 6-6"></path></svg
    >
    Collections
  </a>

  {#if failure}
    <p role="alert" class="error">{failure}</p>
  {:else if !collection}
    <p class="muted">Loading…</p>
  {:else}
    {@const found = collection}
    {#if editing}
      <CollectionForm
        initial={{ name: found.name, description: found.description }}
        submitLabel="Save"
        onsave={(body) => save(found, body)}
        oncancel={() => (editing = false)}
      />
    {:else}
      <div class="pagehead">
        <div>
          <h1>{found.name}</h1>
          {#if found.description}<p class="description">{found.description}</p>{/if}
        </div>
        {#if found.can_edit}
          <div class="actions">
            <button type="button" onclick={() => (editing = true)}>Edit</button>
            <button type="button" class="danger" onclick={() => (confirmingDelete = true)}
              >Delete</button
            >
          </div>
        {/if}
      </div>
    {/if}

    {#if confirmingDelete}
      <section class="card confirm">
        <p>{deleteQuestion(found)}</p>
        {#if deleting.failure}<p role="alert" class="error">{deleting.failure}</p>{/if}
        <div class="actions">
          <button
            type="button"
            class="danger"
            disabled={deleting.busy}
            onclick={() => void remove(found)}>Delete collection</button
          >
          <button type="button" disabled={deleting.busy} onclick={() => (confirmingDelete = false)}
            >Cancel</button
          >
        </div>
      </section>
    {/if}

    {#if found.can_edit || found.labels.length > 0}
      <section class="card">
        <CollectionLabels collection={found} onchanged={(changed) => (collection = changed)} />
      </section>
    {/if}

    <section class="card">
      <CollectionOwner collection={found} onchanged={(changed) => (collection = changed)} />
    </section>

    <section class="card">
      <CollectionTotals totals={found.totals} />
    </section>

    <CollectionRequests requests={found.requests} />
    <section class="card">
      <CollectionPrintJobs jobs={found.print_jobs} />
    </section>
  {/if}
</div>

<style>
  .description {
    white-space: pre-line;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .confirm p {
    margin: 0;
  }
</style>
