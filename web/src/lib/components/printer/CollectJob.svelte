<script lang="ts">
  /** Putting a print job that no request asked for in a collection (#419), for Editors and
   * Admins on the Printer page: put it in one, move it to another or take it out. Each
   * collection is named with its owner, whose use the job then is. A refused change says
   * why. */
  import { Action } from "#lib/action.svelte.ts";
  import {
    type CollectionRow,
    listCollections,
    putPrintJobIn,
    takePrintJobOut,
  } from "#lib/api/collections.ts";
  import type { JobCollection } from "#lib/api/print-jobs.ts";

  interface Props {
    jobId: number;
    /** The collection it is in, if any. */
    collection: JobCollection | null;
    /** After it was put in, moved or taken out. */
    onchanged: () => void;
  }

  let { jobId, collection, onchanged }: Props = $props();

  // The collections to choose from while choosing; null otherwise.
  let choices = $state<CollectionRow[] | null>(null);
  let chosen = $state<number | null>(null);
  const changing = new Action();

  async function start(): Promise<void> {
    chosen = null;
    await changing.run(async () => {
      const found = await listCollections();
      choices = found.filter((c) => c.id !== collection?.id);
    });
  }

  async function change(run: () => Promise<unknown>): Promise<void> {
    await changing.run(async () => {
      await run();
      choices = null;
      onchanged();
    });
  }

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    const to = chosen;
    if (to !== null) void change(() => putPrintJobIn(to, jobId));
  }
</script>

{#if choices === null}
  <button type="button" class="small" disabled={changing.busy} onclick={() => void start()}
    >{collection ? "Move to another collection" : "Put in collection"}</button
  >
  {#if collection}
    {@const from = collection}
    <button
      type="button"
      class="small"
      disabled={changing.busy}
      onclick={() => void change(() => takePrintJobOut(from.id, jobId))}
      >Take out of collection</button
    >
  {/if}
{:else}
  <form class="choose" onsubmit={submit}>
    <select aria-label="Collection" bind:value={chosen} required>
      <option value={null} disabled>Choose a collection</option>
      {#each choices as choice (choice.id)}
        <option value={choice.id}
          >{choice.owner ? `${choice.name} (${choice.owner.username})` : choice.name}</option
        >
      {/each}
    </select>
    <button type="submit" class="small" disabled={changing.busy || chosen === null}>Save</button>
    <button type="button" class="small" disabled={changing.busy} onclick={() => (choices = null)}
      >Cancel</button
    >
  </form>
{/if}
{#if changing.failure}<p role="alert" class="error">{changing.failure}</p>{/if}

<style>
  .choose {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 6px 8px;
    font-size: 13px;
  }

  .error {
    margin: 4px 0 0;
    font-size: 13px;
    color: var(--danger);
  }
</style>
