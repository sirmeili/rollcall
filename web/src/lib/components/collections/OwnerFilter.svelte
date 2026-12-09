<script lang="ts">
  /** The Collections page's Owner filter for Editors and Admins (#422): Me, Everyone, or one
   * user. Without the list of people, Me and Everyone are still offered. */
  import type { CollectionQuery } from "#lib/api/collections.ts";
  import { listPeople, type PersonChoice } from "#lib/api/print-jobs.ts";

  type Choice = NonNullable<CollectionQuery["owner"]>;

  let { owner = $bindable() }: { owner: Choice } = $props();

  let people = $state<PersonChoice[]>([]);

  $effect(() => {
    listPeople().then(
      (found) => (people = found),
      () => (people = []),
    );
  });

  function choose(event: Event & { currentTarget: HTMLSelectElement }): void {
    const chosen = event.currentTarget.value;
    owner = chosen === "me" || chosen === "everyone" ? chosen : Number(chosen);
  }
</script>

<label class="owner">
  Owner
  <select value={String(owner)} onchange={choose}>
    <option value="me">Me</option>
    <option value="everyone">Everyone</option>
    {#each people as person (person.id)}
      <option value={String(person.id)}>{person.username}</option>
    {/each}
  </select>
</label>

<style>
  .owner {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 14px;
    font-weight: 600;
    color: var(--muted);
  }

  .owner select {
    min-width: 140px;
    background: var(--surface);
  }
</style>
