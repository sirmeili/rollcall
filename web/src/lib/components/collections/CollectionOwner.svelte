<script lang="ts">
  /** A collection's owner, or No owner once their account is deleted. Editors and Admins
   * can hand it to another account; a refused change says why. */
  import { Action, describeProblems } from "#lib/action.svelte.ts";
  import { changeCollectionOwner, type Collection } from "#lib/api/collections.ts";
  import { listPeople, type PersonChoice } from "#lib/api/print-jobs.ts";

  interface Props {
    collection: Collection;
    onchanged: (changed: Collection) => void;
  }

  let { collection, onchanged }: Props = $props();

  // The accounts to choose from while changing; null otherwise.
  let people = $state<PersonChoice[] | null>(null);
  let chosen = $state<number | null>(null);
  const changing = new Action(describeProblems);

  async function start(): Promise<void> {
    chosen = collection.owner?.id ?? null;
    await changing.run(async () => {
      people = await listPeople();
    });
  }

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    const ownerId = chosen;
    if (ownerId === null) return;
    void changing.run(async () => {
      onchanged(await changeCollectionOwner(collection.id, ownerId));
      people = null;
    });
  }
</script>

<div class="owner">
  <span class="label">Owner</span>
  {#if collection.owner}
    <strong>{collection.owner.username}</strong>
  {:else}
    <span class="muted">No owner</span>
  {/if}
  {#if collection.can_change_owner && people === null}
    <button type="button" class="small" disabled={changing.busy} onclick={() => void start()}
      >Change owner</button
    >
  {/if}
</div>
{#if people !== null}
  <form class="choose" onsubmit={submit}>
    <select aria-label="Owner" bind:value={chosen} required>
      <option value={null} disabled>Choose an owner</option>
      {#each people as choice (choice.id)}
        <option value={choice.id}>{choice.username}</option>
      {/each}
    </select>
    <button type="submit" class="small" disabled={changing.busy || chosen === null}
      >Save owner</button
    >
    <button type="button" class="small" disabled={changing.busy} onclick={() => (people = null)}
      >Cancel</button
    >
  </form>
{/if}
{#if changing.failure}<p role="alert" class="error">{changing.failure}</p>{/if}

<style>
  .owner {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 10px;
  }

  .choose {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 6px 8px;
  }
</style>
