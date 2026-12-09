<script lang="ts">
  /** The collection picker with the collections the signed-in person may put a request in,
   * loaded when it is shown: their own, or every one with its owner for Editors and Admins
   * (#417). Nothing shows for anyone who can't use collections. */
  import { listCollectionChoices, type CollectionRow } from "#lib/api/collections.ts";
  import { session } from "#lib/auth/session.svelte.ts";
  import CollectionPicker from "#lib/components/collections/CollectionPicker.svelte";
  import { canCollect, seesEveryCollection } from "#lib/collections/access.ts";
  import type { CollectionChoice } from "#lib/requests/form.ts";

  let { value = $bindable() }: { value: CollectionChoice | null } = $props();

  const allowed = $derived(canCollect(session.user));
  let choices = $state<CollectionRow[] | null>(null);
  let failed = $state(false);

  $effect(() => {
    if (!allowed) return;
    const stop = new AbortController();
    listCollectionChoices(stop.signal).then(
      (found) => (choices = found),
      () => {
        if (!stop.signal.aborted) failed = true;
      },
    );
    return () => stop.abort();
  });
</script>

{#if allowed}
  {#if failed}
    <p class="muted">Your collections couldn't be loaded.</p>
  {:else if choices === null}
    <p class="muted">Loading collections…</p>
  {:else}
    <CollectionPicker bind:value {choices} showOwner={seesEveryCollection(session.user)} />
  {/if}
{/if}
